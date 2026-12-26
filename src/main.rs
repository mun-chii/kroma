mod accent;
mod autostart;
mod driver;
mod drivers;
mod i18n;
mod manager;
mod plugin;
mod tray;
mod views;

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

fn main() {
    let plugins_dir = resolve_dir("plugins");
    let assets_dir = resolve_dir("assets");

    let plugins = load_plugins(&plugins_dir);
    let plugin_ids = plugins.iter().map(|p| p.manifest.id.clone()).collect();
    let manager = DeviceManager::start(plugin_ids);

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
