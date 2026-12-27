<p align="center">
  <img src="assets/kroma.png" width="96" alt="kroma logo" />
</p>

<h1 align="center">kroma</h1>

<p align="center">
  A fast, minimal peripheral lighting and control app built with <b>Rust</b> and <b>GPUI</b>.
</p>

---

## Overview

**kroma v2** decouples hardware support completely from the core application. **kroma** itself contains zero built-in device drivers, device strings, or default colors — every device ships as a self-contained **`.kroma` Device Pack** powered by a sandboxed **Rhai** driver script (`driver.rhai`).

## Features

### Lighting & Effects
- **Unified device deck** — brightness, color mode (`Single` / `Colorful`), always-visible 4×4 effect grid, speed slider, and per-key editor in one no-scroll layout.
- **Color picker** — smooth HSV sliders, clickable HEX input, built-in swatches, **Windows accent swatch** right at the front of Presets, and persistent custom color presets.
- **Per-key RGB editor** — paint individual keys directly on the live preview (left-click to paint, right-click to erase), **Fill all**, **Clear**, and save/apply multiple presets.
- **Live Audio Sync (Music Sync)** — real-time system audio capture via **Windows WASAPI Loopback** (`cpal`) with two modes (**Equalizer** and **Beat**), running in a dedicated background thread with a zero-allocation fast path (`music_spec()`) so it stays smooth even when minimized to the tray.
- **Synchronous cached preview** — base device images are decoded once into `Arc<RenderImage>` so the keyboard and backlight always appear together with zero flicker across tabs.

### Modular Device Packs (`.kroma`)
- **Zero built-in drivers** — each `.kroma` pack bundles its own `plugin.toml`, `driver.rhai` (Rhai driver script), `keymap.toml`, images, `default_color`, and `locales/*.toml` translations.
- **Single-file installation** — click **+ Add device** to pick a `.kroma` archive; kroma extracts and loads it automatically.
- **Hotplug & auto-recovery** — detects connect/disconnect every 2 seconds independently of command traffic and automatically reconnects after USB hiccups.
- **Pack reload** — reload installed packs directly from Settings.

### Profiles, Themes & System Integration
- **Global profiles** — create, switch, inline-rename (pencil icon), and delete profiles. Edits auto-save into the active profile before switching or closing; deleting an active profile cleanly restores `Default`.
- **Dark & Light themes** — dark by default, switchable anytime in Settings (and on the first-run welcome screen).
- **First-run welcome screen** — smooth animated onboarding for choosing language and theme when `config.toml` does not exist yet.
- **Close dialog & System tray** — ask, minimize to tray, or quit (with "Remember my choice"). Release builds have no console window (`windows_subsystem = "windows"`).
- **Launch at startup** — toggle autostart directly from Settings.
- **Localization** — English built-in + `assets/locales/ru.toml` for app UI; device-specific guide/shortcut translations live inside each pack's `locales/*.toml`.

## Build & Run

### Requirements
- **Rust** (stable, MSVC toolchain)
- **Windows SDK / Build Tools** (for `rc.exe` icon embedding and `makeappx.exe` MSIX packaging)

### Commands
```powershell
git clone https://github.com/mun-chii/kroma.git
cd kroma

# Development build (with debug logs)
cargo run

# Release build (no console window)
cargo build --release

# Build signed MSIX installer
powershell -ExecutionPolicy Bypass -File packaging\msix\build_msix.ps1 -Sign
```

## Project Structure

```text
kroma/
├── assets/
│   ├── icons/          # Monochrome SVG UI icons (Lucide)
│   ├── locales/        # App UI translations (e.g. ru.toml)
│   ├── kroma.png       # Application logo
│   ├── kroma.ico       # Multi-size Windows icon
│   └── kroma.rc        # Windows resource script
├── packaging/
│   └── msix/           # AppxManifest.xml & build_msix.ps1
├── src/
│   ├── views/          # GPUI views (app.rs, ui.rs, theme.rs, glow.rs)
│   ├── accent.rs       # Windows accent color reader
│   ├── audio.rs        # WASAPI Loopback audio analyzer (cpal)
│   ├── autostart.rs    # Startup registration
│   ├── driver.rs       # Common DeviceDriver trait & DeviceCommand
│   ├── i18n.rs         # Locale loader & system language detection
│   ├── main.rs         # Entry point & asset source
│   ├── manager.rs      # Background HID worker with coalescing & hotplug
│   ├── plugin.rs       # Manifest, pack locales & .kroma extractor
│   ├── registry.rs     # Optional pack registry support
│   ├── script_driver.rs # Rhai sandboxed HID bridge & fast music_spec() path
│   ├── tray.rs         # Windows system tray integration
│   └── window_controls.rs # Native window button layout
├── build.rs
└── Cargo.toml
```

## Device Packs

Packs are stored in `%APPDATA%\kroma\plugins\`. Each `.kroma` archive is a ZIP containing `plugin.toml`, `driver.rhai`, optional `keymap.toml`, preview assets, and optional `locales/*.toml`.

Complete working Device Pack example:
- **[kroma-aula-f75](https://github.com/mun-chii/kroma-aula-f75)** — wired USB + `2.4 GHz` wireless, per-key RGB, sleep timer, Music Sync, and localized guide.

## Configuration

All user preferences, profiles, and presets are stored in:

```text
%APPDATA%\kroma\config.toml
```

## Acknowledgements

- **[GPUI](https://www.gpui.rs/)** — GPU-accelerated UI framework by [Zed Industries](https://zed.dev/)
- **[Rhai](https://rhai.rs/)** — embedded scripting engine powering `.kroma` Device Packs
- **[hidapi](https://github.com/ruabmbua/hidapi-rs)** — HID device access in Rust
- **[cpal](https://github.com/RustAudio/cpal)** — cross-platform audio loopback capture
- **[Lucide](https://lucide.dev/)** — monochrome SVG icons
- **[image](https://github.com/image-rs/image)** — image decoding and mask processing
- **[serde](https://serde.rs/)** & **[toml](https://github.com/toml-rs/toml)** — manifest and config serialization
- **[flate2](https://github.com/rust-lang/flate2-rs)** — ZIP/DEFLATE extraction
