# Sirius OS Audio

Two local music desktop apps on one shared Rust engine.

| App | UI | Best for |
| --- | --- | --- |
| **Rigel** | GTK4 + libadwaita | The player: transport, now playing, library, playlists, tray, MPRIS |
| **Bellatrix** | GTK4 + libadwaita | The library: search/sort, multi-select, tags, playlists, duplicates, visualizer |

Rigel and Bellatrix share the same library database and the same playback
daemon. Add music in one app and it is available in the other immediately.

The shared `sirius-media` crate lives in a sibling checkout:

```text
sirius-os-media/
sirius-os-audio/
```

Keep both repositories cloned side by side. The AppImage and COPR workflows
check out both automatically.

**Status:** working desktop release (Rigel 0.1.x, Bellatrix 0.2.x) under active daily-use testing.

**Download:** [Rigel 0.1.58 AppImage](https://github.com/jonathonp3/sirius-os-audio/releases/download/latest/Rigel-0.1.58.AppImage) · [Bellatrix 0.2.24 AppImage](https://github.com/jonathonp3/sirius-os-audio/releases/download/latest/Bellatrix-0.2.24.AppImage) · [Latest release](https://github.com/jonathonp3/sirius-os-audio/releases/tag/latest)

Bundled Rigel 0.1.58 and Bellatrix 0.2.24 add the shared headless MCP server
to the AppImages, with `--mcp` entry points for agent control. They retain the
smart Liked Songs, table, and daemon-sharing improvements from the preceding
release. The preceding release added the Liked Songs smart playlist and Like
stars, and bundles the updated audio engine with schema v2 likes support and
the guard that keeps the shared daemon alive while another Sirius Audio app is
still connected.

## Screenshots

![Rigel player window](screenshots/rigel.png)

![Bellatrix library window](screenshots/bellatrix.png)

## Features

- Local FLAC, AAC/M4A, MP3, Opus/WebM and Ogg playback
- Gapless scheduling and optional crossfade
- Multiple library roots
- Library search across title, artist, album, year, genre and path
- Album/year/genre field search, album sorting, and visible-result-only multi-selection
- Playlists: create, rename, add, remove, sort from headers, reorder and export M3U8
- Rigel queue Save, Clear, and Export controls matching Pictor's playlist header
- Shared media detection, M3U8, and tag-writing code via the sibling `sirius-os-media` crate
- Grouped, theme-aware right-click track menus in Rigel and Bellatrix: Add to Queue, Add to Playlist, browse Genre/Artist/Album, cut, copy, paste, remove, and Properties
- Matching multi-selection in the library and playlists
- GNOME-native icon-only header, transport, sidebar and action controls with native dialogs and About windows
- Rigel now-playing artwork normalized to a fixed 280×280 square, with a thinner compact transport dock
- Rhythmbox-style track table in Rigel: Title, Genre, Artist, Album and Time columns, a persistent Like column, click-to-sort headers and readable system-font rows
- Same Rhythmbox-style table in Bellatrix Library, Playlist and Queue, plus Year, 40px album art and a Like column with click-to-sort headers
- Smart Liked Songs in Bellatrix and Rigel: persistent per-track star toggles, pinned smart playlist views, and live counts
- Optional Bellatrix checkbox mode, hidden by default and enabled from the sidebar
- Window-size percentage settings in Bellatrix and Rigel, 80–120% with 100% default
- Drag playlist entries to reorder them
- Tag editing for common text fields and front cover
- Duplicate detection with optional removal from the app and disk
- Missing-track tracking, rescan and library reset
- Shuffle playback without changing stored queue/playlist order
- Headless MCP stdio server (`sirius-audio mcp`) for agent control of playback, queue, search, likes and playlists
- Spectrum visualizer
- MPRIS metadata and artwork for desklets, media keys and remotes
- System tray with Show, Hide to tray and Quit
- Follows the system GTK theme and color scheme, including bundled Sweet and Space-dark overlays
- Rigel window size as a percentage of the primary monitor

## Agent support

The `sirius-audio` engine includes an MCP stdio server so agents can control
the real, already-running daemon without a UI. Start the daemon first (or
launch Rigel or Bellatrix); the engine's MCP mode never starts a daemon itself.

```bash
./target/release/sirius-audio daemon
./target/release/sirius-audio mcp
```

RPM installations can use
`/usr/libexec/sirius-audio-rigel/sirius-audio mcp`. Configure the command as a
stdio MCP server with the `mcp` argument. The server identifies itself as
`sirius-audio` and exposes tools for state, transport, seek, volume,
repeat/shuffle, library search, likes, and queue and playlist operations. It
does not expose library-root changes, scans, tag edits, playlist deletion,
settings, shutdown, or raw RPC passthrough, and it never reads SQLite directly.
If the daemon is unreachable, tool calls return a clean `isError` result that
explains how to start it.

AppImage installations expose the server through their AppRun wrapper:

```bash
/path/to/Rigel-<version>.AppImage --mcp
/path/to/Bellatrix-<version>.AppImage --mcp
```

The wrapper starts the shared daemon first if needed, then runs the MCP server.

See [Agent support](docs/AGENT.md) for the exact invocation, socket selection,
tool list, id and unit semantics, playback/connection behavior, and safety
scope.

## Install

### COPR RPM (Wolf-OS)

Rigel and Bellatrix are available as `sirius-os-rigel` and
`sirius-os-bellatrix` from COPR:

```bash
sudo curl -Lo /etc/yum.repos.d/_copr_jonathonp3-sirius-os.repo \
  "https://copr.fedorainfracloud.org/coprs/jonathonp3/sirius-os/repo/fedora-$(rpm -E %fedora)/jonathonp3-sirius-os-fedora-$(rpm -E %fedora).repo"
sudo rpm-ostree install sirius-os-rigel sirius-os-bellatrix
sudo systemctl reboot
```

Each package includes the shared `sirius-audio` daemon and a launcher that
starts it when needed, so either app can be installed independently. When both
are installed, they use the same user data directory and daemon socket.

Release tags are `rigel-v<version>` and `bellatrix-v<version>`; pushing a tag
builds an SRPM with vendored Cargo dependencies, submits it to COPR, and
attaches it to a draft GitHub release.

### AppImage

Gearlever is the supported way to install and update Rigel and Bellatrix. See
[docs/gearlever-releases.md](docs/gearlever-releases.md) for the release
contract and update procedure.

For manual testing, download the latest release:

https://github.com/jonathonp3/sirius-os-audio/releases/tag/latest

You need both files if you want both apps:

```text
Rigel-0.1.58.AppImage
Bellatrix-0.2.24.AppImage
```

The same download → verify → run pattern works for either app, just like
installing a HandBrake or other desktop AppImage.

The AppImages are built in GitHub Actions inside a Fedora 45 container using
Fedora's GTK4, libadwaita, ALSA, Wayland, and X11 development packages. The
installed AppImages use the host Fedora libraries.

### 1. Download

```bash
mkdir -p ~/Applications
cd ~/Applications
```

Download the two AppImages, their `.sha256` files and optionally their `.zsync`
files from the latest release. Put them in `~/Applications`.

### 2. Verify the download

```bash
cd ~/Applications
sha256sum -c Rigel-0.1.58.AppImage.sha256
sha256sum -c Bellatrix-0.2.24.AppImage.sha256
```

Both commands should print `OK`.

### 3. Make them executable

```bash
chmod +x ~/Applications/Rigel-0.1.58.AppImage
chmod +x ~/Applications/Bellatrix-0.2.24.AppImage
```

### 4. Run

```bash
~/Applications/Rigel-0.1.58.AppImage
~/Applications/Bellatrix-0.2.24.AppImage
```

You can also double-click an AppImage in Files. If your desktop asks whether to
trust or execute the file, allow it.

On first launch the AppImage wrapper starts the shared `sirius-audio` daemon if
it is not already running. The daemon is a separate process on purpose: both
apps can be open at once and share playback, queue, library and playlists.

## Integrate with Gearlever

Gearlever is the supported way to install and update the AppImages on GNOME.
It creates the desktop entry and icon and tracks updates.

For each app, for example Rigel:

1. Open **Gearlever**.
2. Choose **Add AppImage** / **Install**.
3. Select `~/Applications/Rigel-0.1.58.AppImage`.
4. Turn on integration when prompted.
5. Repeat with `Bellatrix-0.2.24.AppImage`.

After integration, Rigel and Bellatrix appear in the application grid like any
other native app. This is the same integration flow used for other AppImages
such as HandBrake.

The AppImage includes the app's own icon and `.desktop` metadata, so Gearlever
does not need any extra files from you.

## Updating

Gearlever is the supported update path:

1. Quit the running app from the tray (**Quit**).
2. Open Gearlever and update the app.
3. Launch it again.

The release also includes `.zsync` files. Tools that support zsync (including
Gearlever) can use them to download only changed blocks. The `.sha256` file is
for verification.

Do not replace files under `~/.local/appimages/` by hand; that bypasses the
recorded version and breaks updates. See
[docs/gearlever-releases.md](docs/gearlever-releases.md).

If an AppImage says it cannot mount, try:

```bash
./Rigel-0.1.58.AppImage --appimage-extract-and-run
```

That extracts the AppImage to a temporary directory and runs it without FUSE.

## Tray and background behavior

- Closing the window **hides/minimizes the app to the system tray**.
- Playback continues while the app is in the background.
- Tray menu:
  - **Show Rigel / Show Bellatrix** — restore the window
  - **Hide … to tray** — run in the background
  - **Quit …** — stop the app; the shared daemon stops only if no other
    Sirius Audio app is still connected
- On GNOME, the **AppIndicator/KStatusNotifierItem** extension is required for
  the tray icon and menu. The system tray protocol is the freedesktop
  StatusNotifierItem standard.

Because the daemon is shared, quitting one app while the other is still open
leaves playback available to the remaining app. A normal **Tray → Quit** is
ignored by the daemon while another client is connected; the last connected
app can stop it. An explicit `force: true` shutdown bypasses that guard.

## Data and configuration

```text
~/.local/share/sirius-os-audio/library.db     library, queue, playlists, settings
~/.local/share/sirius-os-audio/art/           extracted album art cache
$XDG_RUNTIME_DIR/sirius-audio.sock             daemon socket
```

## Theme integration

Rigel and Bellatrix follow the system GTK theme and color scheme, including
light/dark mode and the system accent color. They also apply bundled Sweet and
Space-dark libadwaita color overlays automatically, with optional per-user
overrides at `~/.local/share/themes/<gtk-theme>/libadwaita/{light,dark}.css`.
There is no app-specific theme selector or palette file. Both settings windows
include an **About** button.

Selecting a supported theme with the Quick Theme Switcher extension—or
changing `gtk-theme` or `color-scheme` another way—updates the open window
without a restart. There is no per-app switch to enable. See
[App theme integration](https://github.com/jonathonp3/sirius-os-themes/blob/main/docs/app-theme-integration.md)
for the switch flow, bundled variants, and resolution order.

## Library reset and missing files

- **Rescan** rechecks configured roots and marks removed files as missing.
- **Remove missing tracks** removes those entries from the app without deleting
  files.
- **Reset library** clears roots, tracks, queue entries and playlist entries
  while leaving the audio files on disk untouched.

Rigel and Bellatrix use the same database, so a reset or scan in one is visible
in the other.

## Build from source

Requirements: Rust toolchain, GTK4, libadwaita, ALSA/PipeWire and the normal
Rust build tools.

```bash
git clone https://github.com/jonathonp3/sirius-os-audio.git
cd sirius-os-audio
cargo build --release -p sirius-audio-engine -p rigel -p bellatrix
```

The local test binaries are:

```bash
./target/release/sirius-audio daemon
./target/release/rigel
./target/release/bellatrix
```

AppImage builds are produced by GitHub Actions from this repository. See
[docs/PACKAGING.md](docs/PACKAGING.md) for the release rules.

## Architecture

```text
Rigel (GTK4) ─────┐
Bellatrix (GTK4) ─┼── JSON-RPC over a Unix socket ── sirius-audio daemon
sirius-audio CLI ─┤
sirius-audio mcp ─┘
```

The daemon is the only process that decodes audio, owns the output device,
holds the library database and advances the queue. The apps are clients. That
is why Rigel can play while Bellatrix edits the queue and why both see the same
data.

## Known limitations

- Rigel tag editing covers common text fields; front-cover editing remains
  Bellatrix-only.
- Rigel has no full playlist editor; playlist create, rename, delete and reorder
  remain Bellatrix-only.
- Bellatrix M3U8 import is not implemented.
- Smart playlists, streaming, radio, podcasts, ripping, DSP/EQ and remote sync
  are outside the current scope.

## Docs

- [Product and engineering specification](docs/SPEC.md)
- [Engine protocol](docs/PROTOCOL.md)
- [Agent support](docs/AGENT.md)
- [UI and album art rules](docs/UI.md)
- [Database schema](docs/SCHEMA.md)
- [AppImage packaging and release rules](docs/PACKAGING.md)
