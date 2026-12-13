//! Which look the window uses, picked once at start-up.
//!
//! * **ember** (default): hearth's own warm, square theme (`style.css`), optionally recoloured by
//!   the `pattern` colour-scheme switcher.
//! * **orchard**: a macOS Tahoe look (`orchard.css`) used while the
//!   [orchard](https://github.com/Tjabooo/orchard) desktop is active. It follows orchard's
//!   Light/Dark setting (live) and its accent colour, and leaves the window buttons to orchard's
//!   title bar.
//!
//! `HEARTH_THEME=ember|orchard|orchard-light|orchard-dark` overrides the detection.

use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Ember,
    Orchard,
}

static LOOK: OnceLock<(Look, Option<bool>)> = OnceLock::new();

fn detect() -> (Look, Option<bool>) {
    match std::env::var("HEARTH_THEME").ok().as_deref().map(str::trim) {
        Some("ember") => return (Look::Ember, None),
        Some("orchard") => return (Look::Orchard, None),
        Some("orchard-dark") => return (Look::Orchard, Some(true)),
        Some("orchard-light") => return (Look::Orchard, Some(false)),
        _ => {}
    }
    // `rice` (orchard's switcher) writes the active desktop here and removes the file when you
    // switch back. Hyprland keeps env vars set with hl.env until it restarts, so a leftover
    // ORCHARD=1 only counts when there is no rice state at all.
    let rice = state_home().join("rice");
    match std::fs::read_to_string(rice.join("active")) {
        Ok(a) if a.trim() == "orchard" => (Look::Orchard, None),
        Ok(_) => (Look::Ember, None),
        Err(_) if !rice.exists() && std::env::var("ORCHARD").as_deref() == Ok("1") => {
            (Look::Orchard, None)
        }
        Err(_) => (Look::Ember, None),
    }
}

pub fn look() -> Look {
    LOOK.get_or_init(detect).0
}

pub fn orchard() -> bool {
    look() == Look::Orchard
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn state_home() -> PathBuf {
    std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/state"))
}

fn config_home() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".config"))
}

/// orchard's Light/Dark state file (`light` or `dark`).
pub fn appearance_path() -> PathBuf {
    state_home().join("orchard/appearance")
}

/// orchard's settings (for the accent colour).
pub fn settings_path() -> PathBuf {
    config_home().join("orchard/settings.json")
}

/// Dark or light under orchard: the override, else orchard's appearance file (light if missing,
/// as orchard itself assumes).
pub fn dark() -> bool {
    if let Some(d) = LOOK.get_or_init(detect).1 {
        return d;
    }
    std::fs::read_to_string(appearance_path())
        .map(|s| s.trim() == "dark")
        .unwrap_or(false)
}

/// orchard's Reduce Transparency setting (System Settings → Appearance).
fn reduce_transparency() -> bool {
    std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("reduceTransparency")?.as_bool())
        .unwrap_or(false)
}

/// orchard's accent colour (System Settings → Appearance → theme colour), system blue by default.
fn accent(dark: bool) -> &'static str {
    let name = std::fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("accent")?.as_str().map(str::to_string))
        .unwrap_or_default();
    let (d, l) = match name.as_str() {
        "purple" => ("#a550a7", "#953d96"),
        "pink" => ("#f74f9e", "#e8467c"),
        "red" => ("#ff5257", "#e0383e"),
        "orange" => ("#f7821b", "#f7821b"),
        "yellow" => ("#ffc600", "#fcb827"),
        "green" => ("#62ba46", "#62ba46"),
        "graphite" => ("#8c8c8c", "#8c8c8c"),
        _ => ("#0091ff", "#0088ff"),
    };
    if dark { d } else { l }
}

