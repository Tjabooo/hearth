//! Streaming host side (`hearth host …`): the machine whose games other hearths stream.
//!
//! The client asks over SSH for the library (`host list`, `host art`), names the game it wants
//! (`host prepare ID`), then starts Moonlight against this machine's Sunshine app "Hearth".
//! Sunshine runs `host display up` (a virtual monitor sized to the client), then `host session`,
//! which starts the game on that monitor and lasts as long as the game. When the game exits the
//! session ends, Sunshine runs `host display down` and the client's Moonlight window closes.

use crate::config::{self, Config, write_atomic};
use crate::hypr;
use crate::launch;
use crate::library::{self, Art, Library};
use crate::model::{RunnerKind, Source, Stats, now};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// What `host list` prints (JSON): everything a client needs to show the library.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Listing {
    pub host: String,
    pub games: Vec<Listed>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub runner: RunnerKind,
    pub source: Source,
    pub steam_appid: Option<u32>,
    pub hidden: bool,
    pub favorite: bool,
    pub added: i64,
    pub stats: Stats,
    pub running: bool,
    /// Art kind ("cover" | "hero" | "logo") -> "size:mtime", so clients fetch only what changed.
    pub art: BTreeMap<String, String>,
}

pub const ART_KINDS: [(&str, Art); 3] = [
    ("cover", Art::Cover),
    ("hero", Art::Hero),
    ("logo", Art::Logo),
];

pub fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "host".into())
}

fn stamp(p: &std::path::Path) -> Option<String> {
    let m = std::fs::metadata(p).ok()?;
    let t = m
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(format!("{}:{t}", m.len()))
}

pub fn listing() -> Listing {
    let lib = Library::load();
    let running = library::running_ids();
    let games = lib
        .games
        .iter()
        // Never re-export games this machine streams from somewhere else.
        .filter(|g| g.remote.is_none())
        .map(|g| {
            let mut art = BTreeMap::new();
            for (k, kind) in ART_KINDS {
                if let Some(s) = library::art(g, kind).and_then(|p| stamp(&p)) {
                    art.insert(k.to_string(), s);
                }
            }
            Listed {
                id: g.id.clone(),
                name: g.name.clone(),
                runner: g.runner,
                source: g.source,
                steam_appid: g.steam_appid,
                hidden: g.hidden,
                favorite: g.favorite,
                added: g.added,
                stats: lib.stats(&g.id),
                running: running.contains(&g.id),
                art,
            }
        })
        .collect();
    Listing {
        host: hostname(),
        games,
    }
}

/// `host art ID:KIND…`: each file as a header line "ID KIND LEN\n" followed by LEN bytes.
pub fn write_art(wanted: &[String]) -> Result<(), String> {
    let lib = Library::load();
    let mut out = std::io::stdout().lock();
    for w in wanted {
        let Some((id, k)) = w.split_once(':') else {
            continue;
        };
        let Some((_, kind)) = ART_KINDS.iter().find(|(n, _)| *n == k) else {
            continue;
        };
        let Some(data) = lib
            .get(id)
            .and_then(|g| library::art(g, *kind))
            .and_then(|p| std::fs::read(p).ok())
        else {
            continue;
        };
        writeln!(out, "{id} {k} {}", data.len()).map_err(|e| e.to_string())?;
        out.write_all(&data).map_err(|e| e.to_string())?;
    }
    out.flush().map_err(|e| e.to_string())
}

// ── stream state ───────────────────────────────────────────────────────────────────────────

