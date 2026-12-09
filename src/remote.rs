//! Client side of streaming (`[[remotes]]` in config.toml): another machine's library shows up
//! here, and Play streams the game from there with Moonlight.
//!
//! Everything goes over SSH to the other machine's hearth (`hearth host …`), so no extra port or
//! service is needed for the library. The video goes from its Sunshine to Moonlight here.

use crate::config::{Remote, write_atomic};
use crate::host::{ART_KINDS, Listing};
use crate::launch::TAG;
use crate::library::{self, Library};
use crate::model::{Game, Stats, now, slugify};
use crate::{config, hypr};
use std::io::{BufRead, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub fn local_id(remote: &str, rid: &str) -> String {
    format!("{}--{rid}", slugify(remote))
}

fn ssh(r: &Remote, args: &[&str]) -> Command {
    let mut remote_cmd = String::from("PATH=\"$HOME/.local/bin:$PATH\" hearth");
    for a in args {
        remote_cmd.push(' ');
        remote_cmd.push_str(&shell_quote(a));
    }
    let mut c = Command::new("ssh");
    c.args([
        "-o",
        "BatchMode=yes",
        "-o",
        "ConnectTimeout=4",
        "-o",
        "ServerAliveInterval=5",
        &r.ssh,
        &remote_cmd,
    ])
    .stdin(Stdio::null());
    c
}

fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.:/@=".contains(c))
    {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

fn ssh_out(r: &Remote, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = ssh(r, args).output().map_err(|e| format!("ssh: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let err = String::from_utf8_lossy(&out.stderr);
    let msg = err
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim()
        .trim_start_matches("hearth: ")
        .to_string();
    Err(if out.status.code() == Some(255) {
        format!("Can't reach {} over SSH ({msg})", r.name)
    } else if msg.is_empty() {
        format!("{} said no ({})", r.name, out.status)
    } else {
        msg
    })
}

// ── library sync ───────────────────────────────────────────────────────────────────────────

#[derive(Debug, Default)]
pub struct SyncReport {
    pub games: usize,
    pub added: usize,
    pub removed: usize,
}

pub fn sync_all(cfg: &config::Config) -> Vec<(String, Result<SyncReport, String>)> {
    cfg.remotes
        .iter()
        .map(|r| (r.name.clone(), sync(r)))
        .collect()
}

/// Mirror a remote's library: games (as `remote` games), stats and art. Local favorite/hidden
/// choices are kept; games gone from the remote are dropped.
pub fn sync(r: &Remote) -> Result<SyncReport, String> {
    let raw = ssh_out(r, &["host", "list"])?;
    let listing: Listing = serde_json::from_slice(&raw)
        .map_err(|e| format!("{}: unexpected answer from hearth there ({e})", r.name))?;
    let mut lib = Library::load();
    let removed = library::removed_keys();
    let mut rep = SyncReport::default();
    let mut seen = vec![];
    let mut want_art: Vec<(String, String, &'static str)> = vec![]; // (local id, remote id, kind)

    for l in &listing.games {
        let lid = local_id(&r.name, &l.id);
        seen.push(lid.clone());
        if removed.contains(&format!("remote:{}:{}", r.name, l.id)) {
            continue;
        }
        let existing = lib.get(&lid).cloned();
        let mut g = existing.clone().unwrap_or_else(|| Game {
            hidden: l.hidden,
            favorite: l.favorite,
            added: if l.added > 0 { l.added } else { now() },
            ..Default::default()
        });
        g.id = lid.clone();
        g.name = l.name.clone();
        g.runner = l.runner;
        g.source = l.source;
        g.steam_appid = l.steam_appid;
        g.remote = Some(r.name.clone());
        g.remote_id = Some(l.id.clone());
        if existing.as_ref() != Some(&g) {
            lib.upsert(g).map_err(|e| e.to_string())?;
            if existing.is_none() {
                rep.added += 1;
            }
        }
        if library::load_stats(&lid) != l.stats {
            let _ = library::save_stats(&lid, &l.stats);
        }
        for (k, kind) in ART_KINDS {
            let marker = art_marker(&lid, k);
            let have = std::fs::read_to_string(&marker).unwrap_or_default();
            match l.art.get(k) {
                Some(stamp) if *stamp != have || !library::art_path(&lid, kind).is_file() => {
                    want_art.push((lid.clone(), l.id.clone(), k));
                }
                None if !have.is_empty() => {
                    let _ = std::fs::remove_file(library::art_path(&lid, kind));
                    let _ = std::fs::remove_file(&marker);
                }
                _ => {}
            }
        }
    }
    rep.games = listing.games.len();

    // Drop games the remote no longer has.
    let prefix = format!("{}--", slugify(&r.name));
    for g in lib.games.clone() {
        if g.remote.as_deref() == Some(r.name.as_str()) && !seen.contains(&g.id) {
            debug_assert!(g.id.starts_with(&prefix));
            let _ = std::fs::remove_file(config::games_dir().join(format!("{}.toml", g.id)));
            rep.removed += 1;
        }
    }

    if !want_art.is_empty() {
        fetch_art(r, &listing, &want_art)?;
    }
    Ok(rep)
}

fn art_marker(lid: &str, kind: &str) -> std::path::PathBuf {
    config::art_dir().join(lid).join(format!(".remote-{kind}"))
}

fn fetch_art(
    r: &Remote,
    listing: &Listing,
    want: &[(String, String, &'static str)],
) -> Result<(), String> {
    let args: Vec<String> = want
        .iter()
        .map(|(_, rid, k)| format!("{rid}:{k}"))
        .collect();
    let mut all = vec!["host", "art"];
    all.extend(args.iter().map(String::as_str));
    let mut child = ssh(r, &all)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut rd = std::io::BufReader::new(child.stdout.take().ok_or("no stdout")?);
    let mut line = String::new();
    loop {
        line.clear();
        if rd.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let mut it = line.split_whitespace();
        let (Some(rid), Some(k), Some(len)) = (it.next(), it.next(), it.next()) else {
            break;
        };
        let len: usize = len.parse().map_err(|_| "bad art header")?;
        let mut data = vec![0u8; len];
        rd.read_exact(&mut data).map_err(|e| e.to_string())?;
        let Some((_, kind)) = ART_KINDS.iter().find(|(n, _)| *n == k) else {
            continue;
        };
        let Some(g) = listing.games.iter().find(|g| g.id == rid) else {
            continue;
        };
        let lid = local_id(&r.name, rid);
        let _ = write_atomic(&library::art_path(&lid, *kind), &data);
        if let Some(stamp) = g.art.get(k) {
            let _ = write_atomic(&art_marker(&lid, k), stamp.as_bytes());
        }
    }
    let _ = child.wait();
    Ok(())
}

// ── waking ─────────────────────────────────────────────────────────────────────────────────

fn reachable(r: &Remote) -> bool {
    Command::new("ssh")
        .args([
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=3",
            &r.ssh,
            "true",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn parse_mac(s: &str) -> Option<[u8; 6]> {
    let parts: Vec<u8> = s
        .split([':', '-'])
        .filter_map(|p| u8::from_str_radix(p, 16).ok())
        .collect();
    parts.try_into().ok()
}

/// Wake-on-LAN magic packet to the broadcast address.
pub fn wake(r: &Remote) -> Result<(), String> {
    let mac =
        parse_mac(&r.mac).ok_or_else(|| format!("{} has no valid `mac` to wake it", r.name))?;
    let mut pkt = vec![0xffu8; 6];
    for _ in 0..16 {
        pkt.extend_from_slice(&mac);
    }
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    sock.set_broadcast(true).map_err(|e| e.to_string())?;
    for port in [9, 7] {
        sock.send_to(&pkt, ("255.255.255.255", port))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn ensure_awake(r: &Remote) -> Result<(), String> {
    if reachable(r) {
        return Ok(());
    }
    if r.mac.is_empty() {
        return Err(format!("{} doesn't answer", r.name));
    }
    crate::launch::notify(
        &format!("Waking {}", r.name),
        "The game starts when it's up.",
    );
    wake(r)?;
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_secs(3));
        if reachable(r) {
            // SSH comes up before the desktop session and Sunshine.
            std::thread::sleep(Duration::from_secs(10));
            return Ok(());
        }
    }
    Err(format!("{} didn't wake up within 2 minutes", r.name))
}

// ── playing ────────────────────────────────────────────────────────────────────────────────

/// Stream size and rate: config first, else this machine's focused monitor.
fn mode(r: &Remote) -> (u32, u32, u32) {
    let mon = hypr::focused_monitor();
    let w = if r.width > 0 {
        r.width
    } else {
        mon.as_ref().map(|m| m.width).unwrap_or(1920)
    };
    let h = if r.height > 0 {
        r.height
    } else {
        mon.as_ref().map(|m| m.height).unwrap_or(1080)
    };
    let f = if r.fps > 0 {
        r.fps
    } else {
        mon.as_ref().map(|m| m.refresh.round() as u32).unwrap_or(60)
    };
    (w, h, f.max(30))
}

pub fn moonlight_argv(r: &Remote) -> Vec<String> {
    let (w, h, f) = mode(r);
    let mut a: Vec<String> = vec![
        "moonlight".into(),
        "stream".into(),
        r.moonlight_address(),
        r.app_name().into(),
        "--resolution".into(),
        format!("{w}x{h}"),
        "--fps".into(),
        f.to_string(),
        "--display-mode".into(),
        if r.display_mode.is_empty() {
            "fullscreen".into()
        } else {
            r.display_mode.clone()
        },
    ];
    if r.bitrate_kbps > 0 {
        a.push("--bitrate".into());
        a.push(r.bitrate_kbps.to_string());
    }
    if !r.codec.is_empty() && r.codec != "auto" {
        a.push("--video-codec".into());
        a.push(r.codec.clone());
    }
    a.extend(r.moonlight_args.iter().cloned());
    a
}

fn remote_for<'a>(g: &Game, cfg: &'a config::Config) -> Result<(&'a Remote, String), String> {
    let name = g.remote.as_deref().ok_or("not a streamed game")?;
    let r = cfg
        .remote(name)
        .ok_or_else(|| format!("No [[remotes]] entry called {name} in config.toml"))?;
    let rid = g
        .remote_id
        .clone()
        .ok_or("streamed game without remote_id")?;
    Ok((r, rid))
}

/// The supervisor for a streamed game: wake the remote, tell it which game, run Moonlight until
/// the stream ends, then copy the play time back.
pub fn play(g: &Game, cfg: &config::Config, running: impl Fn(&str)) -> Result<(), String> {
    let (r, rid) = remote_for(g, cfg)?;
    ensure_awake(r)?;
    ssh_out(r, &["host", "prepare", &rid])?;

    let argv = moonlight_argv(r);
    let _ = std::fs::create_dir_all(config::log_dir());
    let log = config::log_dir().join(format!("{}.log", g.id));
    let f = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    {
        use std::io::Write;
        let mut f2 = f.try_clone().map_err(|e| e.to_string())?;
        let _ = writeln!(
            f2,
            "# {} (streamed from {})\n# {}\n",
            g.name,
            r.name,
            argv.join(" ")
        );
    }
    let f2 = f.try_clone().map_err(|e| e.to_string())?;
    let t0 = Instant::now();
    let mut child = Command::new(&argv[0])
        .args(&argv[1..])
        .env(TAG, &g.id)
        .stdin(Stdio::null())
        .stdout(Stdio::from(f))
        .stderr(Stdio::from(f2))
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "Moonlight isn't installed (moonlight-qt)".to_string()
            } else {
                format!("Couldn't start Moonlight: {e}")
            }
        })?;
    running("running");
    if !matches!(r.display_mode.as_str(), "windowed" | "borderless") {
        ensure_fullscreen(child.id() as i32);
    }
    let st = child.wait().map_err(|e| e.to_string())?;

    // Play time is counted over there; copy it back.
    if let Ok(raw) = ssh_out(r, &["host", "stats", &rid])
        && let Ok(s) = serde_json::from_slice::<Stats>(&raw)
    {
        let _ = library::save_stats(&g.id, &s);
    }
    if !st.success() && t0.elapsed() < Duration::from_secs(15) {
        let tail = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty() && !l.starts_with('#'))
            .unwrap_or("")
            .to_string();
        return Err(format!("Stream didn't start ({st}). {tail}"));
    }
    Ok(())
}

/// Moonlight asks for fullscreen, but not every compositor setup honours the request: once its
/// stream window shows up, make it fullscreen.
fn ensure_fullscreen(pid: i32) {
    std::thread::spawn(move || {
        // Moonlight shows a "starting" window first, then the stream window, and its own
        // fullscreen request can land and be undone during start-up. Watch its windows for a
        // while: one that stays windowed for over a second gets fullscreened (a few tries each).
        let mut windowed_since: std::collections::HashMap<String, Instant> = Default::default();
        let mut tries: std::collections::HashMap<String, u32> = Default::default();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(45) && library::pid_alive(pid) {
            std::thread::sleep(Duration::from_millis(300));
            for c in hypr::clients().into_iter().filter(|c| c.pid == pid) {
                if c.fullscreen {
                    windowed_since.remove(&c.address);
                    continue;
                }
                let since = *windowed_since
                    .entry(c.address.clone())
                    .or_insert_with(Instant::now);
                let n = tries.entry(c.address.clone()).or_insert(0);
                if since.elapsed() > Duration::from_millis(1200) && *n < 4 {
                    *n += 1;
                    let _ = hypr::fullscreen(&c.address);
                    windowed_since.remove(&c.address);
                }
            }
        }
    });
}

/// Stop: close the stream here and the game over there.
pub fn stop(g: &Game, cfg: &config::Config) -> Result<(), String> {
    let (r, rid) = remote_for(g, cfg)?;
    for pid in crate::launch::game_pids(&g.id) {
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    ssh_out(r, &["stop", &rid]).map(|_| ())
}

/// Pair Moonlight here with Sunshine there: Moonlight shows a PIN request, the remote's hearth
/// answers it through Sunshine's API.
pub fn pair(r: &Remote) -> Result<(), String> {
    ensure_awake(r)?;
    let pin: String = {
        let mut b = [0u8; 4];
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            let _ = f.read_exact(&mut b);
        }
        b.iter().map(|x| char::from(b'0' + x % 10)).collect()
    };
    let mut child = Command::new("moonlight")
        .args(["pair", &r.moonlight_address(), "--pin", &pin])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| format!("Couldn't start Moonlight: {e}"))?;
    let me = crate::host::hostname();
    if let Err(e) = ssh_out(r, &["host", "pin", &pin, &me]) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(e);
    }
    // Sunshine took the PIN, so the pair is made. Moonlight's pair window doesn't always close
    // by itself afterwards: give it a moment, then close it.
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(8) {
        if let Ok(Some(st)) = child.try_wait() {
            return if st.success() {
                Ok(())
            } else {
                Err(format!("moonlight pair failed ({st})"))
            };
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
    Ok(())
}
