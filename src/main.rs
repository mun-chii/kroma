#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Логирование только в debug-сборках; в release полностью вырезается.
#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {{
        #[cfg(debug_assertions)]
        {
            eprintln!($($arg)*);
        }
        #[cfg(not(debug_assertions))]
        {
            if false {
                let _ = format_args!($($arg)*);
            }
        }
    }};
}

mod accent;
mod audio;
mod autostart;
mod driver;
mod i18n;
mod manager;
mod plugin;
mod registry;
mod script_driver;
mod tray;
mod views;
mod window_controls;

use crate::manager::DeviceManager;
use crate::plugin::load_plugins;
use crate::views::KromaApp;
use gpui::{
    App, AssetSource, Bounds, Result, SharedString, TitlebarOptions, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;
use std::borrow::Cow;
use std::fs;
use std::path::{Path, PathBuf};

struct LocalAssets {
    root: PathBuf,
}

impl AssetSource for LocalAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let full = self.root.join(path);
        if !full.exists() {
            return Ok(None);
        }
        Ok(Some(Cow::Owned(fs::read(full)?)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let full = self.root.join(path);
        let Ok(entries) = fs::read_dir(full) else {
            return Ok(Vec::new());
        };
        Ok(entries
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(|s| SharedString::from(s.to_string())))
            .collect())
    }
}

/// Ищем папку рядом с исполняемым файлом (удобно для релизных сборок на Windows/Linux),
/// а при разработке (`cargo run`) берём из `CARGO_MANIFEST_DIR`.
fn resolve_dir(name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join(name);
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join(name)
}

/// Общая папка данных kroma (`%APPDATA%\kroma` на Windows, `~/.config/kroma` на Linux).
pub fn data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        return std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("kroma"));
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return Some(PathBuf::from(xdg).join("kroma"));
        }
        std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config").join("kroma"))
    }
}

/// Папка установленных плагинов (`%APPDATA%\kroma\plugins` / `~/.config/kroma/plugins`).
pub fn resolve_plugins_dir() -> PathBuf {
    let dir = data_dir()
        .map(|d| d.join("plugins"))
        .unwrap_or_else(|| resolve_dir("plugins"));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn main() {
    let plugins_dir = resolve_plugins_dir();
    let assets_dir = resolve_dir("assets");

    let plugins = load_plugins(&plugins_dir);
    let manager = DeviceManager::start(&plugins);

    application()
        .with_assets(LocalAssets { root: assets_dir })
        .run(move |cx: &mut App| {
            tray::spawn();
            let bounds = Bounds::centered(None, size(px(1160.), px(720.)), cx);
            let plugins_clone = plugins.clone();
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("kroma".into()),
                        appears_transparent: true,
                        traffic_light_position: None,
                    }),
                    ..Default::default()
                },
                move |_, cx| cx.new(|cx| KromaApp::new(plugins_clone, manager, cx)),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
