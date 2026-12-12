//! Dedicated servers (ROADMAP F1e): `automata-cli build --target server`.
//!
//! A server build is the Linux build run another way: the same launcher,
//! Python runtime and game files, from the Linux template, with
//! `game.json` saying `"server"`. The player then runs the game headless
//! until it's stopped, hosting as a *dedicated* server (one that isn't a
//! player itself; `ctx.net.dedicated`), on `build.ron`'s `server` port for
//! up to `max_players` players. Next to it go a `Dockerfile`, a systemd
//! unit and a `README.txt` that explain how to run it:
//!
//! ```text
//! build/server/Co-op Crates/
//!     co-op-crates-server         the launcher, renamed
//!     game/                       scenes, scripts, assets, game.json
//!     runtime/                    Python + the engine
//!     Dockerfile                  docker build -t co-op-crates-server .
//!     co-op-crates-server.service systemd
//!     README.txt
//! build/Co-op Crates-0.1.0-server-linux-x86_64.tar.gz
//! ```
//!
//! Players join it by address, or find it with `ctx.net.lan_games` on a
//! LAN when it's on one of the searched ports (7777 to 7786).

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Exported, Message, Target};

/// The port servers host on unless `build.ron` says otherwise (the
/// engine's `DEFAULT_PORT`).
pub const DEFAULT_PORT: u16 = 7777;

/// The most players a server takes (the engine's `MAX_PLAYERS`).
pub const MAX_PLAYERS: u16 = 64;

/// `build.ron`'s `server`: how a server build hosts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerConfig {
    /// The port players join on: UDP, and TCP for web browsers.
    pub port: u16,
    /// The most players at once (the server isn't one of them).
    pub max_players: u16,
    /// What LAN searches show. Empty: the game's name and "server".
    pub name: String,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            max_players: 8,
            name: String::new(),
        }
    }
}

impl ServerConfig {
    /// What's wrong with these settings (empty: nothing).
    #[must_use]
    pub fn problems(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.port == 0 {
            out.push("server.port must be 1 to 65535 (players need to know it)".into());
        }
        if self.max_players == 0 || self.max_players > MAX_PLAYERS {
            out.push(format!(
                "server.max_players must be 1 to {MAX_PLAYERS}, not {}",
                self.max_players
            ));
        }
        if self.name.len() > 32 {
            out.push(format!(
                "server.name is {} bytes; LAN searches show at most 32",
                self.name.len()
            ));
        }
        out
    }

    /// `game.json`'s `"server"` object.
    #[must_use]
    pub fn to_json(&self, game: &str) -> String {
        format!(
            "{{\"port\": {}, \"max_players\": {}, \"name\": {}}}",
            self.port,
            self.max_players,
            crate::json_string(&self.display_name(game))
        )
    }

    /// The name LAN searches show.
    #[must_use]
    pub fn display_name(&self, game: &str) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            format!("{} server", game.trim())
        } else {
            name.to_string()
        }
    }
}

/// The server's file name: the game's name in lower case, words joined by
/// `-`, then `-server` (`co-op-crates-server`): no spaces to quote on a
/// server's command line.
#[must_use]
pub fn executable_name(game: &str) -> String {
    let mut out = String::new();
    for c in game.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let base = out.trim_end_matches('-');
    if base.is_empty() {
        "game-server".into()
    } else {
        format!("{base}-server")
    }
}

