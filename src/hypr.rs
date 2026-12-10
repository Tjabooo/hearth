//! Small Hyprland helpers (`hyprctl`), for both the classic and the Lua config.
//!
//! Streaming needs a virtual monitor on the host and a few focus changes. Everything here is a
//! no-op (returns an error or `None`) when Hyprland isn't running.

use serde_json::Value;
use std::process::{Command, Stdio};

/// `hyprctl` with the session's instance signature filled in when the caller's environment lacks
/// it (SSH sessions, services started before the compositor).
fn hyprctl() -> Command {
    let mut c = Command::new("hyprctl");
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
        && let Some(sig) = newest_instance()
    {
        c.env("HYPRLAND_INSTANCE_SIGNATURE", sig);
    }
    c.stdin(Stdio::null());
    c
}

fn newest_instance() -> Option<String> {
    let run = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }).into());
    let mut best: Option<(std::time::SystemTime, String)> = None;
    for e in std::fs::read_dir(run.join("hypr")).ok()?.flatten() {
        if !e.path().join(".socket.sock").exists() {
            continue;
        }
        let t = e.metadata().and_then(|m| m.modified()).ok()?;
        if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
            best = Some((t, e.file_name().to_string_lossy().into()));
        }
    }
    best.map(|(_, s)| s)
}

fn run(args: &[&str]) -> Result<String, String> {
    let out = hyprctl()
        .args(args)
        .output()
        .map_err(|e| format!("hyprctl: {e}"))?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !out.status.success() || s.starts_with("error") || s == "unknown request" {
        return Err(format!("hyprctl {}: {s}", args.join(" ")));
    }
    Ok(s)
}

fn json(what: &str) -> Option<Value> {
    serde_json::from_str(&run(&["-j", what]).ok()?).ok()
}

/// Is the running Hyprland configured in Lua (0.55+ `hyprland.lua`)? Its `keyword` and plain
/// `dispatch` are gone; everything goes through `eval`.
fn lua() -> bool {
    run(&["eval", "return 1"]).is_ok()
}

fn lua_str(s: &str) -> String {
    format!("{s:?}") // a Rust debug string is a valid Lua string literal for plain text
}

pub fn available() -> bool {
    json("version").is_some()
}

#[derive(Debug, Clone)]
pub struct Monitor {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh: f64,
    pub focused: bool,
    pub workspace: i64,
    pub dpms: bool,
    pub id: i64,
    pub x: i64,
    pub y: i64,
}

pub fn monitors() -> Vec<Monitor> {
    let Some(Value::Array(ms)) = json("monitors") else {
        return vec![];
    };
    ms.iter()
        .map(|m| Monitor {
            name: m["name"].as_str().unwrap_or_default().into(),
            id: m["id"].as_i64().unwrap_or(-1),
            x: m["x"].as_i64().unwrap_or(0),
            y: m["y"].as_i64().unwrap_or(0),
            width: m["width"].as_u64().unwrap_or(0) as u32,
            height: m["height"].as_u64().unwrap_or(0) as u32,
            refresh: m["refreshRate"].as_f64().unwrap_or(0.0),
            focused: m["focused"].as_bool().unwrap_or(false),
            workspace: m["activeWorkspace"]["id"].as_i64().unwrap_or(0),
            dpms: m["dpmsStatus"].as_bool().unwrap_or(true),
        })
        .collect()
}

pub fn focused_monitor() -> Option<Monitor> {
    monitors().into_iter().find(|m| m.focused)
}

/// Set a monitor rule at runtime (applies to an existing output right away).
pub fn monitor_rule(output: &str, mode: &str, position: &str) -> Result<(), String> {
    if lua() {
        let code = format!(
            "hl.monitor({{ output = {}, mode = {}, position = {}, scale = 1 }})",
            lua_str(output),
            lua_str(mode),
            lua_str(position)
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&[
            "keyword",
            "monitor",
            &format!("{output},{mode},{position},1"),
        ])
        .map(|_| ())
    }
}

pub fn create_headless(output: &str) -> Result<(), String> {
    run(&["output", "create", "headless", output]).map(|_| ())
}

pub fn remove_output(output: &str) -> Result<(), String> {
    run(&["output", "remove", output]).map(|_| ())
}

pub fn focus_monitor(output: &str) -> Result<(), String> {
    if lua() {
        let code = format!(
            "hl.dispatch(hl.dsp.focus({{ monitor = {} }}))",
            lua_str(output)
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&["dispatch", "focusmonitor", output]).map(|_| ())
    }
}

