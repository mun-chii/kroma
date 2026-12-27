#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinButton {
    Min,
    Max,
    Close,
}

#[derive(Debug, Clone)]
pub struct WindowButtonLayout {
    pub left: Vec<WinButton>,
    pub right: Vec<WinButton>,
}

impl Default for WindowButtonLayout {
    fn default() -> Self {
        Self {
            left: Vec::new(),
            right: vec![WinButton::Min, WinButton::Max, WinButton::Close],
        }
    }
}

/// Определяет расположение кнопок управления окном (слева/справа и их порядок).
/// - Windows: стандартно справа `[Min, Max, Close]`.
/// - Linux (Wayland/X11): читает `gsettings org.gnome.desktop.wm.preferences button-layout`
///   или `gtk-decoration-layout` из `~/.config/gtk-4.0/settings.ini` / `gtk-3.0/settings.ini`.
pub fn detect() -> WindowButtonLayout {
    #[cfg(target_os = "linux")]
    {
        if let Some(raw) = read_gsettings_layout().or_else(read_gtk_ini_layout) {
            let parsed = parse_gtk_layout(&raw);
            if !parsed.left.is_empty() || !parsed.right.is_empty() {
                return parsed;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        return WindowButtonLayout {
            left: vec![WinButton::Close, WinButton::Min, WinButton::Max],
            right: Vec::new(),
        };
    }
    WindowButtonLayout::default()
}

#[cfg(target_os = "linux")]
fn read_gsettings_layout() -> Option<String> {
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.wm.preferences", "button-layout"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout)
        .trim()
        .trim_matches('\'')
        .trim_matches('"')
        .to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(target_os = "linux")]
fn read_gtk_ini_layout() -> Option<String> {
    let home = std::env::var_os("HOME")?;
    let base = std::path::PathBuf::from(home).join(".config");
    for rel in ["gtk-4.0/settings.ini", "gtk-3.0/settings.ini"] {
        let Ok(content) = std::fs::read_to_string(base.join(rel)) else {
            continue;
        };
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(val) = trimmed.strip_prefix("gtk-decoration-layout") {
                if let Some(rhs) = val.trim_start().strip_prefix('=') {
                    let s = rhs.trim().trim_matches('"').to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
        }
    }
    None
}

#[cfg(any(target_os = "linux", test))]
fn parse_gtk_layout(spec: &str) -> WindowButtonLayout {
    let parse_side = |part: &str| -> Vec<WinButton> {
        part.split(',')
            .filter_map(|tok| match tok.trim() {
                "minimize" => Some(WinButton::Min),
                "maximize" => Some(WinButton::Max),
                "close" => Some(WinButton::Close),
                _ => None,
            })
            .collect()
    };

    if let Some((l, r)) = spec.split_once(':') {
        WindowButtonLayout {
            left: parse_side(l),
            right: parse_side(r),
        }
    } else {
        WindowButtonLayout {
            left: Vec::new(),
            right: parse_side(spec),
        }
    }
}