/// Builds the server: the Linux template's launcher and runtime, the game
/// with `game.json`'s `"server"`, and the files that explain running it.
///
/// # Errors
///
/// When the template has no launcher, the settings are wrong, or files
/// can't be copied / written.
pub fn export(
    project: &Path,
    cfg: &crate::BuildConfig,
    template: &Path,
    progress: &mut dyn FnMut(Message),
) -> Result<Exported, String> {
    let problems = cfg.server.problems();
    if !problems.is_empty() {
        for p in &problems {
            progress(Message::error(p.clone()));
        }
        return Err("the server settings have errors; fix them and build again".into());
    }
    if cfg.main_script.is_some() {
        progress(Message::warn(
            "a code-first game's server runs its main script headless; host the game there \
             (the AUTOMATA_NET_* environment variables say how)",
        ));
    }
    let player = template.join(Target::Linux.player_file());
    if !player.is_file() {
        return Err(format!(
            "no Linux template at {} (a server build uses it: templates download --target linux)",
            template.display()
        ));
    }
    let standalone = crate::template_has_runtime(template);
    if !standalone {
        progress(Message::warn(
            "the Linux template has no bundled Python: the server runs with the Python on PATH \
             (development template)",
        ));
    }
    let label = Target::Server.label();
    let name = cfg.file_name();
    let exe_name = executable_name(&cfg.name);
    let out_root = project.join(&cfg.output);
    let folder = out_root.join(Target::Server.name()).join(&name);
    progress(Message::info(format!(
        "{label}: exporting to {}",
        folder.display()
    )));
    if folder.exists() {
        std::fs::remove_dir_all(&folder)
            .map_err(|e| format!("could not clear {}: {e}", folder.display()))?;
    }
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;

    let exe = folder.join(&exe_name);
    std::fs::copy(&player, &exe).map_err(|e| format!("{}: {e}", player.display()))?;
    crate::make_executable(&exe);
    if standalone {
        let n = crate::copy_tree(&template.join("runtime"), &folder.join("runtime"), &|_| {
            true
        })?;
        progress(Message::info(format!("{label}: runtime ({n} files)")));
    }
    let n = crate::copy_game_as(project, cfg, &folder.join("game"), Some(&cfg.server))?;
    progress(Message::info(format!("{label}: game ({n} files)")));

    let write = |file: &str, text: String| {
        std::fs::write(folder.join(file), text).map_err(|e| format!("{file}: {e}"))
    };
    write("Dockerfile", dockerfile(cfg, &exe_name))?;
    write(&format!("{exe_name}.service"), systemd_unit(cfg, &exe_name))?;
    write("README.txt", readme(cfg, &exe_name))?;

    let archive_path = if cfg.archive {
        let file = format!(
            "{name}-{}-{}.{}",
            cfg.version.trim(),
            Target::Server.triple(),
            Target::Server.archive_ext()
        );
        let path = out_root.join(file);
        let entries = crate::archive::entries(&folder, &name, &|rel| {
            rel == exe_name
                || rel.starts_with("runtime/bin/")
                || Path::new(rel).extension().is_some_and(|e| e == "so")
        })
        .map_err(|e| e.to_string())?;
        crate::archive::write_tar_gz(&path, &entries)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        progress(Message::info(format!(
            "{label}: archive {}",
            path.display()
        )));
        Some(path)
    } else {
        None
    };
    progress(Message::info(format!(
        "{label}: done → {} (port {}: UDP, and TCP for web browsers; up to {} players)",
        exe.display(),
        cfg.server.port,
        cfg.server.max_players
    )));
    Ok(Exported {
        target: Target::Server,
        folder,
        executable: exe,
        archive: archive_path,
        standalone,
    })
}

fn dockerfile(cfg: &crate::BuildConfig, exe: &str) -> String {
    let port = cfg.server.port;
    format!(
        "# {game} {version}: its dedicated server in a container.\n\
         #\n\
         #   docker build -t {exe} .\n\
         #   docker run -d --name {exe} -p {port}:{port}/udp -p {port}:{port}/tcp {exe}\n\
         #\n\
         # (UDP for desktop and phone players, TCP for web browsers' WebSockets.)\n\
         #\n\
         # `docker stop` sends SIGTERM: the server says goodbye to its players.\n\
         FROM debian:bookworm-slim\n\
         # glibc comes with the image; the engine also loads libudev.\n\
         RUN apt-get update && apt-get install -y --no-install-recommends libudev1 \\\n    \
         && rm -rf /var/lib/apt/lists/* && useradd --create-home --uid 10001 server\n\
         COPY --chown=server . /srv/game\n\
         USER server\n\
         WORKDIR /srv/game\n\
         ENV PYTHONUNBUFFERED=1\n\
         EXPOSE {port}/udp {port}/tcp\n\
         ENTRYPOINT [\"/srv/game/{exe}\"]\n",
        game = cfg.name,
        version = cfg.version,
    )
}