#[derive(Debug, Clone)]
pub struct Client {
    pub address: String,
    pub pid: i32,
    pub monitor: i64,
    pub fullscreen: bool,
}

pub fn clients() -> Vec<Client> {
    let Some(Value::Array(cs)) = json("clients") else {
        return vec![];
    };
    cs.iter()
        .filter(|c| c["mapped"].as_bool().unwrap_or(true))
        .map(|c| Client {
            address: c["address"].as_str().unwrap_or_default().into(),
            pid: c["pid"].as_i64().unwrap_or(-1) as i32,
            monitor: c["monitor"].as_i64().unwrap_or(-1),
            fullscreen: c["fullscreen"].as_i64().unwrap_or(0) != 0,
        })
        .collect()
}

/// Monitor id by name (clients report the id).
pub fn monitor_id(name: &str) -> Option<i64> {
    let Some(Value::Array(ms)) = json("monitors") else {
        return None;
    };
    ms.iter()
        .find(|m| m["name"].as_str() == Some(name))
        .and_then(|m| m["id"].as_i64())
}

/// Move a window to a workspace without following it.
pub fn move_window(address: &str, workspace: i64) -> Result<(), String> {
    if lua() {
        let code = format!(
            "hl.dispatch(hl.dsp.window.move({{ workspace = {workspace}, window = {}, follow = false }}))",
            lua_str(&format!("address:{address}"))
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&[
            "dispatch",
            "movetoworkspacesilent",
            &format!("{workspace},address:{address}"),
        ])
        .map(|_| ())
    }
}

/// Toggle fullscreen on a window.
pub fn fullscreen(address: &str) -> Result<(), String> {
    if lua() {
        let code = format!(
            "hl.dispatch(hl.dsp.window.fullscreen({{ window = {} }}))",
            lua_str(&format!("address:{address}"))
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&["dispatch", "focuswindow", &format!("address:{address}")])?;
        run(&["dispatch", "fullscreen", "0"]).map(|_| ())
    }
}

/// Screen power for one output. `wlopm` when installed (exact), else Hyprland's own dpms.
pub fn dpms(output: &str, on: bool) -> Result<(), String> {
    let flag = if on { "--on" } else { "--off" };
    let wl = Command::new("wlopm")
        .args([flag, output])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if wl.map(|s| s.success()).unwrap_or(false) {
        return Ok(());
    }
    let action = if on { "on" } else { "off" };
    if lua() {
        let code = format!(
            "hl.dispatch(hl.dsp.dpms({{ action = {}, monitor = {} }}))",
            lua_str(action),
            lua_str(output)
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&["dispatch", "dpms", action, output]).map(|_| ())
    }
}

/// Cursor position in layout coordinates.
pub fn cursor_pos() -> Option<(i64, i64)> {
    let v = json("cursorpos")?;
    Some((v["x"].as_i64()?, v["y"].as_i64()?))
}

pub fn warp_cursor(x: i64, y: i64) -> Result<(), String> {
    if lua() {
        let code = format!("hl.dispatch(hl.dsp.cursor.move({{ x = {x}, y = {y} }}))");
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&["dispatch", "movecursor", &x.to_string(), &y.to_string()]).map(|_| ())
    }
}

/// (address, monitor id) of the focused window.
pub fn active_window() -> Option<(String, i64)> {
    let v = json("activewindow")?;
    Some((v["address"].as_str()?.to_string(), v["monitor"].as_i64()?))
}

pub fn focus_window(address: &str) -> Result<(), String> {
    if lua() {
        let code = format!(
            "hl.dispatch(hl.dsp.focus({{ window = {} }}))",
            lua_str(&format!("address:{address}"))
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&["dispatch", "focuswindow", &format!("address:{address}")]).map(|_| ())
    }
}

/// Switch an output off at the compositor level (for screens that drop off the bus on DPMS off
/// and come back, which a DPMS loop would turn into constant hotplugs).
pub fn disable_output(output: &str) -> Result<(), String> {
    if lua() {
        let code = format!(
            "hl.monitor({{ output = {}, disabled = true }})",
            lua_str(output)
        );
        run(&["eval", &code]).map(|_| ())
    } else {
        run(&["keyword", "monitor", &format!("{output},disable")]).map(|_| ())
    }
}

/// Re-read the config (restores the user's own monitor rules).
pub fn reload_config() -> Result<(), String> {
    run(&["reload", "config-only"]).map(|_| ())
}
