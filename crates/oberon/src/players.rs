//! Play with more than one player: Oberon hosts the game, and each extra
//! player gets a window of their own running the same scene (a Python
//! `run_scene` process that joins Oberon's game over UDP on this machine).
//!
//! The edited scene is written to `.oberon/play/players.ron` (scripts and
//! prefabs still come from the scene's folder), the windows start once
//! Oberon's game is hosting (it picks a free port), and Stop closes them.
//! Their output goes to the Console, labelled with the player.
//!
//! The game is started from environment variables the engine reads before
//! the scripts' first frame (`AUTOMATA_NET_HOST`, `AUTOMATA_NET_JOIN`,
//! `AUTOMATA_NET_SIMULATE`: see `ctx.net.started_for_you`), so a game that
//! spawns each player's avatar on `net:player_joined` works unchanged.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;

use automata_net::LinkConditions;

/// The most players Play can start (Oberon and three windows).
pub const MAX_PLAYERS: u8 = 4;

/// A connection Play can simulate for every player.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetPreset {
    /// As the Players menu lists it.
    pub label: &'static str,
    /// What each machine's sending suffers.
    pub conditions: LinkConditions,
}

const fn preset(label: &'static str, latency: f64, jitter: f64, loss: f64) -> NetPreset {
    NetPreset {
        label,
        conditions: LinkConditions {
            latency,
            jitter,
            loss,
            duplicate: 0.0,
        },
    }
}

/// The Players menu's network choices: off, then worse and worse. Delays
/// are added each way, so the round trip is about twice as long.
pub const NET_PRESETS: [NetPreset; 4] = [
    preset("Off", 0.0, 0.0, 0.0),
    preset("Good: 30 ms", 0.03, 0.005, 0.0),
    preset("Fair: 100 ms, 2% loss", 0.1, 0.01, 0.02),
    preset("Poor: 250 ms ± 50, 5% loss", 0.25, 0.05, 0.05),
];

/// What Play starts with: how many players and how good their connection
/// is (the toolbar's Players menu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayersSetup {
    /// 1 to [`MAX_PLAYERS`]; above 1, Oberon hosts and opens windows.
    pub players: u8,
    /// An index into [`NET_PRESETS`].
    pub network: usize,
}

impl Default for PlayersSetup {
    fn default() -> Self {
        Self {
            players: 1,
            network: 0,
        }
    }
}

impl PlayersSetup {
    /// Whether Play is a network game.
    #[must_use]
    pub fn multiplayer(&self) -> bool {
        self.players > 1
    }

    /// The simulated connection, when one is chosen.
    #[must_use]
    pub fn conditions(&self) -> Option<LinkConditions> {
        NET_PRESETS
            .get(self.network)
            .map(|p| p.conditions)
            .filter(|c| *c != LinkConditions::default())
    }

    /// The toolbar button's text: `"1 player"`, `"3 players · 100 ms"`.
    #[must_use]
    pub fn label(&self) -> String {
        let n = self.players;
        let mut out = format!("{n} player{}", if n == 1 { "" } else { "s" });
        if let Some(c) = self.conditions() {
            let _ = write!(out, " · {:.0} ms", c.latency * 1000.0);
        }
        out
    }

    /// `AUTOMATA_NET_SIMULATE`'s text for the chosen connection.
    #[must_use]
    pub fn simulate_env(&self) -> Option<String> {
        self.conditions().map(|c| {
            format!(
                "latency={}ms, jitter={}ms, loss={}%, duplicate={}%",
                ms(c.latency),
                ms(c.jitter),
                pct(c.loss),
                pct(c.duplicate)
            )
        })
    }

    /// The environment of Oberon's own script runner: host on a free port
    /// for everyone, as player 1. Empty for a one-player Play without a
    /// simulated connection.
    #[must_use]
    pub fn host_env(&self) -> Vec<(String, String)> {
        let mut env = Vec::new();
        if self.multiplayer() {
            env.push(("AUTOMATA_NET_HOST".into(), "0".into()));
            env.push(("AUTOMATA_NET_MAX_PLAYERS".into(), self.players.to_string()));
            env.push(("AUTOMATA_PLAYER_NAME".into(), "Player 1".into()));
        }
        if let Some(sim) = self.simulate_env() {
            env.push(("AUTOMATA_NET_SIMULATE".into(), sim));
        }
        env
    }

