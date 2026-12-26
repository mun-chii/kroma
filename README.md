<p align="center">
  <img src="assets/kroma.png" width="96" alt="kroma logo" />
</p>

<h1 align="center">kroma</h1>

<p align="center">
  A fast, lightweight peripheral lighting and control app built with <b>Rust</b> and <b>GPUI</b>.
</p>

---

## Overview

**kroma** provides a single minimal interface for managing peripheral lighting, effects, and device settings without heavy vendor suites. It is built around a clean plugin system where each device lives in its own self-contained `.kroma` package.

## Features

### Lighting & Effects
- **Unified controls** — brightness, speed, color mode (`Single` / `Colorful`), and effect selection in one streamlined inspector.
- **Color picker** — HSV sliders, clickable HEX input (typing and paste support), built-in swatches, and persistent custom color presets.
- **Per-key RGB editor** — paint individual keys directly on the live preview:
  - Hold **left-click** to paint with the active brush color.
  - Hold **right-click** to erase (turn LEDs off).
  - **Fill all**, **Clear**, and save/apply multiple **per-key presets**.
- **Smart effects panel** — collapses to the top 6 effects so speed controls stay visible, and automatically expands if the active effect is further down the list.
- **Live two-way sync** — changes made physically on the device are reflected back in the UI, and rapid updates are coalesced so there is no input lag or queue replay.

### Plugin System
- **Single-file installation** — click **+ Add device** to pick a `.kroma` (or `.zip`) package via the native file dialog; kroma copies, extracts, and loads it automatically.
- **Auto-reload** — dropping or updating a plugin in `plugins/` is detected automatically without restarting.
- **Easy removal** — open the `⋯` menu on any device card to remove its plugin.

### System Integration
- **Windows accent sync** — per-device toggle inside Device Settings to match your Windows accent color automatically (switches between `Single` and `Colorful` cleanly in both directions).
- **System tray** — closing the window minimizes kroma to the tray so background device syncing stays active. Right-click the tray icon to open or quit.
- **Launch at startup** — toggle autostart directly from Settings.
- **Localization** — English is the built-in original language; translations live in external `assets/locales/*.toml` files (Russian included), with automatic system language detection on first launch.

### Interface
- Minimal monochrome graphite theme with crisp `1px` hairlines and smooth ease-out animations.
- Native window control zones with custom glyphs and drag region.
- Responsive layout with a custom scrollbar aligned to the real viewport height.

## Build & Run

### Requirements
- **Rust** (stable, MSVC toolchain)
- **Windows SDK / Build Tools** (includes `rc.exe` for embedding the application icon)

### Commands
```powershell
git clone https://github.com/mun-chii/kroma.git
cd kroma

# Development build
cargo run

# Release build (recommended for daily use)
cargo run --release
```

## Project Structure

```text
kroma/
├── assets/
│   ├── icons/          # Monochrome SVG UI icons
│   ├── locales/        # Translation files (e.g. ru.toml)
│   ├── kroma.png       # Application logo
│   ├── kroma.ico       # Multi-size Windows icon (exe, taskbar, tray)
│   └── kroma.rc        # Windows resource script for icon embedding
├── src/
│   ├── drivers/        # Hardware protocol implementations
│   ├── views/          # GPUI views, theme, and glow rendering
│   ├── accent.rs       # Windows accent color reader
│   ├── autostart.rs    # Startup registration
│   ├── driver.rs       # Common device driver trait & state
│   ├── i18n.rs         # Locale loader & system language detection
│   ├── main.rs         # Entry point & asset source
│   ├── manager.rs      # Background HID worker with command coalescing
│   ├── plugin.rs       # Manifest parser & .kroma archive extractor
│   └── tray.rs         # System tray integration
├── build.rs            # Embeds kroma.ico into the Windows binary
└── Cargo.toml
```

## Plugins

Plugins are stored in the `plugins/` folder next to the executable (or in the project root during development). Each plugin is a self-contained directory or `.kroma` archive containing a `plugin.toml` manifest, optional `keymap.toml`, and preview image assets.

For the full plugin specification, packaging script, and a complete working example, see:
- **[kroma-aula-f75](https://github.com/mun-chii/kroma-aula-f75)**

## Configuration

All user preferences and saved presets are stored in a single TOML file:

```text
%APPDATA%\kroma\config.toml
```

Example:

```toml
lang = "en"
sync_accent = false
custom_presets = ["#00B8FF", "#9D4EDD"]

[last_colors]
my-device = "#00B8FF"

[per_key_colors.my-device]
0 = "#FF0055"
```

## Adding a Translation

English is used directly in the source code. To add another language:

1. Copy `assets/locales/ru.toml` to `assets/locales/<code>.toml`.
2. Translate the values (keep the English keys unchanged). Any missing key falls back to English automatically.

## Acknowledgements

Built with these awesome open-source projects:

- **[GPUI](https://www.gpui.rs/)** — GPU-accelerated UI framework by [Zed Industries](https://zed.dev/)
- **[hidapi](https://github.com/ruabmbua/hidapi-rs)** — cross-platform HID device access in Rust
- **[Lucide](https://lucide.dev/)** — clean monochrome SVG icons
- **[image](https://github.com/image-rs/image)** — image decoding and mask processing
- **[serde](https://serde.rs/)** & **[toml](https://github.com/toml-rs/toml)** — manifest and configuration serialization
- **[flate2](https://github.com/rust-lang/flate2-rs)** — ZIP/DEFLATE extraction for `.kroma` plugin packages
