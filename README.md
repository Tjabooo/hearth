# hearth

[![CI](https://github.com/Tjabooo/hearth/actions/workflows/ci.yml/badge.svg)](https://github.com/Tjabooo/hearth/actions/workflows/ci.yml) [![Release](https://img.shields.io/github/v/release/Tjabooo/hearth?include_prereleases&sort=semver)](https://github.com/Tjabooo/hearth/releases) [![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

A game launcher for Linux that puts Steam, Lutris, repacks and portable games in one library, with
per-game Proton/Wine, MangoHud, gamemode and gamescope settings, and a one-click "install from .exe".
Use it as a Lutris alternative, or on top of Lutris: it reads your Lutris and Steam libraries as they are.

![hearth launching Stardew Valley through Steam and loading a save](docs/demo.gif)

![hearth](docs/screenshot.png)

## Features

- **Finds your games on its own**
  - Steam libraries (every library folder, play time and last-played from Steam, cached cover art)
  - Lutris (games, play time, runner, prefix, environment, gamescope and pre-launch settings)
  - Game folders such as `~/Games`: repacks (FitGirl, DODI, …), portable Windows games, native
    games and AppImages. The main `.exe` is picked by name, size and depth; uninstallers,
    redistributables and crash handlers are skipped.
  - Games installed inside Wine prefixes (`C:\Games`, Program Files, the user folder)
  - `.desktop` entries in the Game category (Flatpaks, emulators)
- **Install from .exe**: pick a `setup.exe`, hearth makes a fresh prefix, points the installer at
  your games folder (`X:\Games\<name>` for Inno Setup and NSIS installers) and adds the game when the
  installer is done. It keeps running if you close the window.
- **Per-game settings like Lutris**, each one either set or inherited from your defaults:
  Proton build (GE-Proton, Steam Proton, any build with a `proton` script) or Wine build, prefix,
  arguments, working folder, ntsync/fsync/esync, FSR 4 upgrade, Wine Wayland driver, WineD3D,
  DXVK HUD, MangoHud (plus extra MangoHud config), gamemode, gamescope (resolution, refresh, upscaler,
  cursor grab, HDR, extra flags), CPU set, nice level, launch wrapper, pre-launch and post-exit
  scripts, stop-prefix-on-exit, environment variables.
- **Prefix tools**: run any `.exe` in a game's prefix (patches, trainers), winecfg, regedit, winetricks.
- **Play time** counted per game, including launchers that fork and exit (every process started for
  the game is tracked), merged with what Steam and Lutris already counted.
- **Cover art** from Steam's library art; for non-Steam games hearth looks the title up on the Steam
  store, then Lutris.net (only the title is sent; can be turned off). Games with no cover anywhere
  show the icon pulled out of their own `.exe`.
- **Stream games from another machine**: list a second PC under `[[remotes]]` and its whole library
  shows up next to yours (covers, play time, a tag with the machine's name). Play wakes it if it's
  asleep, starts the game there on a virtual monitor sized to your screen and opens the stream
  fullscreen here, through [Sunshine](https://github.com/LizardByte/Sunshine) and
  [Moonlight](https://moonlight-stream.org). Quit the game and the stream closes by itself.
- **CLI** for scripts and app launchers: `hearth launch <id>`, `hearth list`, `hearth scan`.

## Install

Needs GTK 4.16+, Rust, and for Windows games a Proton build (e.g. GE-Proton) plus ideally
[umu-launcher](https://github.com/Open-Wine-Components/umu-launcher). Optional: gamescope,
gamemode, MangoHud, winetricks, curl (cover art).

```sh
# Arch
sudo pacman -S --needed gtk4 rust curl
yay -S umu-launcher      # optional but recommended

git clone https://github.com/Tjabooo/hearth
cd hearth
./install.sh             # ~/.local/bin/hearth + desktop entry + icon
```

## Usage

Open **Hearth** from your app launcher, or run `hearth`.

| | |
|---|---|
| `Enter` | play the selected game |
| type or `/` | search |
| `F5` | scan for new games |
| `Ctrl+,` | preferences |

```sh
hearth scan --art            # find new games, fetch missing covers
hearth list                  # id, runner, play time, name
hearth launch <id>           # start a game (returns right away)
hearth launch <id> --dry-run # print the exact command and environment
hearth stop <id>
hearth install ~/Downloads/Some\ Game\ \[FitGirl\ Repack\]/setup.exe
hearth runners               # Proton/Wine builds and tools found
```

## Configuration

`~/.config/hearth/config.toml` (created on first run, also editable in Preferences):

```toml
game_dirs = ["~/Games"]                 # every sub-folder is a game
prefix_dirs = ["~/Games/Prefixes"]      # one prefix per sub-folder; games inside are found
install_root = "~/Games"                # where "Install from .exe" installs to
prefix_root = "~/Games/Prefixes"        # where new prefixes go
steam_command = ["steam", "steam://rungameid/{appid}"]
wrapper = []                            # e.g. ["mullvad-exclude"]; per game: "Use launch wrapper"

[mangohud_env]                          # what "MangoHud on" sets
MANGOHUD = "1"

[defaults]                              # every game inherits these unless it overrides them
proton = "latest"                       # newest GE-Proton
mangohud = false
gamemode = true
```

Games live in `~/.config/hearth/games/<id>.toml`, play time in `~/.local/share/hearth/stats/`,
cover art in `~/.local/share/hearth/art/<id>/`, launch logs in `~/.local/state/hearth/logs/`.

## Looks

hearth picks its look when it starts:

- **ember** (default): dark brown and orange, square panels, JetBrains Mono. If the
  [pattern](https://github.com/Tjabooo/pattern) colour-scheme switcher is installed, hearth takes
  its colours from the active pattern theme and follows a switch while it's open.
- **orchard**: a macOS Tahoe look, used while the [orchard](https://github.com/Tjabooo/orchard)
  desktop is active. Unified toolbar under orchard's title bar (hearth draws no window buttons of its
  own there), a floating rounded sidebar with the search field and coloured symbols, big rounded
  cover cards, an inspector panel, capsule buttons, SF Pro, Title Case labels and orchard's accent
  colour. It follows orchard's Light / Dark switch while hearth is open.

orchard counts as active when `${XDG_STATE_HOME:-~/.local/state}/rice/active` says `orchard`, or,
on systems without that file's folder, when `ORCHARD=1` is set. Light / Dark comes from
`${XDG_STATE_HOME:-~/.local/state}/orchard/appearance`, the accent from
`~/.config/orchard/settings.json`. Switching desktops while hearth is open applies on the next start.

Force a look (for testing or by taste):

```sh
HEARTH_THEME=ember hearth
HEARTH_THEME=orchard hearth        # follows orchard's Light / Dark
HEARTH_THEME=orchard-light hearth  # or orchard-dark
```

## Streaming from another machine

Games stay on the machine that has them (the *host*, usually the desktop with the big GPU); the
*client* (a laptop) shows that library and streams the game.

**Host** (needs hearth, [Sunshine](https://github.com/LizardByte/Sunshine), Hyprland, and an SSH
server the client can log into with a key):

```sh
hearth host setup   # Sunshine: capture hearth's virtual monitor, add the "Hearth" app, start it
```

Let the client reach Sunshine through your firewall: TCP 47984, 47989, 48010 and UDP 47998–48000.

**Client** (needs hearth and [Moonlight](https://moonlight-stream.org)), in `config.toml`:

```toml
[[remotes]]
name = "desktop"                 # shown on the tiles
ssh = "desktop"                  # SSH host alias or user@host (key login, no password prompt)
address = "192.168.1.20"         # what Moonlight connects to (default: the ssh host)
mac = "aa:bb:cc:dd:ee:ff"        # optional: wake it with wake-on-LAN when it's asleep
# width/height/fps = 0 use this machine's monitor; bitrate_kbps = 0 is Moonlight's default
# codec = "auto" | "H.264" | "HEVC" | "AV1"; display_mode = "fullscreen" | "borderless" | "windowed"
```

Then once: `hearth remote pair desktop` (hearth answers Sunshine's PIN prompt for you over SSH).
The library syncs on every scan (`F5`, or `hearth remote sync`).

What happens on Play:

1. The client asks the host over SSH which game to start (`hearth host prepare`), waking it first if
   needed, then runs `moonlight stream <host> Hearth` at the client's resolution and refresh rate.
2. Sunshine runs `hearth host display up`: a headless Hyprland output at exactly that size, placed far
   from the real monitors so the cursor can't wander onto it, and focused so the game opens there.
3. Sunshine's app command, `hearth host session`, starts the game with the normal launcher on that
   output and lasts as long as the game. Game windows that land on a real monitor are moved over.
   An idle inhibitor keeps the host from locking or blanking mid-game.
4. If the host's screen was locked, it is unlocked for the stream with its real monitors switched
   off, and locked again when the stream ends (`[host] unlock_for_stream = false` to leave the lock
   alone; the stream then shows the lock screen until you unlock).
5. Preferences → Streaming → **Pause recorders** (`[host] pause_while_streaming`, on by default) stops
   the listed systemd user units (`pause_units`) for the length of a stream and starts them again
   when the game closes or the client leaves: screen recorders and replay buffers share the GPU's
   video encoder with the stream and cause hitches when it's saturated. The page also lists running
   services that look like recorders.
6. The game exits: the session ends, the virtual monitor goes, Moonlight closes, and the play time
   (counted on the host) is copied back. Stop in hearth quits the game on the host. Closing
   Moonlight with `Ctrl+Alt+Shift+Q` leaves the game running; Play again picks it back up.

## How it works

- The window never runs a game itself: Play starts `hearth run <id>` in its own session. That
  supervisor runs the pre-launch script, starts the game with `HEARTH_GAME=<id>` in its environment,
  and keeps counting until no process with that tag is left (Wine's own background processes don't
  count), then runs the post-exit script. Steam games are handed to Steam and followed through
  Steam's `reaper` process.
- Windows games run through `umu-run` with `PROTONPATH` set to the chosen build (plain
  `proton waitforexitandrun` if umu isn't installed). Wrappers are applied innermost first:
  gamescope, gamemoderun, taskset, then your launch wrapper.
- Installs run as `hearth install …` jobs. Wine assigns some drive letters to mount points by itself
  (often `X:` → home), so hearth uses whichever drive already reaches the games folder or maps a
  free one, passes `/DIR=` (Inno Setup) or `/D=` (NSIS) so the installer suggests the right folder,
  waits for the installer and everything it spawned, then picks the new folder's main `.exe`.

## License

MIT