/// The orchard stylesheet: the colour block for the current appearance, then `orchard.css`.
pub fn orchard_css() -> String {
    let dark = dark();
    let colors: &[(&str, &str)] = if dark {
        &[
            ("window", "#1e1e1e"),
            ("bar", "#2c2c2e"),
            ("sidebar", "#29292b"),
            ("card", "#2c2c2e"),
            ("control", "#3a3a3c"),
            ("control-hover", "#464648"),
            ("field", "#2a2a2c"),
            ("popover", "#2a2a2c"),
            ("fill", "rgba(255,255,255,0.10)"),
            ("fill-strong", "rgba(255,255,255,0.18)"),
            ("group", "rgba(255,255,255,0.05)"),
            ("group-border", "rgba(255,255,255,0.07)"),
            ("separator", "rgba(255,255,255,0.12)"),
            ("label", "rgba(255,255,255,0.88)"),
            ("label2", "rgba(255,255,255,0.55)"),
            ("label3", "rgba(255,255,255,0.32)"),
            ("shadow", "rgba(0,0,0,0.45)"),
            ("red", "#ff453a"),
            ("green", "#30d158"),
            ("orange", "#ff9f0a"),
            ("yellow", "#ffd60a"),
            ("purple", "#bf5af2"),
            ("teal", "#40c8e0"),
            ("grey", "#8e8e93"),
        ]
    } else {
        &[
            ("window", "#ffffff"),
            ("bar", "#ececec"),
            ("sidebar", "#ededef"),
            ("card", "#f5f5f7"),
            ("control", "#ffffff"),
            ("control-hover", "#f2f2f2"),
            ("field", "#ffffff"),
            ("popover", "#f0f0f0"),
            ("fill", "rgba(0,0,0,0.05)"),
            ("fill-strong", "rgba(0,0,0,0.10)"),
            ("group", "rgba(0,0,0,0.035)"),
            ("group-border", "rgba(0,0,0,0.06)"),
            ("separator", "rgba(0,0,0,0.10)"),
            ("label", "rgba(0,0,0,0.85)"),
            ("label2", "rgba(0,0,0,0.50)"),
            ("label3", "rgba(0,0,0,0.28)"),
            ("shadow", "rgba(0,0,0,0.18)"),
            ("red", "#ff3b30"),
            ("green", "#34c759"),
            ("orange", "#ff9500"),
            ("yellow", "#ffcc00"),
            ("purple", "#af52de"),
            ("teal", "#30b0c7"),
            ("grey", "#8e8e93"),
        ]
    };
    let mut s = format!(
        "/* orchard look, {} */\n@define-color accent {};\n",
        if dark { "dark" } else { "light" },
        accent(dark)
    );
    // Liquid Glass (orchard): a translucent body Hyprland blurs (and hyprglass bends), floating
    // panels a shade lighter. orchard's Reduce Transparency keeps the solid colours.
    let glass: &[(&str, &str)] = match (reduce_transparency(), dark) {
        (true, _) => &[],
        (false, true) => &[
            ("window", "rgba(30,30,30,0.78)"),
            ("bar", "rgba(44,44,46,0.55)"),
            ("sidebar", "rgba(255,255,255,0.06)"),
        ],
        (false, false) => &[
            ("window", "rgba(255,255,255,0.78)"),
            ("bar", "rgba(236,236,236,0.55)"),
            ("sidebar", "rgba(255,255,255,0.50)"),
        ],
    };
    for (k, v) in colors {
        let v = glass.iter().find(|(g, _)| g == k).map_or(*v, |(_, g)| *g);
        s.push_str(&format!("@define-color {k} {v};\n"));
    }
    s.push_str(include_str!("orchard.css"));
    s
}

/// A colour for Pango markup under orchard (search hit highlight).
pub fn orchard_accent() -> String {
    accent(dark()).to_string()
}

// ── text ───────────────────────────────────────────────────────────────────────────────────

/// Label classes whose text is hearth's own (never a game name or a path), written in caps for
/// ember. Under orchard they're re-cased the way macOS writes them.
const TITLE_CLASSES: &[&str] = &["nav-name", "grid-title", "dialog-title"];
const SENTENCE_CLASSES: &[&str] = &[
    "side-title",
    "empty-big",
    "k",
    "section-label",
    "group-title",
    "tile-meta",
    "now-meta",
    "hit-crumb",
    "job-phase",
    "key",
    "sys",
    "sys-hot",
    "tool-ok",
    "tool-miss",
];

/// Under orchard, the casing a label with these classes should get (`Some(true)` = Title Case).
pub fn label_case(classes: &str) -> Option<bool> {
    if !orchard() {
        return None;
    }
    let mut out = None;
    for c in classes.split_whitespace() {
        if TITLE_CLASSES.contains(&c) {
            return Some(true);
        }
        if SENTENCE_CLASSES.contains(&c) || c == "lamp" {
            out = Some(false);
        }
    }
    out
}

/// Button text: Title Case under orchard, unchanged under ember.
pub fn button_text(s: &str) -> Cow<'_, str> {
    if orchard() {
        Cow::Owned(glyph_gap(&recase(s, true)))
    } else {
        Cow::Borrowed(s)
    }
}

/// A leading icon glyph gets two spaces before the text: with SF Pro's narrow space a single one
/// lets the icon touch the word.
fn glyph_gap(s: &str) -> String {
    let mut it = s.chars();
    match (it.next(), it.clone().next()) {
        (Some(g), Some(' ')) if is_glyph(g) => format!("{g}  {}", it.as_str().trim_start()),
        _ => s.to_string(),
    }
}

fn is_glyph(c: char) -> bool {
    matches!(c as u32, 0xE000..=0xF8FF | 0xF0000..=0xFFFFD)
}

