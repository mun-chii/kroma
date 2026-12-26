<p align="center">
  <img src="assets/kroma.png" width="96" alt="kroma logo" />
</p>

<h1 align="center">kroma</h1>

<p align="center">
  A fast, minimal peripheral lighting and control app built with <b>Rust</b> and <b>GPUI</b>.
</p>

---

## Features

- **Minimal monochrome UI** — clean graphite interface with smooth animations, native window controls, and live previews.
- **Modular plugin system** — add devices by importing a single `.kroma` (or `.zip`) package via **+ Add device**, or drop it into `plugins/` for automatic detection.
- **Per-key RGB editor** — paint individual keys directly on the preview (hold left-click to paint, right-click to erase), fill/clear all, and save multiple lighting presets.
- **Windows integration**
  - Optional sync with your Windows accent color (automatically switches between single-color and colorful modes)
  - System tray support (closing the window keeps kroma running in the background)
  - Launch at startup toggle in Settings
- **Localization** — English is the built-in original language; additional languages live in `assets/locales/*.toml` (includes Russian), with automatic system language detection.
- **Single config file** — preferences, color presets, last colors, and per-key layouts are stored in `%APPDATA%\kroma\config.toml`.

## Build & Run

Requirements:
- Rust (stable, MSVC toolchain)
- Windows SDK / Build Tools

```powershell
git clone https://github.com/mun-chii/kroma.git
cd kroma
cargo run --release
```

## Plugins

Plugins are self-contained packages containing a `plugin.toml` manifest, optional `keymap.toml`, and visual assets.

- Example plugin & authoring guide: [kroma-aula-f75](https://github.com/mun-chii/kroma-aula-f75)

## Configuration

Settings are saved automatically to:

```text
%APPDATA%\kroma\config.toml
```
