use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    #[default]
    En,
    Ru,
}

/// Определяет язык системы (Windows: GetUserDefaultUILanguage, Linux/macOS: LC_ALL/LC_MESSAGES/LANG).
pub fn detect_system_lang() -> Lang {
    #[cfg(target_os = "windows")]
    {
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetUserDefaultUILanguage() -> u16;
        }
        let lang_id = unsafe { GetUserDefaultUILanguage() };
        // 0x19 = LANG_RUSSIAN
        if (lang_id & 0x3FF) == 0x19 {
            return Lang::Ru;
        }
        return Lang::En;
    }
    #[cfg(not(target_os = "windows"))]
    {
        for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(val) = std::env::var(var) {
                let lower = val.to_ascii_lowercase();
                if lower.starts_with("ru") {
                    return Lang::Ru;
                }
                if !lower.is_empty() && lower != "c" && lower != "posix" {
                    return Lang::En;
                }
            }
        }
        Lang::En
    }
}

fn load_ru_map() -> &'static HashMap<String, String> {
    static MAP: OnceLock<HashMap<String, String>> = OnceLock::new();
    MAP.get_or_init(|| {
        let disk = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(|p| p.join("assets/locales/ru.toml")))
            .filter(|p| p.is_file())
            .or_else(|| {
                let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("assets/locales/ru.toml");
                p.is_file().then_some(p)
            });

        let raw = disk
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_else(|| include_str!("../assets/locales/ru.toml").to_string());

        toml::from_str::<HashMap<String, String>>(&raw).unwrap_or_default()
    })
}

impl Lang {
    /// Переводит английский ключ по словарю локали.
    /// Для английского возвращает сам ключ без поиска.
    pub fn t<'a>(self, en_key: &'a str) -> &'a str {
        match self {
            Lang::En => en_key,
            Lang::Ru => load_ru_map()
                .get(en_key)
                .map(|s| s.as_str())
                .unwrap_or(en_key),
        }
    }

    pub fn devices(self) -> &'static str {
        self.t("Devices")
    }
    pub fn add_device(self) -> &'static str {
        self.t("Add device")
    }
    pub fn offline(self) -> &'static str {
        self.t("Offline")
    }
    pub fn plugin_not_found(self) -> &'static str {
        self.t("Plugin not found")
    }
    pub fn tab_lighting(self) -> &'static str {
        self.t("Lighting")
    }
    pub fn tab_sensor(self) -> &'static str {
        self.t("Sensor")
    }
    pub fn tab_guide(self) -> &'static str {
        self.t("Guide")
    }
    pub fn tab_info(self) -> &'static str {
        self.t("Info")
    }
    pub fn brightness(self) -> &'static str {
        self.t("Brightness")
    }
    pub fn speed(self) -> &'static str {
        self.t("Speed")
    }
    pub fn color(self) -> &'static str {
        self.t("Color")
    }
    pub fn single(self) -> &'static str {
        self.t("Single")
    }
    pub fn auto_color_cycle(self) -> &'static str {
        self.t("Automatic color cycling")
    }
    pub fn hue(self) -> &'static str {
        self.t("Hue")
    }
    pub fn saturation(self) -> &'static str {
        self.t("Saturation")
    }
    pub fn value(self) -> &'static str {
        self.t("Value")
    }
    pub fn presets_hint(self) -> &'static str {
        self.t("Presets (right-click to remove)")
    }
    pub fn effect(self) -> &'static str {
        self.t("Effect")
    }
    pub fn polling_rate(self) -> &'static str {
        self.t("Polling rate")
    }
    pub fn shortcuts(self) -> &'static str {
        self.t("Shortcuts")
    }
    pub fn connection(self) -> &'static str {
        self.t("Connection")
    }
    pub fn kind(self) -> &'static str {
        self.t("Type")
    }
}
