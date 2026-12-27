use flate2::read::DeflateDecoder;
use serde::Deserialize;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum DeviceKind {
    #[default]
    Keyboard,
    Mouse,
    Headset,
    Other,
}

impl DeviceKind {
    pub fn label_for(self, lang: crate::i18n::Lang) -> &'static str {
        match self {
            DeviceKind::Keyboard => lang.t("Keyboard"),
            DeviceKind::Mouse => lang.t("Mouse"),
            DeviceKind::Headset => lang.t("Headset"),
            DeviceKind::Other => lang.t("Device"),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct EffectSpec {
    pub id: u8,
    pub name: String,
    #[serde(default)]
    pub preview: Option<String>,
    #[serde(default)]
    pub speed: bool,
    #[serde(default)]
    pub colorful: bool,
    #[serde(default)]
    pub color: bool,
}

impl EffectSpec {
    pub fn display_name(&self, lang: crate::i18n::Lang) -> String {
        lang.t(&self.name).to_string()
    }

    /// Возвращает канонический ID превью-анимации из поля `preview` в `plugin.toml`.
    /// Если поле не задано, используется сам `id` эффекта (для обратной совместимости).
    pub fn preview_id(&self) -> u8 {
        match self.preview.as_deref() {
            Some("off") => 0,
            Some("static") => 1,
            Some("breathing") => 2,
            Some("rainbow") | Some("color_cycle") => 3,
            Some("row_wave") => 4,
            Some("raindrops") => 5,
            Some("wheel") => 6,
            Some("ripples") => 7,
            Some("stars") => 8,
            Some("snake") => 10,
            Some("stream") => 11,
            Some("reaction") => 12,
            Some("pulse") => 13,
            Some("waterfall") => 16,
            Some("blossoming") => 17,
            Some("custom") => 21,
            _ => self.id,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ShortcutSpec {
    pub keys: String,
    pub action: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct GuideSection {
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    #[allow(dead_code)]
    #[serde(default)]
    pub vendor: String,
    #[serde(default)]
    pub kind: DeviceKind,
    pub vendor_id: u16,
    #[serde(default)]
    pub product_ids: Vec<u16>,
    #[allow(dead_code)]
    #[serde(default)]
    pub wireless_vendor_id: Option<u16>,
    #[allow(dead_code)]
    #[serde(default)]
    pub wireless_product_ids: Vec<u16>,
    /// Цвет подсветки по умолчанию при первой загрузке пака (например `"#FFFFFF"`).
    #[serde(default)]
    pub default_color: Option<String>,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub effects: Vec<EffectSpec>,
    #[serde(default)]
    pub shortcuts: Vec<ShortcutSpec>,
    #[serde(default)]
    pub guide: Vec<GuideSection>,
    pub render: RenderConfig,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct Capabilities {
    #[serde(default)]
    pub brightness_min: Option<u8>,
    #[serde(default)]
    pub brightness_max: Option<u8>,
    #[serde(default)]
    pub static_color: bool,
    #[serde(default)]
    pub speed_max: Option<u8>,
    #[serde(default)]
    pub dpi_min: Option<u16>,
    #[serde(default)]
    pub dpi_max: Option<u16>,
    #[allow(dead_code)]
    #[serde(default)]
    pub dpi_step: Option<u16>,
    #[serde(default)]
    pub polling_rates: Vec<u16>,
    #[serde(default)]
    pub sleep_options: Vec<u16>,
    #[serde(default)]
    pub reset_device: bool,
}

impl Capabilities {
    pub fn brightness_range(&self) -> Option<(u8, u8)> {
        match (self.brightness_min, self.brightness_max) {
            (Some(min), Some(max)) => Some((min, max)),
            _ => None,
        }
    }

    pub fn has_lighting(&self) -> bool {
        self.static_color || self.brightness_range().is_some()
    }

    pub fn has_dpi(&self) -> bool {
        self.dpi_min.is_some() && self.dpi_max.is_some()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RenderConfig {
    pub base_image: String,
    #[serde(default)]
    pub glow_map: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    pub keycaps_mask: Option<String>,
    #[allow(dead_code)]
    #[serde(default)]
    pub keyglow_mask: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct KeyRect {
    pub id: u16,
    #[allow(dead_code)]
    pub label: String,
    pub row: u8,
    #[allow(dead_code)]
    pub led: u8,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Keymap {
    pub ref_width: f32,
    pub ref_height: f32,
    pub keys: Vec<KeyRect>,
}

#[derive(Debug, Clone)]
pub struct LoadedPlugin {
    pub manifest: PluginManifest,
    pub dir: PathBuf,
    pub keymap: Option<Keymap>,
    /// Переводы, поставляемые самим паком (`locales/ru.toml` и др.).
    pub locales: std::collections::HashMap<String, std::collections::HashMap<String, String>>,
}

impl LoadedPlugin {
    pub fn tr<'a>(&'a self, lang_code: &str, key: &'a str) -> &'a str {
        self.locales
            .get(lang_code)
            .and_then(|m| m.get(key))
            .map(|s| s.as_str())
            .unwrap_or(key)
    }
    pub fn base_image_path(&self) -> PathBuf {
        self.dir.join(&self.manifest.render.base_image)
    }

    pub fn glow_map_path(&self) -> Option<PathBuf> {
        self.manifest
            .render
            .glow_map
            .as_ref()
            .map(|name| self.dir.join(name))
    }

    #[allow(dead_code)]
    pub fn matches_vid_pid(&self, vid: u16, pid: u16) -> bool {
        (self.manifest.vendor_id == vid && self.manifest.product_ids.contains(&pid))
            || (self.manifest.wireless_vendor_id == Some(vid)
                && self.manifest.wireless_product_ids.contains(&pid))
    }
}

fn load_pack_locales(
    dir: &Path,
) -> std::collections::HashMap<String, std::collections::HashMap<String, String>> {
    let mut out = std::collections::HashMap::new();
    let locales_dir = dir.join("locales");
    let Ok(entries) = std::fs::read_dir(&locales_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("toml") {
            continue;
        }
        let Some(code) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Ok(raw) = std::fs::read_to_string(&path) {
            if let Ok(map) = toml::from_str::<std::collections::HashMap<String, String>>(&raw) {
                out.insert(code.to_ascii_lowercase(), map);
            }
        }
    }
    out
}

pub fn load_plugins(plugins_dir: &Path) -> Vec<LoadedPlugin> {
    let mut result = Vec::new();
    let _ = fs::create_dir_all(plugins_dir);

    // Автоматически распаковываем единые пакеты плагинов (*.kroma / *.zip)
    extract_kroma_packages(plugins_dir);

    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return result;
    };

    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let manifest_path = dir.join("plugin.toml");
        if let Ok(content) = fs::read_to_string(&manifest_path) {
            match toml::from_str::<PluginManifest>(&content) {
                Ok(manifest) => {
                    let keymap = fs::read_to_string(dir.join("keymap.toml"))
                        .ok()
                        .and_then(|km| toml::from_str::<Keymap>(&km).ok());
                    let locales = load_pack_locales(&dir);
                    result.push(LoadedPlugin {
                        manifest,
                        dir,
                        keymap,
                        locales,
                    });
                }
                Err(err) => crate::dlog!("Ошибка парсинга {:?}: {err}", manifest_path),
            }
        }
    }

    result.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    result
}

/// Распаковывает любые `*.kroma` (или `*.zip`) архивы в `plugins/<имя_архива>/`.
/// Чистый Rust поверх `flate2` — работает одинаково на Windows, Linux и macOS.
fn extract_kroma_packages(plugins_dir: &Path) {
    let Ok(entries) = fs::read_dir(plugins_dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        if !matches!(ext.as_deref(), Some("kroma" | "zip")) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let target_dir = plugins_dir.join(stem);
        match unzip_file(&path, &target_dir) {
            Ok(count) => {
                crate::dlog!("[plugin] распакован {:?} ({count} файлов)", path.file_name().unwrap_or_default());
            }
            Err(err) => {
                crate::dlog!("[plugin] ошибка распаковки {:?}: {err}", path);
            }
        }
    }
}

fn read_u16_le(data: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(off..off + 2)?.try_into().ok()?))
}

fn read_u32_le(data: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(off..off + 4)?.try_into().ok()?))
}

fn is_safe_rel_path(rel: &Path) -> bool {
    rel.components().all(|c| matches!(c, Component::Normal(_)))
}

fn unzip_file(zip_path: &Path, dest_dir: &Path) -> Result<usize, String> {
    let data = fs::read(zip_path).map_err(|e| format!("read error: {e}"))?;
    fs::create_dir_all(dest_dir).map_err(|e| format!("mkdir error: {e}"))?;

    let mut pos = 0usize;
    let mut extracted = 0usize;

    // Проходим по Local File Headers (сигнатура PK\x03\x04)
    while pos + 30 <= data.len() {
        let sig = read_u32_le(&data, pos).unwrap_or(0);
        if sig != 0x0403_4B50 {
            break;
        }
        let method = read_u16_le(&data, pos + 8).ok_or("bad zip method")?;
        let comp_size = read_u32_le(&data, pos + 18).ok_or("bad zip size")? as usize;
        let name_len = read_u16_le(&data, pos + 26).ok_or("bad zip name len")? as usize;
        let extra_len = read_u16_le(&data, pos + 28).ok_or("bad zip extra len")? as usize;

        let name_start = pos + 30;
        let name_end = name_start + name_len;
        let data_start = name_end + extra_len;
        let data_end = data_start + comp_size;
        if data_end > data.len() {
            return Err("truncated zip entry".into());
        }

        let name = std::str::from_utf8(&data[name_start..name_end])
            .map_err(|_| "invalid utf-8 in zip entry name")?;
        pos = data_end;

        if name.ends_with('/') {
            continue;
        }
        let rel = Path::new(name);
        if !is_safe_rel_path(rel) {
            return Err(format!("unsafe path in archive: {name}"));
        }

        let out_path = dest_dir.join(rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("mkdir error: {e}"))?;
        }

        let payload = &data[data_start..data_end];
        let bytes = match method {
            0 => payload.to_vec(),
            8 => {
                let mut decoder = DeflateDecoder::new(payload);
                let mut out = Vec::new();
                decoder
                    .read_to_end(&mut out)
                    .map_err(|e| format!("deflate error: {e}"))?;
                out
            }
            other => return Err(format!("unsupported zip compression method: {other}")),
        };

        fs::write(&out_path, bytes).map_err(|e| format!("write error: {e}"))?;
        extracted += 1;
    }

    Ok(extracted)
}