fn stream_dir() -> PathBuf {
    config::state_dir().join("stream")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Pending {
    id: String,
    at: i64,
}

fn read_state(name: &str) -> Option<Pending> {
    serde_json::from_str(&std::fs::read_to_string(stream_dir().join(name)).ok()?).ok()
}

fn write_state(name: &str, id: &str) {
    let p = Pending {
        id: id.into(),
        at: now(),
    };
    let _ = write_atomic(
        &stream_dir().join(name),
        serde_json::to_string(&p).unwrap_or_default().as_bytes(),
    );
}

fn clear_state(name: &str) {
    let _ = std::fs::remove_file(stream_dir().join(name));
}

/// The game a live stream session is showing, if it's still running.
fn current() -> Option<String> {
    let c = read_state("current.json")?;
    library::running(&c.id).map(|_| c.id)
}

/// `host prepare ID`: the next stream session starts this game.
pub fn prepare(id: &str) -> Result<(), String> {
    let lib = Library::load();
    let g = lib
        .get(id)
        .ok_or_else(|| format!("No game {id} on {}", hostname()))?;
    if let Some(cur) = current()
        && cur != id
    {
        let name = lib.get(&cur).map(|g| g.name.clone()).unwrap_or(cur);
        return Err(format!(
            "{name} is still running on {}. Go back to it and quit it first.",
            hostname()
        ));
    }
    write_state("pending.json", &g.id);
    Ok(())
}

pub fn stats(id: &str) -> Result<(), String> {
    let s = library::load_stats(id);
    println!("{}", serde_json::to_string(&s).map_err(|e| e.to_string())?);
    Ok(())
}

// ── virtual monitor (Sunshine prep command) ────────────────────────────────────────────────

fn client_mode(cfg: &Config) -> String {
    let get = |k: &str| {
        std::env::var(k)
            .ok()
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|v| *v > 0)
    };
    match (
        get("SUNSHINE_CLIENT_WIDTH"),
        get("SUNSHINE_CLIENT_HEIGHT"),
        get("SUNSHINE_CLIENT_FPS"),
    ) {
        (Some(w), Some(h), f) => format!("{w}x{h}@{}", f.unwrap_or(60)),
        _ => cfg.host.default_mode.clone(),
    }
}

/// `host display up`: create (or resize) the virtual monitor and focus it, so the game opens there.
pub fn display_up() -> Result<(), String> {
    let cfg = Config::load();
    let out = &cfg.host.output;
    let mode = client_mode(&cfg);
    if current().is_none() {
        // Left over from a stream whose clean-up never ran.
        restore_disabled();
    }
    hypr::monitor_rule(out, &mode, &cfg.host.position)?;
    if !hypr::monitors().iter().any(|m| &m.name == out) {
        hypr::create_headless(out)?;
    }
    let (w, h) = mode
        .split('@')
        .next()
        .and_then(|s| s.split_once('x'))
        .map(|(w, h)| (w.parse().unwrap_or(0), h.parse().unwrap_or(0)))
        .unwrap_or((0, 0));
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) {
        if hypr::monitors()
            .iter()
            .any(|m| &m.name == out && m.width == w && m.height == h)
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if cfg.host.unlock_for_stream {
        unlock(out);
    }
    if cfg.host.pause_while_streaming {
        pause_units(&cfg.host.pause_units);
    }
    hypr::focus_monitor(out)?;
    hold_input(out, None);
    eprintln!("hearth: {out} up at {mode}");
    Ok(())
}

const LOCKERS: [&str; 3] = ["hyprlock", "swaylock", "gtklock"];

fn locker_pid() -> Option<(i32, String)> {
    let uid = unsafe { libc::getuid() };
    for e in std::fs::read_dir("/proc").ok()?.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else {
            continue;
        };
        use std::os::unix::fs::MetadataExt;
        if e.metadata().map(|m| m.uid()).ok() != Some(uid) {
            continue;
        }
        let comm = std::fs::read_to_string(e.path().join("comm")).unwrap_or_default();
        let comm = comm.trim();
        if LOCKERS.contains(&comm) {
            return Some((pid, comm.to_string()));
        }
    }
    None
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Relock {
    locker: String,
    outputs: Vec<String>,
}

