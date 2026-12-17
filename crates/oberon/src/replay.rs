//! Replays in Play (H3b): Play's side of the script runner's `ctx.replay`.
//!
//! While the script runner is up, Play runs **in step** with it, as the
//! exported game does: each frame goes to the scripts with Play's own
//! values (the time step and the built-in controller's input, a
//! [`RunTick`]), and the simulation steps only once they answer, with the
//! values the answer carries back: the frame's own, or the replay's while
//! one plays. So every run is kept, input by input, from its first frame,
//! and a replay plays back exactly.
//!
//! Scrubbing starts the run over and runs ahead to the frame, without
//! drawing: exact (scripts' own state included), unlike rewinding physics
//! alone.

use std::path::Path;
use std::time::Duration;

use crate::bridge::RunTick;
use crate::json::Json;

/// The longest step one frame may take (seconds): a long stall doesn't
/// throw the simulation far ahead.
pub const MAX_STEP: f32 = 0.25;

/// How long a frame waits for the scripts' answer before the editor draws
/// anyway (Play simply doesn't step that frame).
pub const STEP_WAIT: Duration = Duration::from_millis(40);

/// How long one editor frame may spend running a replay ahead (a seek).
pub const SEEK_BUDGET: Duration = Duration::from_millis(60);

/// How long a frame of a seek waits for the scripts.
pub const SEEK_WAIT: Duration = Duration::from_secs(5);

/// A seek: the frame to reach and whether to play on from there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seek {
    /// The frame to reach.
    pub frame: u64,
    /// Play on (instead of pausing) once there.
    pub resume: bool,
}

/// Play's replay plumbing, between the editor and the script runner.
#[derive(Debug, Clone, Default)]
pub struct PlayReplay {
    /// A command for the runner, sent with the next frame.
    pub command: Option<Json>,
    /// Real seconds Play owes the simulation (the next frame's time step).
    pub debt: f32,
    /// An answered frame's values: the simulation steps with them next.
    pub due: Option<RunTick>,
    /// The values the last frame was sent with.
    pub sent: Option<RunTick>,
    /// Where a seek is going.
    pub seek: Option<Seek>,
    /// A `play` command is out: the run starts over before frames count.
    pub awaiting_restart: bool,
    /// Milliseconds spent stepping the simulation since the profiler last
    /// took them.
    pub physics_ms: f32,
}

impl PlayReplay {
    /// Queues a command for the runner (`play`, `record`, `unrecord`,
    /// `save`, `stop`), with a file for `play`.
    pub fn queue(&mut self, what: &str, path: Option<&Path>) {
        self.command = Some(command(what, path));
        if what == "play" {
            self.awaiting_restart = true;
        }
    }

    /// The time step for the next frame: what Play owes, at most
    /// [`MAX_STEP`].
    #[must_use]
    pub fn next_step(&self) -> f32 {
        self.debt.clamp(0.0, MAX_STEP)
    }
}

