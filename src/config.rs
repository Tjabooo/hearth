//! Global settings (`~/.config/hearth/config.toml`) and XDG paths.

use crate::model::LaunchOptions;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    match std::env::var_os(var) {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => home().join(fallback),
    }
}

pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("hearth")
}
pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("hearth")
}
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("hearth")
}
pub fn games_dir() -> PathBuf {
    config_dir().join("games")
}
pub fn art_dir() -> PathBuf {
    data_dir().join("art")
}
pub fn running_dir() -> PathBuf {
    state_dir().join("running")
}
pub fn log_dir() -> PathBuf {
    state_dir().join("logs")
}

/// Expand a leading `~/` (config files are written by hand).
pub fn expand(p: &str) -> PathBuf {
    if p == "~" {
        home()
    } else if let Some(rest) = p.strip_prefix("~/") {
        home().join(rest)
    } else {
        PathBuf::from(p)
    }
}

/// The reverse of `expand`, for display.
pub fn tilde(p: &Path) -> String {
    let h = home();
    match p.strip_prefix(&h) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Folders whose sub-folders are games (FitGirl installs, portable games, native games).
    pub game_dirs: Vec<String>,
    /// Folders that hold one Wine prefix per sub-folder; games installed inside them are found too.
    pub prefix_dirs: Vec<String>,
    /// Where "Install from .exe" puts games, and where new prefixes are created.
    pub install_root: String,
    pub prefix_root: String,
    /// Drive letter that points at `install_drive_target` inside every prefix (X: -> ~ by default),
    /// so installers can be told to install to X:\Games\<name>.
    pub install_drive: String,
    pub install_drive_target: String,
    /// Where the .exe file picker starts.
    pub downloads_dir: String,
    /// Steam: command used to start a Steam game. `{appid}` is replaced.
    pub steam_command: Vec<String>,
    pub steam_root: String,
    /// Import Lutris games (`~/.local/share/lutris`) on scan.
    pub lutris_import: bool,
    pub lutris_dir: String,
    /// Pick up .desktop entries in the Game category (flatpaks, emulators, AppImages).
    pub desktop_entries: bool,
    /// Fetch cover art for non-Steam games from the Steam store (sends the game title).
    pub fetch_art: bool,
    /// Command that wraps every game (e.g. a VPN split-tunnel). Per game: `use_wrapper`.
    pub wrapper: Vec<String>,
    /// Environment set when MangoHud is on (default `MANGOHUD=1`).
    pub mangohud_env: BTreeMap<String, String>,
    /// Extra Proton/Wine search folders.
    pub runner_dirs: Vec<String>,
    /// Default launch options; every game can override each field.
    pub defaults: LaunchOptions,
    /// Other machines whose libraries show up here; their games stream from there (Moonlight).
    pub remotes: Vec<Remote>,
    /// This machine as a streaming host (Sunshine), for clients that list it in `remotes`.
    pub host: Host,
    /// UI state.
    pub ui: UiState,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub view: String,
    pub sort: String,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

impl Default for Config {
    fn default() -> Self {
        let mut mangohud_env = BTreeMap::new();
        mangohud_env.insert("MANGOHUD".into(), "1".into());
        Config {
            game_dirs: vec!["~/Games".into()],
            prefix_dirs: vec!["~/Games/Prefixes".into(), "~/Games/umu".into()],
            install_root: "~/Games".into(),
            prefix_root: "~/Games/Prefixes".into(),
            install_drive: "x".into(),
            install_drive_target: "~".into(),
            downloads_dir: "~/Downloads".into(),
            steam_command: vec!["steam".into(), "steam://rungameid/{appid}".into()],
            steam_root: "~/.local/share/Steam".into(),
            lutris_import: true,
            lutris_dir: "~/.local/share/lutris".into(),
            desktop_entries: true,
            fetch_art: true,
            wrapper: vec![],
            mangohud_env,
            runner_dirs: vec![],
            defaults: LaunchOptions::global_defaults(),
            remotes: vec![],
            host: Host::default(),
            ui: UiState::default(),
        }
    }
}

/// A machine to stream games from. It runs hearth too (`hearth host setup` once there).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Remote {
    /// Short name shown on the game tiles ("desktop").
    pub name: String,
    /// SSH destination (host alias or user@host). Key login, no password prompt.
    pub ssh: String,
    /// Address Moonlight connects to (IP or hostname). Empty = same as `ssh` without a user.
    pub address: String,
    /// MAC address for wake-on-LAN when the machine is asleep (optional).
    pub mac: String,
    /// Stream size and rate; 0 = this machine's current monitor.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Kbit/s; 0 = Moonlight's default for the size and rate.
    pub bitrate_kbps: u32,
    /// "auto" | "H.264" | "HEVC" | "AV1"
    pub codec: String,
    /// "fullscreen" | "borderless" | "windowed"
    pub display_mode: String,
    /// Extra `moonlight stream` arguments.
    pub moonlight_args: Vec<String>,
    /// Sunshine app on the remote that runs hearth's games. Empty = "Hearth".
    pub app: String,
}