    /// The environment of extra player `n`'s window (2 and up), joining
    /// the game on `port` here.
    #[must_use]
    pub fn guest_env(&self, n: u8, port: u16) -> Vec<(String, String)> {
        let mut env = vec![
            ("AUTOMATA_NET_JOIN".into(), format!("127.0.0.1:{port}")),
            ("AUTOMATA_PLAYER_NAME".into(), format!("Player {n}")),
        ];
        if let Some(sim) = self.simulate_env() {
            env.push(("AUTOMATA_NET_SIMULATE".into(), sim));
        }
        env
    }
}

#[allow(clippy::cast_possible_truncation)]
fn ms(seconds: f64) -> i64 {
    (seconds * 1000.0).round() as i64
}

fn pct(share: f64) -> String {
    let v = share * 100.0;
    if (v - v.round()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v}")
    }
}

/// How an extra player's window runs.
#[derive(Debug, Clone, PartialEq)]
pub struct GuestLaunch {
    /// The Python with the engine (the project's).
    pub python: String,
    /// The scene copy to load.
    pub scene: PathBuf,
    /// Where the scene's scripts and prefabs are (the edited scene's
    /// folder); also the working directory.
    pub base: PathBuf,
    /// No window, a fixed number of frames (tests).
    pub headless: Option<u32>,
}

/// The Python a guest window runs: `run_scene` on the copy, scripts from
/// the scene's folder.
const GUEST_CODE: &str = "import json, sys, automata\n\
try:\n\
    automata.run_scene(sys.argv[1], base_dir=sys.argv[2], **json.loads(sys.argv[3]))\n\
except Exception as e:\n\
    text = getattr(automata.scripting, 'script_error', lambda e: None)(e)\n\
    if text is None:\n\
        raise\n\
    sys.exit(text)\n";

impl GuestLaunch {
    /// The command for player `n` joining on `port`.
    #[must_use]
    pub fn command(&self, setup: &PlayersSetup, n: u8, port: u16) -> Command {
        let scene_name = self
            .scene
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let options = match self.headless {
            Some(frames) => {
                format!("{{\"headless\": true, \"max_frames\": {frames}, \"target_fps\": 60}}")
            }
            None => format!(
                "{{\"title\": {}}}",
                crate::json::Json::from(format!("Player {n} — {scene_name} (Oberon)")).dump()
            ),
        };
        let mut cmd = Command::new(&self.python);
        cmd.arg("-u")
            .arg("-c")
            .arg(GUEST_CODE)
            .arg(&self.scene)
            .arg(&self.base)
            .arg(options)
            .current_dir(&self.base)
            .env("PYTHONDONTWRITEBYTECODE", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .env("OBERON_VERSION", env!("CARGO_PKG_VERSION"))
            .env_remove("AUTOMATA_NET_HOST")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in setup.guest_env(n, port) {
            cmd.env(k, v);
        }
        cmd
    }
}

/// What the windows said, for the Console.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GuestNews {
    /// A line of output (`error` when it came on stderr).
    Line {
        /// The player (2 and up).
        player: u8,
        /// The text.
        text: String,
        /// From stderr.
        error: bool,
    },
    /// A window started.
    Started(u8),
    /// A window couldn't start.
    Failed(u8, String),
    /// A window closed by itself, with its exit code.
    Exited(u8, Option<i32>),
}

struct Guest {
    player: u8,
    child: Child,
    done: bool,
    /// The threads passing on its output (they end when it closes).
    readers: Vec<std::thread::JoinHandle<()>>,
    /// It closed (with its exit code, if it had one); reported once its
    /// output is all in.
    exited: Option<std::process::ExitStatus>,
}

/// The extra players' windows of one Play.
pub struct ExtraPlayers {
    setup: PlayersSetup,
    launch: GuestLaunch,
    guests: Vec<Guest>,
    /// Waiting for the host's port.
    pending: bool,
    lines: mpsc::Receiver<GuestNews>,
    tx: mpsc::Sender<GuestNews>,
    news: Vec<GuestNews>,
}

