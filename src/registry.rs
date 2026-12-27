use crate::plugin::DeviceKind;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Временный флаг отключения каталога плагинов (пока репозиторий реестра не готов).
pub const REGISTRY_ENABLED: bool = false;

/// Базовый URL реестра плагинов на GitHub.
/// Можно переопределить полем `registry_url` в `config.toml`.
pub const DEFAULT_REGISTRY_URL: &str =
    "https://raw.githubusercontent.com/mun-chii/kroma-plugins/main/registry.toml";

#[derive(Debug, Clone, Deserialize)]
pub struct RegistryEntry {
    pub id: String,
    pub name: String,
    #[allow(dead_code)]
    #[serde(default)]
    pub vendor: String,
    #[allow(dead_code)]
    #[serde(default)]
    pub kind: DeviceKind,
    pub vendor_id: u16,
    #[serde(default)]
    pub product_ids: Vec<u16>,
    pub download_url: String,
    #[allow(dead_code)]
    #[serde(default)]
    pub repo: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct RegistryFile {
    #[serde(default)]
    plugins: Vec<RegistryEntry>,
}

fn cache_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("kroma"));
    #[cfg(not(target_os = "windows"))]
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(|p| PathBuf::from(p).join("kroma"))
        .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config/kroma")));
    base.map(|d| d.join("registry.toml"))
}

fn builtin_seed() -> Vec<RegistryEntry> {
    vec![RegistryEntry {
        id: "aula-f75".into(),
        name: "AULA F75".into(),
        vendor: "AULA".into(),
        kind: DeviceKind::Keyboard,
        vendor_id: 0x258A,
        product_ids: vec![0x010C],
        download_url:
            "https://github.com/mun-chii/kroma-aula-f75/releases/latest/download/aula-f75.kroma"
                .into(),
        repo: Some("https://github.com/mun-chii/kroma-aula-f75".into()),
    }]
}

fn http_get_text(url: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let cmd = format!(
            "[Console]::OutputEncoding=[System.Text.Encoding]::UTF8; (Invoke-WebRequest -UseBasicParsing -TimeoutSec 8 -Uri '{}').Content",
            url.replace('\'', "''")
        );
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        (!s.trim().is_empty()).then_some(s)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let out = std::process::Command::new("curl")
            .args(["-fsSL", "--max-time", "8", url])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        (!s.trim().is_empty()).then_some(s)
    }
}

/// Загружает базу плагинов (сеть → локальный кэш → встроенный список).
pub fn fetch_registry(custom_url: Option<&str>) -> Vec<RegistryEntry> {
    let url = custom_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(DEFAULT_REGISTRY_URL);

    if let Some(raw) = http_get_text(url) {
        if let Ok(parsed) = toml::from_str::<RegistryFile>(&raw) {
            if !parsed.plugins.is_empty() {
                if let Some(path) = cache_path() {
                    if let Some(parent) = path.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(path, &raw);
                }
                return parsed.plugins;
            }
        }
    }

    if let Some(path) = cache_path() {
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(parsed) = toml::from_str::<RegistryFile>(&raw) {
                if !parsed.plugins.is_empty() {
                    return parsed.plugins;
                }
            }
        }
    }

    builtin_seed()
}

/// Возвращает плагины из базы, чьи устройства сейчас подключены, но ещё не установлены.
pub fn scan_available(entries: &[RegistryEntry], installed_ids: &[String]) -> Vec<RegistryEntry> {
    let Ok(api) = hidapi::HidApi::new() else {
        return Vec::new();
    };
    let connected: Vec<(u16, u16)> = api
        .device_list()
        .map(|d| (d.vendor_id(), d.product_id()))
        .collect();

    entries
        .iter()
        .filter(|entry| !installed_ids.iter().any(|id| id == &entry.id))
        .filter(|entry| {
            connected
                .iter()
                .any(|&(vid, pid)| vid == entry.vendor_id && entry.product_ids.contains(&pid))
        })
        .cloned()
        .collect()
}

/// Скачивает `.kroma`-пакет во временный файл и атомарно перемещает в `plugins/`.
pub fn download_plugin(entry: &RegistryEntry, plugins_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(plugins_dir)
        .map_err(|e| format!("Failed to create plugins dir: {e}"))?;
    let final_path = plugins_dir.join(format!("{}.kroma", entry.id));
    let tmp_path = plugins_dir.join(format!("{}.kroma.tmp", entry.id));
    let _ = std::fs::remove_file(&tmp_path);

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let cmd = format!(
            "Invoke-WebRequest -UseBasicParsing -TimeoutSec 30 -Uri '{}' -OutFile '{}'",
            entry.download_url.replace('\'', "''"),
            tmp_path.to_string_lossy().replace('\'', "''")
        );
        let status = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Download failed: {e}"))?;
        if !status.success() || !tmp_path.is_file() {
            let _ = std::fs::remove_file(&tmp_path);
            return Err("Failed to download plugin package".into());
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let status = std::process::Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "30",
                "-o",
                tmp_path.to_str().ok_or("Invalid tmp path")?,
                &entry.download_url,
            ])
            .status()
            .map_err(|e| format!("Download failed: {e}"))?;
        if !status.success() || !tmp_path.is_file() {
            let _ = std::fs::remove_file(&tmp_path);
            return Err("Failed to download plugin package".into());
        }
    }

    let _ = std::fs::remove_file(&final_path);
    std::fs::rename(&tmp_path, &final_path)
        .map_err(|e| format!("Failed to finalize plugin file: {e}"))?;
    Ok(final_path)
}