/// The screen is locked: switch the real monitors off, then unlock (lockers quit on SIGUSR1), so
/// the stream shows the game while nothing shows on this machine's own screens.
fn unlock(stream_output: &str) {
    let Some((pid, locker)) = locker_pid() else {
        return;
    };
    let outputs: Vec<String> = hypr::monitors()
        .into_iter()
        .map(|m| m.name)
        .filter(|n| n != stream_output)
        .collect();
    for o in &outputs {
        let _ = hypr::dpms(o, false);
    }
    let state = Relock { locker, outputs };
    let _ = write_atomic(
        &stream_dir().join("relock.json"),
        serde_json::to_string(&state).unwrap_or_default().as_bytes(),
    );
    unsafe { libc::kill(pid, libc::SIGUSR1) };
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(3) && library::pid_alive(pid) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// While unlocked for a stream, the real monitors stay dark even if something wakes them.
fn keep_dark() {
    use std::sync::Mutex;
    // Outputs that vanished after being switched off: some monitors drop off the bus on DPMS off
    // and reconnect seconds later (switched on). Switching them off again every time makes a
    // hotplug loop that reshuffles workspaces and yanks cursor and focus off the game, so those
    // get disabled for the rest of the stream instead.
    static GONE: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let Some(state) = std::fs::read_to_string(stream_dir().join("relock.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Relock>(&s).ok())
    else {
        return;
    };
    let mons = hypr::monitors();
    let mut gone = GONE.lock().unwrap_or_else(|e| e.into_inner());
    for o in &state.outputs {
        match mons.iter().find(|m| &m.name == o) {
            None => {
                if !gone.contains(o) {
                    gone.push(o.clone());
                }
            }
            Some(_) if gone.contains(o) => {
                if hypr::disable_output(o).is_ok() {
                    remember_disabled(o);
                }
            }
            Some(m) if m.dpms => {
                let _ = hypr::dpms(o, false);
            }
            Some(_) => {}
        }
    }
}

fn paused_path() -> PathBuf {
    stream_dir().join("paused.json")
}

fn unit_active(unit: &str) -> bool {
    Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", unit])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Stop the configured units that are running; remember them so they come back after.
fn pause_units(units: &[String]) {
    let mut paused: Vec<String> = std::fs::read_to_string(paused_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    for u in units {
        if unit_active(u) {
            let ok = Command::new("systemctl")
                .args(["--user", "stop", u])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok && !paused.contains(u) {
                paused.push(u.clone());
            }
        }
    }
    if !paused.is_empty() {
        let _ = write_atomic(
            &paused_path(),
            serde_json::to_string(&paused)
                .unwrap_or_default()
                .as_bytes(),
        );
    }
}

fn resume_units() {
    let Some(paused) = std::fs::read_to_string(paused_path())
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
    else {
        return;
    };
    let _ = std::fs::remove_file(paused_path());
    for u in paused {
        let _ = Command::new("systemctl")
            .args(["--user", "start", &u])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn disabled_path() -> PathBuf {
    stream_dir().join("disabled.json")
}

fn remember_disabled(output: &str) {
    let mut list: Vec<String> = std::fs::read_to_string(disabled_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if !list.iter().any(|o| o == output) {
        list.push(output.to_string());
    }
    let _ = write_atomic(
        &disabled_path(),
        serde_json::to_string(&list).unwrap_or_default().as_bytes(),
    );
}

/// Bring back outputs disabled for a stream: reloading the config restores the user's own
/// monitor rules exactly (only once the virtual monitor is gone; it has no rule in the config).
fn restore_disabled() {
    if disabled_path().exists() {
        let _ = std::fs::remove_file(disabled_path());
        let _ = hypr::reload_config();
    }
}

/// Undo `unlock`: lock again first, then bring the monitors back.
fn relock() {
    let p = stream_dir().join("relock.json");
    let Some(state) = std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str::<Relock>(&s).ok())
    else {
        return;
    };
    let _ = std::fs::remove_file(&p);
    let _ = Command::new("loginctl")
        .arg("lock-session")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let t = Instant::now();
    while locker_pid().is_none() && t.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(100));
    }
    if locker_pid().is_none() && !state.locker.is_empty() {
        let _ = launch::detached(&mut Command::new(&state.locker));
        std::thread::sleep(Duration::from_millis(500));
    }
    for o in &state.outputs {
        let _ = hypr::dpms(o, true);
    }
}

/// Stream over: virtual monitor gone, lock back on. Safe to call twice.
fn finish(cfg: &Config) -> Result<(), String> {
    if current().is_some() {
        return Ok(());
    }
    let res = if hypr::monitors().iter().any(|m| m.name == cfg.host.output) {
        hypr::remove_output(&cfg.host.output)
    } else {
        Ok(())
    };
    relock();
    restore_disabled();
    resume_units();
    res
}

/// `host display down`: remove the virtual monitor, unless a streamed game still runs on it.
pub fn display_down() -> Result<(), String> {
    finish(&Config::load())
}

/// Holds an idle inhibitor (so the idle daemon doesn't lock or blank mid-game: a controller
/// doesn't count as activity) for as long as it lives.
struct IdleInhibit(Option<std::process::Child>);

impl IdleInhibit {
    fn new() -> IdleInhibit {
        IdleInhibit(
            Command::new("systemd-inhibit")
                .args([
                    "--what=idle",
                    "--who=hearth",
                    "--why=Streaming a game",
                    "--mode=block",
                    "sleep",
                    "infinity",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok(),
        )
    }
}

impl Drop for IdleInhibit {
    fn drop(&mut self) {
        if let Some(c) = &mut self.0 {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

// ── the session (Sunshine app command) ─────────────────────────────────────────────────────

static QUIT: AtomicBool = AtomicBool::new(false);

extern "C" fn on_quit(_: libc::c_int) {
    QUIT.store(true, Ordering::SeqCst);
}

/// `host session`: start the prepared game on the virtual monitor and last as long as it runs.
/// Sunshine ends the stream when this returns; when the client quits the app, Sunshine sends
/// SIGTERM and the game is stopped.
pub fn session() -> Result<(), String> {
    unsafe {
        libc::signal(libc::SIGTERM, on_quit as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_quit as *const () as libc::sighandler_t);
        libc::signal(libc::SIGHUP, on_quit as *const () as libc::sighandler_t);
    }
    let cfg = Config::load();
    let pending = read_state("pending.json").filter(|p| now() - p.at < 300);
    clear_state("pending.json");
    let id = pending
        .map(|p| p.id)
        .or_else(current)
        .ok_or("Nothing to stream: press Play on a game in hearth.")?;
    write_state("current.json", &id);
    let _inhibit = IdleInhibit::new();

    if library::running(&id).is_none() {
        let _ = hypr::focus_monitor(&cfg.host.output);
        launch::spawn_supervisor(&id).map_err(|e| e.to_string())?;
        let t = Instant::now();
        while library::running(&id).is_none() {
            if t.elapsed() > Duration::from_secs(15) {
                clear_state("current.json");
                return Err(format!("{id} didn't start"));
            }
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    let mut gone_since: Option<Instant> = None;
    // A client that disconnects without quitting leaves the game running for a later Play; this
    // machine goes back to normal meanwhile (locked, screens on, recorders back) and gets the
    // stream set-up again when the client returns.
    let mut connected = true;
    let mut off_since: Option<Instant> = None;
    loop {
        if QUIT.load(Ordering::SeqCst) {
            let _ = launch::stop(&id);
            break;
        }
        if library::running(&id).is_none() {
            // The supervisor already waits out launcher hand-overs; a short grace is enough.
            if gone_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(2) {
                break;
            }
        } else {
            gone_since = None;
            keep_on_output(&id, &cfg.host.output);
            let now_connected = client_connected().unwrap_or(connected);
            if now_connected {
                off_since = None;
                if !connected {
                    connected = true;
                    if cfg.host.unlock_for_stream {
                        unlock(&cfg.host.output);
                    }
                    if cfg.host.pause_while_streaming {
                        pause_units(&cfg.host.pause_units);
                    }
                }
                hold_input(&cfg.host.output, Some(&launch::game_pids(&id)));
                keep_dark();
            } else if connected
                && off_since.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(5)
            {
                connected = false;
                stand_down(&cfg);
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    clear_state("current.json");
    // Sunshine only notices the app is gone at the client's next request; don't leave the
    // virtual monitor (and an unlocked session) around until then.
    finish(&cfg)
}

/// Is a client watching? Sunshine points the default audio sink at its own sink while a client
/// is connected and puts the previous one back when it leaves. `None` = can't tell.
fn client_connected() -> Option<bool> {
    let out = Command::new("pactl")
        .arg("get-default-sink")
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .starts_with("sink-sunshine"),
    )
}

/// The client left but the game keeps running on the virtual monitor: lock again, screens on,
/// disabled monitors and paused units back. The virtual monitor keeps its mode.
fn stand_down(cfg: &Config) {
    relock();
    if disabled_path().exists() {
        // The reload drops the virtual monitor's runtime rule; put it back as it was.
        let keep = hypr::monitors()
            .into_iter()
            .find(|m| m.name == cfg.host.output)
            .map(|m| format!("{}x{}@{}", m.width, m.height, m.refresh.round() as u32));
        restore_disabled();
        if let Some(mode) = keep {
            let _ = hypr::monitor_rule(&cfg.host.output, &mode, &cfg.host.position);
        }
    }
    resume_units();
}

/// The stream's mouse and keyboard act on this machine's real cursor and focus. The virtual
/// monitor sits apart from the real ones (so a mouse here can't stray onto it), which also means
/// the stream's mouse can't reach it on its own: put the cursor on it and keep it there (it can't
/// cross the gap either), and when focus has gone to a real monitor, give it back to the game.
fn hold_input(output: &str, game_pids: Option<&[i32]>) {
    let Some(m) = hypr::monitors().into_iter().find(|m| m.name == output) else {
        return;
    };
    let inside = |(x, y): (i64, i64)| {
        x >= m.x && y >= m.y && x < m.x + m.width as i64 && y < m.y + m.height as i64
    };
    if !hypr::cursor_pos().is_some_and(inside) {
        let _ = hypr::warp_cursor(m.x + m.width as i64 / 2, m.y + m.height as i64 / 2);
    }
    let Some(pids) = game_pids else {
        return;
    };
    if hypr::active_window().is_some_and(|(_, mon)| mon == m.id) {
        return;
    }
    if let Some(w) = hypr::clients()
        .into_iter()
        .find(|c| c.monitor == m.id && pids.contains(&c.pid))
        .or_else(|| hypr::clients().into_iter().find(|c| c.monitor == m.id))
    {
        let _ = hypr::focus_window(&w.address);
    }
}

/// Windows of the game that opened on a real monitor (launchers, splash screens that pick the
/// "primary" output) are moved onto the streamed one.
fn keep_on_output(id: &str, output: &str) {
    let Some(mon) = hypr::monitor_id(output) else {
        return;
    };
    let Some(ws) = hypr::monitors()
        .into_iter()
        .find(|m| m.name == output)
        .map(|m| m.workspace)
    else {
        return;
    };
    let pids = launch::game_pids(id);
    if pids.is_empty() {
        return;
    }
    for c in hypr::clients() {
        if c.monitor != mon && pids.contains(&c.pid) {
            let _ = hypr::move_window(&c.address, ws);
        }
    }
}

// ── pairing + setup ────────────────────────────────────────────────────────────────────────

fn login_path() -> PathBuf {
    config::config_dir().join("sunshine-login")
}

fn login() -> Result<(String, String), String> {
    let s = std::fs::read_to_string(login_path())
        .map_err(|_| "Sunshine login missing: run `hearth host setup` first".to_string())?;
    let mut it = s.lines();
    match (it.next(), it.next()) {
        (Some(u), Some(p)) => Ok((u.to_string(), p.to_string())),
        _ => Err("Sunshine login file is broken: run `hearth host setup` again".into()),
    }
}

/// `host pin PIN NAME`: answer a Moonlight pairing request (the client runs `moonlight pair`).
pub fn pin(pin: &str, name: &str) -> Result<(), String> {
    let cfg = Config::load();
    let (u, p) = login()?;
    let url = format!("{}/api/pin", cfg.host.sunshine_api.trim_end_matches('/'));
    let curl = |extra: &[&str]| -> Result<serde_json::Value, String> {
        let out = Command::new("curl")
            .args(["-sk", "-m", "5", "-u"])
            .arg(format!("{u}:{p}"))
            .args(extra)
            .arg(&url)
            .output()
            .map_err(|e| format!("curl: {e}"))?;
        serde_json::from_slice(&out.stdout).map_err(|_| {
            format!(
                "Sunshine API: {}",
                String::from_utf8_lossy(&out.stdout).trim()
            )
        })
    };
    // The client that asked: the SSH connection's source address.
    let client_ip = std::env::var("SSH_CLIENT")
        .ok()
        .and_then(|s| s.split_whitespace().next().map(String::from));
    let mut last = String::from("no pairing request arrived");
    // Newer Sunshine wants the pending request's id; wait for the request to show up.
    for _ in 0..30 {
        let pending = curl(&[]).unwrap_or_default();
        let list = pending["pairings"].as_array().cloned().unwrap_or_default();
        let pick = list
            .iter()
            .find(|r| client_ip.is_some() && r["address"].as_str() == client_ip.as_deref())
            .or(if list.len() == 1 { list.first() } else { None });
        let mut body = serde_json::json!({ "pin": pin, "name": name });
        if let Some(id) = pick.and_then(|r| r["id"].as_str()) {
            body["pairing_id"] = id.into();
        } else if pending.get("pairings").is_some() {
            // This Sunshine lists requests but ours isn't there yet.
            std::thread::sleep(Duration::from_millis(500));
            continue;
        }
        let res = curl(&[
            "-H",
            "Content-Type: application/json",
            "-X",
            "POST",
            "-d",
            &body.to_string(),
        ])?;
        if res["status"].as_bool() == Some(true) {
            return Ok(());
        }
        last = res.to_string();
        std::thread::sleep(Duration::from_millis(500));
    }
    Err(format!("Sunshine didn't take the PIN: {last}"))
}

fn sunshine_dir() -> PathBuf {
    match std::env::var_os("XDG_CONFIG_HOME") {
        Some(v) if !v.is_empty() => PathBuf::from(v),
        _ => config::home().join(".config"),
    }
    .join("sunshine")
}

/// Set `key = value` lines in sunshine.conf, keeping everything else.
fn set_conf(text: &str, keys: &[(&str, &str)]) -> String {
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| {
            let k = l.split('=').next().unwrap_or("").trim();
            !keys.iter().any(|(kk, _)| *kk == k)
        })
        .map(String::from)
        .collect();
    for (k, v) in keys {
        lines.push(format!("{k} = {v}"));
    }
    lines.join("\n") + "\n"
}

fn hearth_app(cfg: &Config, me: &str) -> serde_json::Value {
    serde_json::json!({
        "name": cfg.host.app_name,
        "cmd": format!("{me} host session"),
        "prep-cmd": [{
            "do": format!("{me} host display up"),
            "undo": format!("{me} host display down"),
        }],
        "auto-detach": "false",
        "wait-all": "false",
        "exit-timeout": "10",
        "image-path": "",
    })
}

fn random_hex(n: usize) -> String {
    let mut buf = vec![0u8; n];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        let _ = f.read_exact(&mut buf);
    }
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

/// The Sunshine user unit: packages name it differently (the alias only exists once enabled).
fn sunshine_unit() -> String {
    for u in [
        "sunshine.service",
        "app-dev.lizardbyte.app.Sunshine.service",
    ] {
        let found = Command::new("systemctl")
            .args(["--user", "cat", u])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if found {
            return u.into();
        }
    }
    "sunshine.service".into()
}

/// `host setup`: configure Sunshine for hearth (capture the virtual monitor, the Hearth app,
/// a login for pairing) and start it as a user service.
pub fn setup() -> Result<(), String> {
    let cfg = Config::load();
    if Command::new("sunshine").arg("--version").output().is_err() {
        return Err("Sunshine isn't installed (Arch: AUR sunshine-bin).".into());
    }
    let me = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .display()
        .to_string();
    let dir = sunshine_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let conf = dir.join("sunshine.conf");
    let text = std::fs::read_to_string(&conf).unwrap_or_default();
    let mut keys = vec![("output_name", cfg.host.output.as_str())];
    if hypr::available() {
        keys.push(("capture", "wlr"));
    }
    write_atomic(&conf, set_conf(&text, &keys).as_bytes()).map_err(|e| e.to_string())?;

    let apps_path = dir.join("apps.json");
    let mut apps: serde_json::Value = std::fs::read_to_string(&apps_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| serde_json::json!({}));
    if !apps["env"].is_object() {
        apps["env"] = serde_json::json!({});
    }
    let mut list: Vec<serde_json::Value> = apps["apps"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a["name"].as_str() != Some(cfg.host.app_name.as_str()))
        .collect();
    list.push(hearth_app(&cfg, &me));
    apps["apps"] = serde_json::Value::Array(list);
    write_atomic(
        &apps_path,
        serde_json::to_string_pretty(&apps)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    )
    .map_err(|e| e.to_string())?;

    if login().is_err() {
        let (u, p) = ("hearth".to_string(), random_hex(16));
        let st = Command::new("sunshine")
            .args(["--creds", &u, &p])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if !st.success() {
            return Err("sunshine --creds failed".into());
        }
        write_atomic(&login_path(), format!("{u}\n{p}\n").as_bytes()).map_err(|e| e.to_string())?;
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(login_path(), std::fs::Permissions::from_mode(0o600));
    }

    let unit = sunshine_unit();
    let _ = Command::new("systemctl")
        .args(["--user", "enable", &unit])
        .stderr(Stdio::null())
        .status();
    let ok = Command::new("systemctl")
        .args(["--user", "restart", &unit])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    println!(
        "Sunshine set up: app \"{}\" runs `{me} host session` on {} ({}).",
        cfg.host.app_name,
        cfg.host.output,
        if ok {
            "service restarted"
        } else {
            "start the sunshine user service yourself"
        }
    );
    println!("Pair a client from it: hearth remote pair NAME");
    Ok(())
}