fn systemd_unit(cfg: &crate::BuildConfig, exe: &str) -> String {
    format!(
        "# {game}'s dedicated server as a systemd service. Copy the server's folder\n\
         # to /opt/{exe}, then:\n\
         #\n\
         #   sudo useradd --system --home /opt/{exe} {exe}\n\
         #   sudo chown -R {exe}: /opt/{exe}\n\
         #   sudo cp {exe}.service /etc/systemd/system/\n\
         #   sudo systemctl enable --now {exe}\n\
         #   journalctl -u {exe} -f\n\
         [Unit]\n\
         Description={game} dedicated server\n\
         After=network-online.target\n\
         Wants=network-online.target\n\
         \n\
         [Service]\n\
         User={exe}\n\
         WorkingDirectory=/opt/{exe}\n\
         ExecStart=/opt/{exe}/{exe}\n\
         Restart=on-failure\n\
         Environment=PYTHONUNBUFFERED=1\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n",
        game = cfg.name,
    )
}

fn readme(cfg: &crate::BuildConfig, exe: &str) -> String {
    let s = &cfg.server;
    let mut out = String::new();
    let _ = write!(
        out,
        "{game} {version}: dedicated server\n\
         {rule}\n\
         \n\
         This runs the game with no window and no player of its own: it hosts the\n\
         game for others to join, until you stop it (Ctrl+C, or SIGTERM from\n\
         `kill`, `docker stop` or systemd; either way its players get a goodbye).\n\
         It needs 64-bit Linux (x86_64, glibc 2.31 or newer).\n\
         \n\
         Run it:\n\
         \n\
         \x20   ./{exe}\n\
         \n\
         It hosts on UDP port {port} for up to {players} players, named \"{name}\" in\n\
         LAN searches (build.ron's `server`). Change that for one run with:\n\
         \n\
         \x20   ./{exe} --port 7778 --max-players 16 --name \"Friday night\"\n\
         \n\
         or with the environment variables AUTOMATA_NET_HOST (the port),\n\
         AUTOMATA_NET_MAX_PLAYERS and AUTOMATA_NET_SERVER_NAME.\n\
         \n\
         Players join it by address (`ctx.net.join(\"your.server:{port}\")`). On a\n\
         LAN, `ctx.net.lan_games` finds it when its port is 7777 to 7786. Over the\n\
         internet, let UDP port {port} through the firewall (and forward it on a\n\
         home router).\n\
         \n\
         Players in a web browser join over a WebSocket on TCP port {port}\n\
         (`ctx.net.join(\"your.server:{port}\")` there too): let it through as well.\n\
         A game page on HTTPS (itch.io) can only reach `wss://`: put a TLS proxy in\n\
         front, e.g. `caddy reverse-proxy --from your.server --to localhost:{port}`,\n\
         and have the game join \"wss://your.server\" (see the multiplayer guide).\n\
         \n\
         In a container: see Dockerfile. As a service: see {exe}.service.\n\
         The game's output goes to the terminal (`docker logs`, `journalctl`).\n",
        game = cfg.name,
        version = cfg.version,
        rule = "=".repeat(cfg.name.chars().count() + cfg.version.chars().count() + 20),
        port = s.port,
        players = s.max_players,
        name = s.display_name(&cfg.name),
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_settings_and_problems() {
        assert_eq!(executable_name("Co-op Crates"), "co-op-crates-server");
        assert_eq!(executable_name("  Ünï Côde!! 2 "), "n-c-de-2-server");
        assert_eq!(executable_name("???"), "game-server");
        let s = ServerConfig::default();
        assert_eq!((s.port, s.max_players), (7777, 8));
        assert_eq!(s.problems(), Vec::<String>::new());
        assert_eq!(
            s.to_json("Co-op Crates"),
            r#"{"port": 7777, "max_players": 8, "name": "Co-op Crates server"}"#
        );
        let bad = ServerConfig {
            port: 0,
            max_players: 65,
            name: "x".repeat(33),
        };
        let problems = bad.problems().join("\n");
        for expected in [
            "server.port",
            "server.max_players must be 1 to 64",
            "server.name",
        ] {
            assert!(problems.contains(expected), "{expected}: {problems}");
        }
    }
}