impl ExtraPlayers {
    /// Ready to open `setup.players - 1` windows once the game is hosted.
    #[must_use]
    pub fn new(setup: PlayersSetup, launch: GuestLaunch) -> Self {
        let (tx, lines) = mpsc::channel();
        Self {
            setup,
            launch,
            guests: Vec::new(),
            pending: setup.multiplayer(),
            lines,
            tx,
            news: Vec::new(),
        }
    }

    /// Writes the scene copy the windows load into `runtime` (the
    /// project's `.oberon` folder); returns its path.
    ///
    /// # Errors
    ///
    /// When the folder or file can't be written.
    pub fn write_scene(runtime: &Path, ron: &str) -> std::io::Result<PathBuf> {
        let dir = runtime.join("play");
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("players.ron");
        std::fs::write(&path, ron)?;
        Ok(path)
    }

    /// The setup this Play started with.
    #[must_use]
    pub fn setup(&self) -> PlayersSetup {
        self.setup
    }

    /// Whether the windows are still waiting for the game to be hosted.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.pending
    }

    /// Windows running.
    #[must_use]
    pub fn running(&self) -> usize {
        self.guests.iter().filter(|g| !g.done).count()
    }

    /// One frame: opens the windows once Oberon hosts on `port`, and
    /// returns what they've said since.
    pub fn update(&mut self, port: Option<u16>) -> Vec<GuestNews> {
        if let (true, Some(port)) = (self.pending, port) {
            self.pending = false;
            for n in 2..=self.setup.players {
                self.open(n, port);
            }
        }
        while let Ok(news) = self.lines.try_recv() {
            self.news.push(news);
        }
        for g in &mut self.guests {
            if g.done {
                continue;
            }
            if g.exited.is_none() {
                if let Ok(Some(status)) = g.child.try_wait() {
                    g.exited = Some(status);
                }
            }
            // What it printed last arrives before the news it closed.
            if let Some(status) = g.exited {
                if g.readers.iter().all(std::thread::JoinHandle::is_finished) {
                    g.done = true;
                    while let Ok(news) = self.lines.try_recv() {
                        self.news.push(news);
                    }
                    self.news.push(GuestNews::Exited(g.player, status.code()));
                }
            }
        }
        std::mem::take(&mut self.news)
    }

    fn open(&mut self, n: u8, port: u16) {
        match self.launch.command(&self.setup, n, port).spawn() {
            Ok(mut child) => {
                let mut readers = Vec::new();
                for (pipe, error) in [
                    (
                        child
                            .stdout
                            .take()
                            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
                        false,
                    ),
                    (
                        child
                            .stderr
                            .take()
                            .map(|p| Box::new(p) as Box<dyn std::io::Read + Send>),
                        true,
                    ),
                ] {
                    let Some(pipe) = pipe else { continue };
                    let tx = self.tx.clone();
                    readers.push(std::thread::spawn(move || {
                        for line in BufReader::new(pipe).lines() {
                            let Ok(text) = line else { break };
                            let news = GuestNews::Line {
                                player: n,
                                text,
                                error,
                            };
                            if tx.send(news).is_err() {
                                return;
                            }
                        }
                    }));
                }
                self.guests.push(Guest {
                    player: n,
                    child,
                    done: false,
                    readers,
                    exited: None,
                });
                self.news.push(GuestNews::Started(n));
            }
            Err(e) => self.news.push(GuestNews::Failed(n, e.to_string())),
        }
    }

    /// Closes every window (Play stopped).
    pub fn stop(&mut self) {
        for g in &mut self.guests {
            if !g.done {
                let _ = g.child.kill();
                let _ = g.child.wait();
                g.done = true;
            }
        }
        self.pending = false;
    }

    /// Waits up to `timeout` for every window to close by itself (headless
    /// tests run a fixed number of frames); returns the news. True in the
    /// pair when they all did.
    pub fn wait(&mut self, timeout: std::time::Duration) -> (bool, Vec<GuestNews>) {
        let until = std::time::Instant::now() + timeout;
        let mut news = Vec::new();
        loop {
            news.extend(self.update(None));
            if self.running() == 0 || std::time::Instant::now() > until {
                return (self.running() == 0, news);
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

impl Drop for ExtraPlayers {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setups_label_and_set_the_environment() {
        let solo = PlayersSetup::default();
        assert!(!solo.multiplayer());
        assert_eq!(solo.label(), "1 player");
        assert_eq!(solo.host_env().len(), 0);
        let three = PlayersSetup {
            players: 3,
            network: 2,
        };
        assert_eq!(three.label(), "3 players · 100 ms");
        let env = three.host_env();
        let get = |env: &[(String, String)], k: &str| {
            env.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone())
        };
        assert_eq!(get(&env, "AUTOMATA_NET_HOST").as_deref(), Some("0"));
        assert_eq!(get(&env, "AUTOMATA_NET_MAX_PLAYERS").as_deref(), Some("3"));
        assert_eq!(
            get(&env, "AUTOMATA_NET_SIMULATE").as_deref(),
            Some("latency=100ms, jitter=10ms, loss=2%, duplicate=0%")
        );
        let guest = three.guest_env(2, 40_123);
        assert_eq!(
            get(&guest, "AUTOMATA_NET_JOIN").as_deref(),
            Some("127.0.0.1:40123")
        );
        assert_eq!(
            get(&guest, "AUTOMATA_PLAYER_NAME").as_deref(),
            Some("Player 2")
        );
        // A simulated connection alone still reaches the scripts (for a
        // game that hosts by itself).
        let laggy = PlayersSetup {
            players: 1,
            network: 3,
        };
        assert_eq!(laggy.host_env().len(), 1);
        assert_eq!(pct(0.025), "2.5");
    }

    #[test]
    fn guests_run_the_copy_with_the_scenes_scripts() {
        let launch = GuestLaunch {
            python: "python3".into(),
            scene: PathBuf::from("/p/.oberon/play/players.ron"),
            base: PathBuf::from("/p/levels"),
            headless: None,
        };
        let setup = PlayersSetup {
            players: 2,
            network: 0,
        };
        let cmd = launch.command(&setup, 2, 5000);
        let args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args[0], "-u");
        assert!(args[2].contains("run_scene(sys.argv[1], base_dir=sys.argv[2]"));
        assert_eq!(args[3], "/p/.oberon/play/players.ron");
        assert_eq!(args[4], "/p/levels");
        assert_eq!(args[5], "{\"title\": \"Player 2 — players (Oberon)\"}");
        assert_eq!(cmd.get_current_dir(), Some(Path::new("/p/levels")));
        let envs: Vec<(String, Option<String>)> = cmd
            .get_envs()
            .map(|(k, v)| {
                (
                    k.to_string_lossy().into_owned(),
                    v.map(|v| v.to_string_lossy().into_owned()),
                )
            })
            .collect();
        assert!(envs.contains(&("AUTOMATA_NET_HOST".into(), None)));
        assert!(envs.contains(&("AUTOMATA_NET_JOIN".into(), Some("127.0.0.1:5000".into()))));
    }

    #[test]
    fn windows_open_once_hosted_and_report_back() {
        // `sh` stands in for Python: it prints and exits.
        let launch = GuestLaunch {
            python: "sh".into(),
            scene: PathBuf::from("unused"),
            base: std::env::temp_dir(),
            headless: Some(1),
        };
        let mut extra = ExtraPlayers::new(
            PlayersSetup {
                players: 3,
                network: 0,
            },
            launch,
        );
        assert!(extra.waiting());
        assert!(extra.update(None).is_empty(), "not hosting yet");
        let mut news = extra.update(Some(7000));
        let started: Vec<&GuestNews> = news
            .iter()
            .filter(|n| matches!(n, GuestNews::Started(_)))
            .collect();
        assert_eq!(started, [&GuestNews::Started(2), &GuestNews::Started(3)]);
        let again = extra.update(Some(7000));
        assert!(
            again.iter().all(|n| !matches!(n, GuestNews::Started(_))),
            "once"
        );
        news.extend(again);
        // `sh -u -c CODE ...` runs Python code as a shell script: it fails
        // and says so on stderr, which reaches the Console. (A fast machine
        // may have said it already.)
        let (all_done, more) = extra.wait(std::time::Duration::from_secs(20));
        news.extend(more);
        assert!(all_done);
        assert!(news.iter().any(|n| matches!(n, GuestNews::Exited(2, _))));
        assert!(news.iter().any(|n| matches!(n, GuestNews::Exited(3, _))));
        assert!(news
            .iter()
            .any(|n| matches!(n, GuestNews::Line { error: true, .. })));
        extra.stop();
    }
}

/// Co-op Crates as Oberon plays it with **Players: 3** and the "Fair"
/// connection: Play's script runner hosts from [`PlayersSetup::host_env`]
/// on a free UDP port, and two of the engine's own sessions stand in for
/// the extra windows, joining on that port with the same simulated
/// connection (100 ms each way, 2 % loss) and walking their avatars up
/// their lanes. The server pushes every crate onto its pad, the gate opens,
/// and the Profiler's figures show three players, round trips and
/// snapshots (skipped without python3).
#[cfg(test)]
mod coop {
    use std::time::{Duration, Instant};

    use automata_core::net::{Replicator, WorldHost};
    use automata_core::{AttributeValue, Attributes, NetIdentity, SceneFile};
    use automata_net::{Identity, Mode, Session};
    use automata_scene::{Entity, Name, SceneWorld, Transform};

    use super::*;
    use crate::bridge::{BridgeMsg, ScriptBridge};
    use crate::doc::Document;
    use crate::play::{PlaySession, TIMESTEP};

    struct Guest {
        world: SceneWorld,
        session: Session,
        rep: Replicator,
        now: f64,
        name: String,
    }

    fn find(world: &SceneWorld, name: &str) -> Option<Entity> {
        world
            .query::<(Entity, &Name)>()
            .iter()
            .find(|(_, n)| n.0 == name)
            .map(|(e, _)| e)
    }

    fn named(world: &SceneWorld, prefix: &str) -> Vec<(String, Entity)> {
        world
            .query::<(Entity, &Name)>()
            .iter()
            .filter(|(_, n)| n.0.starts_with(prefix))
            .map(|(e, n)| (n.0.clone(), e))
            .collect()
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn three_players_solve_coop_crates_over_a_bad_connection() {
        let python = crate::bridge::default_python();
        if Command::new(python).arg("--version").output().is_err() {
            return;
        }
        let game = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/oberon/coop_crates");
        let doc = Document::load(&game.join("level.ron")).unwrap();
        let setup = PlayersSetup {
            players: 3,
            network: 2,
        };
        let sim = setup.conditions().unwrap();
        let mut play = PlaySession::start(&doc);
        let runtime = std::env::temp_dir().join(format!("oberon_coop_{}", std::process::id()));
        // Play's own avatar walks itself up its lane too.
        let mut env = setup.host_env();
        env.push(("COOP_AUTOPILOT".into(), "push".into()));
        let mut bridge = ScriptBridge::start_with_env(python, &runtime, &game, &env).unwrap();
        // The scene the windows would load: what Play simulates.
        let ron = crate::play::play_scene_ron(&doc).unwrap();
        let scene_path = ExtraPlayers::write_scene(&runtime, &ron).unwrap();
        let text = std::fs::read_to_string(&scene_path).unwrap();
        let mut guests: Vec<Guest> = (2..=setup.players)
            .map(|n| {
                let mut world = SceneWorld::new();
                SceneFile::from_ron(&text)
                    .unwrap()
                    .apply_to_world(&mut world);
                let mut session = Session::new();
                session.simulate(sim);
                Guest {
                    world,
                    session,
                    rep: Replicator::new(),
                    now: 0.0,
                    name: format!("Player {n}"),
                }
            })
            .collect();
        let (mut joined, mut errors, mut logs) = (false, Vec::new(), Vec::new());
        let deadline = Instant::now() + Duration::from_secs(120);
        while play.elapsed < 9.0 && Instant::now() < deadline {
            for msg in bridge.poll() {
                match msg {
                    BridgeMsg::Frame(w) => play.apply_frame(&w),
                    BridgeMsg::Error { msg, traceback, .. } => {
                        errors.push(format!("{msg}\n{traceback}"));
                    }
                    BridgeMsg::Log { level, msg } => logs.push(format!("{level}: {msg}")),
                    _ => {}
                }
            }
            let port = Some(play.net.session())
                .filter(|s| s.mode() == Mode::Hosting)
                .and_then(Session::port);
            if let (false, Some(port)) = (joined, port) {
                joined = true;
                assert_ne!(port, 0, "a real port was picked");
                for (g, n) in guests.iter_mut().zip(2..) {
                    let env = setup.guest_env(n, port);
                    let address = &env
                        .iter()
                        .find(|(k, _)| k == "AUTOMATA_NET_JOIN")
                        .unwrap()
                        .1;
                    g.session.join_address(
                        address,
                        Identity {
                            game: "Co-op Crates".into(),
                            version: "0.1.0".into(),
                            name: g.name.clone(),
                        },
                    );
                }
            }
            if bridge.busy() {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            let states = play.script_states(|rel| doc.resolve(rel));
            let mut input = play.frame_input();
            input.net = play.net.news(play.elapsed);
            if !bridge.send_frame_with(TIMESTEP, play.elapsed, &[], &states, &input) {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            }
            play.update(TIMESTEP);
            if !joined {
                continue;
            }
            for g in &mut guests {
                g.session.update(Duration::from_secs_f32(TIMESTEP));
                let _ = g.session.drain_events();
                // Walk our avatar up its lane, as the autopilot does.
                let me = g.session.me();
                if let Some(e) = find(&g.world, &format!("Avatar {me}")) {
                    if g.world.get::<&NetIdentity>(e).is_ok_and(|n| n.mine) {
                        let mut t = g.world.get::<&mut Transform>(e).unwrap();
                        let dz = (-2.6 - t.position.z).max(-4.0 * TIMESTEP);
                        t.position.z += dz;
                    }
                }
                g.now += f64::from(TIMESTEP);
                let mut host = WorldHost {
                    world: &mut g.world,
                    root: game.clone(),
                    physics: None,
                };
                let problems = g.rep.update(&mut host, &mut g.session, g.now);
                assert!(problems.is_empty(), "{problems:?}");
            }
            // Let real time pass too: the simulated delays are real.
            std::thread::sleep(Duration::from_millis(2));
        }
        drop(bridge.stop());
        let sample = play.net.sample();
        let host_view = play.script_states(|rel| doc.resolve(rel));
        let warnings = std::mem::take(&mut play.net.warnings);
        play.net.stop();
        let _ = std::fs::remove_dir_all(&runtime);
        assert!(errors.is_empty(), "{errors:?}");
        assert!(warnings.is_empty(), "{warnings:?}");
        // Play hosted for three, as the environment said, simulating the
        // chosen connection.
        assert_eq!(sample.mode, "hosting", "{logs:?}");
        let mut names: Vec<&str> = sample.players.iter().map(|p| p.1.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Player 1", "Player 2", "Player 3"], "{logs:?}");
        assert_eq!(sample.conditions, sim);
        assert!(sample.rtt_ms > 150.0, "both ways 100 ms late: {sample:?}");
        assert!(sample.snapshot_bytes > 0 && sample.snapshot_total > sample.snapshot_bytes);
        assert!(
            sample.objects >= 6 + 6,
            "lights, gate, game + avatars, crates: {sample:?}"
        );
        assert!(sample.sent > 0.0 && sample.received > 0.0);
        // The game, as Play's scripts saw it.
        let game_state = host_view.iter().find(|s| s.name == "Game").unwrap();
        let attr = |k: &str| game_state.attributes.get(k).cloned();
        assert_eq!(attr("solved"), Some(AttributeValue::Bool(true)), "{logs:?}");
        assert_eq!(attr("needed"), Some(AttributeValue::Int(3)));
        // Each guest saw every crate on its pad and the gate open.
        for g in &guests {
            let crates = named(&g.world, "Crate ");
            assert_eq!(crates.len(), 3, "{}", g.name);
            for (name, e) in crates {
                let p = g.world.get::<&Transform>(e).unwrap().position;
                assert!((p.z - -3.5).abs() < 0.45, "{name} at {p} for {}", g.name);
                assert!(!g.world.get::<&NetIdentity>(e).unwrap().mine);
            }
            let gate = find(&g.world, "Gate").unwrap();
            assert!(g.world.get::<&Transform>(gate).unwrap().position.y < 0.5);
            let game_entity = find(&g.world, "Game").unwrap();
            let solved = g
                .world
                .get::<&Attributes>(game_entity)
                .unwrap()
                .0
                .get("solved")
                .cloned();
            assert_eq!(solved, Some(AttributeValue::Bool(true)), "{}", g.name);
        }
    }
}