/// A runner command as JSON (`{"do": "play", "path": "..."}`).
#[must_use]
pub fn command(what: &str, path: Option<&Path>) -> Json {
    let mut cmd = Json::obj([("do", Json::from(what))]);
    if let Some(path) = path {
        cmd.set("path", Json::from(path.to_string_lossy().as_ref()));
    }
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_and_steps() {
        let mut r = PlayReplay::default();
        r.queue("record", None);
        assert_eq!(r.command.as_ref().unwrap().dump(), r#"{"do":"record"}"#);
        assert!(!r.awaiting_restart);
        r.queue("play", Some(Path::new("replays/a.replay")));
        assert!(r.awaiting_restart);
        let cmd = r.command.take().unwrap();
        assert_eq!(
            cmd.get("path").and_then(Json::as_str),
            Some("replays/a.replay")
        );
        r.debt = 3.0;
        assert!((r.next_step() - MAX_STEP).abs() < f32::EPSILON);
        r.debt = 0.016;
        assert!((r.next_step() - 0.016).abs() < f32::EPSILON);
    }

    #[test]
    fn run_ticks_round_trip_exactly() {
        let tick = RunTick::new(1.0 / 60.0, [1.0, -0.5, 1.0, 0.0, 2.25]);
        assert_eq!(tick.dt_ns, 16_666_668, "1/60 as an f32");
        assert_eq!(tick.dt().to_bits(), (1.0_f32 / 60.0).to_bits());
        let again = RunTick::new(tick.dt(), tick.controls);
        assert!(
            again.dt_ns.abs_diff(tick.dt_ns) <= 1,
            "ns → s → ns: within 1 ns"
        );
        assert_eq!(RunTick::new(-1.0, [0.0; 5]).dt_ns, 0);
        let input = crate::play::PlayInput::from_controls(tick.controls);
        assert!(input.jump && !input.sprint);
        assert_eq!(input.controls(), tick.controls);
    }
}

/// Play's in-step loop against the real script runner: a run is recorded
/// and saved at Stop, plays back exactly (twice over, as a scrub back
/// does), and a replay of another build is refused.
#[cfg(test)]
mod play_tests {
    use std::path::{Path, PathBuf};
    use std::time::{Duration, Instant};

    use automata_core::scene_file::TransformData;
    use automata_physics::{CharacterController, CharacterVelocity, Collider3D, RigidBody};
    use glam::Vec3;

    use crate::bridge::{BridgeMsg, ReplayStatus, RunTick, ScriptBridge};
    use crate::doc::Document;
    use crate::json::Json;
    use crate::play::{doc_fingerprint, PlayInput, PlaySession};

    const BALL: &str = "\
def start(entity, ctx):
    entity.attributes['rolls'] = 0
    entity.attributes['clock'] = 0.0

def update(entity, ctx):
    a = entity.attributes
    a['clock'] = a['clock'] + ctx.time.delta
    step = ctx.time.delta * (3.0 if ctx.input.pressed('d') else 0.5)
    if ctx.input.just_pressed('space'):
        step += 0.5
    entity.transform.translate((step, 0.0, 0.0))
    if ctx.time.frame % 10 == 0:
        a['rolls'] = (a['rolls'] * 7 + ctx.random.randint(0, 99)) % 1000003
";

    fn at(x: f32, y: f32) -> TransformData {
        TransformData::from(automata_scene::Transform::from_position(Vec3::new(
            x, y, 0.0,
        )))
    }

    fn level(dir: &Path, ground_y: f32) -> Document {
        let mut doc = Document::new();
        doc.push_spawned(automata_core::EntityData {
            name: Some("Ground".into()),
            transform: Some(at(0.0, ground_y)),
            collider_3d: Some(Collider3D::cuboid(80.0, 1.0, 80.0)),
            ..Default::default()
        });
        doc.push_spawned(automata_core::EntityData {
            name: Some("Hero".into()),
            transform: Some(at(-3.0, 1.0)),
            rigid_body: Some(RigidBody::kinematic_position()),
            collider_3d: Some(Collider3D::capsule(0.4, 0.3)),
            character_controller: Some(CharacterController::new().snap_to_ground(0.2)),
            character_velocity: Some(CharacterVelocity::default()),
            ..Default::default()
        });
        doc.push_spawned(automata_core::EntityData {
            name: Some("Ball".into()),
            transform: Some(at(2.0, 2.0)),
            rigid_body: Some(RigidBody::dynamic()),
            collider_3d: Some(Collider3D::ball(0.5)),
            ..Default::default()
        });
        doc.push_spawned(automata_core::EntityData {
            name: Some("Mover".into()),
            transform: Some(at(0.0, 5.0)),
            script: Some(automata_core::scene_file::Script {
                path: "ball.py".into(),
            }),
            ..Default::default()
        });
        doc.save(Some(&dir.join("level.ron"))).unwrap();
        doc
    }

    /// One run of Play in step with the scripts, as the editor drives it.
    struct Run {
        play: PlaySession,
        bridge: ScriptBridge,
        status: ReplayStatus,
        logs: Vec<String>,
    }

    impl Run {
        fn start(python: &str, dir: &Path, doc: &Document) -> Self {
            let mut bridge = ScriptBridge::start(python, &dir.join(".oberon"), dir).unwrap();
            assert!(bridge.set_scene(&dir.join("level.ron"), &doc_fingerprint(doc)));
            Self {
                play: PlaySession::start(doc),
                bridge,
                status: ReplayStatus::default(),
                logs: Vec::new(),
            }
        }

        /// Sends one frame with these live values and steps with the
        /// answer's. Returns whether the run started over instead.
        fn frame(
            &mut self,
            doc: &Document,
            dt: f32,
            input: PlayInput,
            keys: &[&str],
            command: Option<Json>,
        ) -> bool {
            let mut frame = self.play.frame_input();
            frame.screen = [1280, 720];
            let tick = RunTick::new(dt, input.controls());
            frame.run = Some(tick);
            frame.replay = command;
            let states = self.play.script_states(|rel| doc.resolve(rel));
            assert!(self.bridge.send_frame_with(
                tick.dt(),
                self.play.elapsed,
                keys,
                &states,
                &frame
            ));
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                assert!(Instant::now() < deadline, "the runner stopped answering");
                for msg in self.bridge.wait(Duration::from_millis(50)) {
                    match msg {
                        BridgeMsg::Frame(reply) => {
                            if let Some(status) = reply.replay.as_deref() {
                                self.status = status.clone();
                            }
                            if reply.restart {
                                self.play = PlaySession::start(doc);
                                self.bridge.restart_frames();
                                return true;
                            }
                            self.play.apply_frame(&reply);
                            let tick = reply.run.expect("in-step answers carry run values");
                            self.play.input = PlayInput::from_controls(tick.controls);
                            self.play.update(tick.dt());
                            return false;
                        }
                        BridgeMsg::Error { msg, traceback, .. } => {
                            panic!("script error {msg}\n{traceback}")
                        }
                        BridgeMsg::Log { msg, .. } => self.logs.push(msg),
                        _ => {}
                    }
                }
            }
        }

        /// What the run left: every scripted or moving entity's state and
        /// the physics fingerprint.
        fn outcome(&self, doc: &Document) -> String {
            let states = self.play.script_states(|rel| doc.resolve(rel));
            let mut out: Vec<String> = states
                .iter()
                .map(|s| format!("{} {:?} {:?}", s.name, s.position, s.attributes))
                .collect();
            out.push(format!("{:?}", self.play.frame_input().physics));
            out.join("\n")
        }

        fn stop(self) -> Vec<String> {
            let mut logs = self.logs;
            for msg in self.bridge.stop() {
                if let BridgeMsg::Log { msg, .. } = msg {
                    logs.push(msg);
                }
            }
            logs
        }
    }

    /// The player's live values on frame `n`: an uneven clock, walking,
    /// a jump, Space taps for the script.
    #[allow(clippy::cast_precision_loss)]
    fn live(n: u32) -> (f32, PlayInput, Vec<&'static str>) {
        let dt = 0.015 + (n % 4) as f32 * 0.0015;
        let input = PlayInput {
            forward: if (20..90).contains(&n) { 1.0 } else { 0.0 },
            right: if (60..100).contains(&n) { -0.5 } else { 0.0 },
            jump: (50..53).contains(&n),
            sprint: n > 70,
            camera_yaw: 0.3,
        };
        let mut keys = if (30..32).contains(&n) || n == 110 {
            vec!["space"]
        } else {
            vec![]
        };
        if (10..25).contains(&n) {
            keys.push("d");
        }
        (dt, input, keys)
    }

    fn python() -> Option<&'static str> {
        let python = crate::bridge::default_python();
        std::process::Command::new(python)
            .arg("--version")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|_| python)
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn play_records_a_replay_and_plays_it_back_exactly() {
        const FRAMES: u32 = 140;
        let Some(python) = python() else {
            return;
        };
        let dir: PathBuf =
            std::env::temp_dir().join(format!("oberon_replay_play_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("build.ron"),
            "BuildConfig(name: \"Replay Test\")\n",
        )
        .unwrap();
        std::fs::write(dir.join("ball.py"), BALL).unwrap();
        let doc = level(&dir, -0.5);

        // Record: Record is pressed as Play starts (the command rides on
        // the first frame); Stop saves the replay.
        let mut run = Run::start(python, &dir, &doc);
        let record = super::command("record", Some(Path::new("replays/run.replay")));
        let mut command = Some(record);
        for n in 1..=FRAMES {
            let (dt, input, keys) = live(n);
            assert!(!run.frame(&doc, dt, input, &keys, command.take()));
        }
        assert_eq!(run.status.frame, u64::from(FRAMES));
        assert_eq!(run.status.recording.as_deref(), Some("replays/run.replay"));
        let recorded = run.outcome(&doc);
        assert!(recorded.contains("rolls"), "{recorded}");
        let logs = run.stop();
        let file = dir.join("replays/run.replay");
        assert!(file.is_file(), "saved at Stop: {logs:?}");
        assert!(
            logs.iter()
                .any(|l| l.contains("Saved the replay to replays/run.replay")),
            "{logs:?}"
        );

        // Play it back with other live values: the run starts over and
        // ends exactly where the recording did. A second play part-way
        // (how the Replay bar scrubs back) starts over again.
        let mut run = Run::start(python, &dir, &doc);
        let play = super::command("play", Some(&file));
        let idle = PlayInput::default();
        assert!(
            run.frame(&doc, 0.05, idle, &[], Some(play.clone())),
            "starts over"
        );
        assert_eq!(run.status.frame, 0);
        let mut seen = None;
        let mut again = Some(play);
        for n in 1..=(FRAMES * 2 + 10) {
            let restart = n == 40 && again.is_some();
            let restarted = run.frame(
                &doc,
                0.03,
                idle,
                &["d"],
                if restart { again.take() } else { None },
            );
            assert_eq!(restarted, restart);
            if run.status.playing.is_none() {
                break;
            }
            assert_eq!(run.status.playing.as_ref().unwrap().1, u64::from(FRAMES));
            assert!(
                run.status.drift.is_none(),
                "drifted at {:?}",
                run.status.drift
            );
            if run.status.frame == u64::from(FRAMES) {
                seen = Some(run.outcome(&doc));
            }
        }
        assert_eq!(
            seen.as_deref(),
            Some(recorded.as_str()),
            "the replay matches"
        );
        drop(run.stop());

        // Another build of the scene (the ground moved, unsaved) refuses it.
        let moved = {
            let mut d = level(&dir, -0.5);
            d.entities[0].data.transform = Some(at(0.0, -0.7));
            d
        };
        assert_ne!(doc_fingerprint(&moved), doc_fingerprint(&doc));
        let mut run = Run::start(python, &dir, &moved);
        let play = super::command("play", Some(&file));
        assert!(!run.frame(&moved, 0.016, idle, &[], Some(play)));
        assert!(run.status.playing.is_none());
        assert!(
            run.logs
                .iter()
                .any(|l| l.contains("Replay:") && l.contains("another build of the game")),
            "{:?}",
            run.logs
        );
        drop(run.stop());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
