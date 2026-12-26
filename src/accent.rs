use crate::driver::Rgb;

/// Возвращает текущий цвет акцента системы.
/// На Windows читает `HKCU\Software\Microsoft\Windows\DWM\AccentColor` (формат ABGR),
/// при отсутствии — `ColorizationColor` (ARGB).
pub fn system_accent() -> Option<Rgb> {
    #[cfg(target_os = "windows")]
    {
        if let Some(rgb) = read_dwm_dword("AccentColor", true) {
            return Some(rgb);
        }
        return read_dwm_dword("ColorizationColor", false);
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

#[cfg(target_os = "windows")]
fn read_dwm_dword(value_name: &str, is_abgr: bool) -> Option<Rgb> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\DWM",
            "/v",
            value_name,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let hex_token = text
        .split_whitespace()
        .find(|tok| tok.starts_with("0x") || tok.starts_with("0X"))?;
    let val = u32::from_str_radix(&hex_token[2..], 16).ok()?;
    let rgb = if is_abgr {
        // AccentColor = 0xAABBGGRR
        Rgb::new(
            (val & 0xFF) as u8,
            ((val >> 8) & 0xFF) as u8,
            ((val >> 16) & 0xFF) as u8,
        )
    } else {
        // ColorizationColor = 0xAARRGGBB
        Rgb::new(
            ((val >> 16) & 0xFF) as u8,
            ((val >> 8) & 0xFF) as u8,
            (val & 0xFF) as u8,
        )
    };
    Some(rgb)
}