impl Remote {
    pub fn moonlight_address(&self) -> String {
        if !self.address.is_empty() {
            return self.address.clone();
        }
        self.ssh.rsplit('@').next().unwrap_or(&self.ssh).to_string()
    }
    pub fn app_name(&self) -> &str {
        if self.app.is_empty() {
            "Hearth"
        } else {
            &self.app
        }
    }
}

/// Streaming-host settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Host {
    /// Virtual (headless) monitor that streamed games run on, created per stream.
    pub output: String,
    /// Where it sits in the layout: far from the real monitors so the cursor can't wander onto it.
    pub position: String,
    /// Mode used when the client doesn't send one.
    pub default_mode: String,
    /// Sunshine's web API (pairing).
    pub sunshine_api: String,
    /// Sunshine app that runs streamed games (must match the client side; set by `host setup`).
    pub app_name: String,
    /// If the screen is locked when a stream starts: unlock it for the stream with the real
    /// monitors switched off, and lock again when the stream ends. Off = the stream shows the
    /// lock screen until someone unlocks this machine.
    pub unlock_for_stream: bool,
    /// Stop `pause_units` while a stream runs (and start them again after).
    pub pause_while_streaming: bool,
    /// systemd user units to stop while a stream runs and start again after (screen recorders and
    /// replay buffers that share the GPU's video encoder with the stream).
    pub pause_units: Vec<String>,
}

impl Default for Host {
    fn default() -> Self {
        Host {
            output: "HEARTH-1".into(),
            position: "20000x0".into(),
            default_mode: "1920x1080@60".into(),
            sunshine_api: "https://localhost:47990".into(),
            app_name: "Hearth".into(),
            unlock_for_stream: true,
            pause_while_streaming: true,
            pause_units: vec![],
        }
    }
}

impl Config {
    pub fn remote(&self, name: &str) -> Option<&Remote> {
        self.remotes.iter().find(|r| r.name == name)
    }

    pub fn path() -> PathBuf {
        config_dir().join("config.toml")
    }

    pub fn load() -> Config {
        match std::fs::read_to_string(Self::path()) {
            Ok(s) => match toml::from_str::<Config>(&s) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("hearth: config.toml: {e} (using defaults)");
                    Config::default()
                }
            },
            Err(_) => {
                let c = Config::default();
                let _ = c.save();
                c
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let s = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        write_atomic(&Self::path(), s.as_bytes())
    }

    pub fn game_dirs(&self) -> Vec<PathBuf> {
        self.game_dirs.iter().map(|s| expand(s)).collect()
    }
    pub fn prefix_dirs(&self) -> Vec<PathBuf> {
        self.prefix_dirs.iter().map(|s| expand(s)).collect()
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}
