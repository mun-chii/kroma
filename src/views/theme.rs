use gpui::{Rgba, rgb, rgba};

// Нейтральный графитовый студийный интерфейс — без «кислотного» неона и карточного шума.
// Единственный яркий акцент в окне — реальный цвет подсветки твоего устройства.
pub const BG_APP: u32 = 0x0A0A0C;
pub const BG_CHROME: u32 = 0x0E0E11;
pub const BG_INSPECTOR: u32 = 0x111114;
pub const BG_ELEVATED: u32 = 0x18181C;
pub const BG_ELEVATED_HOVER: u32 = 0x202026;
pub const BG_TRACK: u32 = 0x26262C;

pub const HAIRLINE: u32 = 0x1F1F25;
pub const HAIRLINE_STRONG: u32 = 0x303039;

pub const TEXT_PRIMARY: u32 = 0xF2F2F5;
pub const TEXT_SECONDARY: u32 = 0x9B9BA6;
pub const TEXT_MUTED: u32 = 0x5E5E6A;

pub const STATUS_ONLINE: u32 = 0x34D399;
pub const STATUS_OFFLINE: u32 = 0x52525E;
pub const STATUS_ERROR: u32 = 0xF87171;

pub fn c(hex: u32) -> Rgba {
    rgb(hex)
}

pub fn ca(hex_rgb: u32, alpha: u8) -> Rgba {
    rgba((hex_rgb << 8) | (alpha as u32))
}