/// Label text in sentence case under orchard, unchanged under ember.
pub fn sentence(s: &str) -> Cow<'_, str> {
    if orchard() {
        recase(s, false)
    } else {
        Cow::Borrowed(s)
    }
}

/// Title Case under orchard, unchanged under ember.
pub fn title(s: &str) -> Cow<'_, str> {
    if orchard() {
        recase(s, true)
    } else {
        Cow::Borrowed(s)
    }
}

const KEEP_CAPS: &[&str] = &[
    "HDR", "FSR4", "ID", "CPU", "GPU", "DXVK", "VKD3D", "OK", "CLI",
];
const PROPER: &[(&str, &str)] = &[
    ("STEAM", "Steam"),
    ("PROTON", "Proton"),
    ("WINE", "Wine"),
    ("LINUX", "Linux"),
    ("WINDOWS", "Windows"),
    ("LUTRIS", "Lutris"),
    ("HEARTH", "Hearth"),
    ("MANGOHUD", "MangoHud"),
];
const SMALL: &[&str] = &[
    "A", "AN", "THE", "TO", "FROM", "OF", "IN", "ON", "FOR", "AND", "OR", "AT", "BY",
];

/// Re-case the all-caps words of `s` (mixed-case words are left alone): Title Case or sentence
/// case, keeping acronyms, product names and file extensions (`.EXE` → `.exe`).
pub fn recase(s: &str, title: bool) -> Cow<'_, str> {
    let caps =
        |w: &str| w.chars().any(|c| c.is_uppercase()) && !w.chars().any(|c| c.is_lowercase());
    if !s.split(' ').any(caps) {
        return Cow::Borrowed(s);
    }
    let mut first = true;
    let words: Vec<String> = s
        .split(' ')
        .map(|w| {
            let has_word = w.chars().any(char::is_alphanumeric);
            let out = if !caps(w) {
                w.to_string()
            } else {
                let core: String = w.chars().filter(|c| c.is_alphanumeric()).collect();
                if KEEP_CAPS.contains(&core.as_str()) {
                    w.to_string()
                } else if let Some((_, p)) = PROPER.iter().find(|(k, _)| *k == core) {
                    w.replace(core.as_str(), p)
                } else if w.starts_with('.') {
                    w.to_lowercase()
                } else if first || (title && !SMALL.contains(&core.as_str())) {
                    capitalise(w)
                } else {
                    w.to_lowercase()
                }
            };
            if has_word {
                first = false;
            }
            out
        })
        .collect();
    Cow::Owned(words.join(" "))
}

/// First letter upper, the rest lower ("PRE-LAUNCH" → "Pre-launch").
fn capitalise(w: &str) -> String {
    let mut done = false;
    w.chars()
        .flat_map(|c| {
            if c.is_alphabetic() && !done {
                done = true;
                c.to_uppercase().collect::<Vec<_>>()
            } else {
                c.to_lowercase().collect()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::recase;

    #[test]
    fn title_case() {
        assert_eq!(recase("󰇚  INSTALL FROM .EXE", true), "󰇚  Install from .exe");
        assert_eq!(recase("ALL GAMES", true), "All Games");
        assert_eq!(
            recase("BRING BACK REMOVED GAMES", true),
            "Bring Back Removed Games"
        );
        assert_eq!(recase("󰑐  SCANNING…", true), "󰑐  Scanning…");
        assert_eq!(recase("RUN .EXE", true), "Run .exe");
        assert_eq!(recase("󰓎", true), "󰓎");
    }

    #[test]
    fn glyph_gap() {
        assert_eq!(super::glyph_gap("󰉋 Folder"), "󰉋  Folder");
        assert_eq!(super::glyph_gap("󰐊  Play"), "󰐊  Play");
        assert_eq!(super::glyph_gap("Save"), "Save");
    }

    #[test]
    fn sentence_case() {
        assert_eq!(recase("INSTALLS TO", false), "Installs to");
        assert_eq!(recase("APP ID", false), "App ID");
        assert_eq!(
            recase("MANGOHUD ENVIRONMENT", false),
            "MangoHud environment"
        );
        assert_eq!(
            recase("MORE PROTON / WINE FOLDERS", false),
            "More Proton / Wine folders"
        );
        assert_eq!(recase("STEAM · 12 h 5 min", false), "Steam · 12 h 5 min");
        assert_eq!(
            recase("12 GAMES · 3 H PLAYED", false),
            "12 games · 3 h played"
        );
        assert_eq!(recase("󰐊 RUNNING", false), "󰐊 Running");
        assert_eq!(recase("PRE-LAUNCH", false), "Pre-launch");
        assert_eq!(recase("Game resolution", false), "Game resolution");
    }
}
