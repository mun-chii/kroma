use gpui::{Rgba, rgb, rgba};

// Единый переключатель нового «тактильного» дизайна всего приложения (false = плоский fallback).
pub const RICH_UI: bool = true;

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

pub const TEXT_PRIMARY: u32 = 0xF5F5F7;
pub const TEXT_SECONDARY: u32 = 0xB4B4C0;
pub const TEXT_MUTED: u32 = 0x8E8E9E;

pub const STATUS_ONLINE: u32 = 0x34D399;
pub const STATUS_OFFLINE: u32 = 0x52525E;
pub const STATUS_ERROR: u32 = 0xF87171;

// Единая шкала скруглений для всего интерфейса
pub const RADIUS_CARD: f32 = 8.0;    // карточки, модалки, выпадающие меню, секции настроек
pub const RADIUS_CONTROL: f32 = 6.0; // кнопки, переключатели, поля ввода, сетка эффектов
#[allow(dead_code)]
pub const RADIUS_INNER: f32 = 5.0;   // внутренние сегменты внутри 1px рамки RADIUS_CONTROL
pub const RADIUS_SM: f32 = 4.0;      // мелкие элементы: чекбоксы, бейджи, пункты меню, свотчи

// Единые размеры контролов и отступы страниц
pub const CONTROL_H: f32 = 28.0;     // все кнопки, dropdown-триггеры, поля ввода
#[allow(dead_code)]
pub const SEGMENT_H: f32 = 26.0;     // все сегментные переключатели
pub const PAGE_PAD_TOP: f32 = 32.0;  // верхний отступ страниц Home / Settings

/// Набор цветов активной темы (используется для переключателя светлой/тёмной темы в V2).
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_light: bool,
    pub bg_app: u32,
    pub bg_chrome: u32,
    pub bg_inspector: u32,
    pub bg_elevated: u32,
    pub bg_elevated_hover: u32,
    pub bg_track: u32,
    pub hairline: u32,
    pub hairline_strong: u32,
    pub text_primary: u32,
    pub text_secondary: u32,
    pub text_muted: u32,
    pub segment_active_bg: u32,
    pub segment_active_fg: u32,
    pub segment_inactive_bg: u32,
    pub highlight_alpha: u8,
    pub shadow_alpha: u8,
    pub backdrop_alpha: u8,
}

impl Palette {
    pub const fn dark() -> Self {
        Self {
            is_light: false,
            bg_app: BG_APP,
            bg_chrome: BG_CHROME,
            bg_inspector: BG_INSPECTOR,
            bg_elevated: BG_ELEVATED,
            bg_elevated_hover: BG_ELEVATED_HOVER,
            bg_track: BG_TRACK,
            hairline: HAIRLINE,
            hairline_strong: HAIRLINE_STRONG,
            text_primary: TEXT_PRIMARY,
            text_secondary: TEXT_SECONDARY,
            text_muted: TEXT_MUTED,
            segment_active_bg: TEXT_PRIMARY,
            segment_active_fg: BG_APP,
            segment_inactive_bg: BG_ELEVATED,
            highlight_alpha: 16,
            shadow_alpha: 100,
            backdrop_alpha: 185,
        }
    }

    pub const fn light() -> Self {
        Self {
            is_light: true,
            bg_app: 0xF7F7F9,
            bg_chrome: 0xFFFFFF,
            bg_inspector: 0xEFEFF3,
            bg_elevated: 0xFFFFFF,
            bg_elevated_hover: 0xE6E6EC,
            bg_track: 0xD4D4DC,
            hairline: 0xDCDCE3,
            hairline_strong: 0xC6C6D0,
            text_primary: 0x27272A,
            text_secondary: 0x52525B,
            text_muted: 0x71717A,
            segment_active_bg: 0xDCDCE2,
            segment_active_fg: 0x1F1F24,
            segment_inactive_bg: 0xF7F7F9,
            highlight_alpha: 220,
            shadow_alpha: 22,
            backdrop_alpha: 90,
        }
    }
}

pub fn c(hex: u32) -> Rgba {
    rgb(hex)
}

pub fn ca(hex_rgb: u32, alpha: u8) -> Rgba {
    rgba((hex_rgb << 8) | (alpha as u32))
}

/// Единая шкала скруглений V2 (вложенный радиус: inner = outer - padding)
pub const V2_RADIUS_CARD: f32 = 12.0;    // карточки, модалки, секции
pub const V2_RADIUS_CONTROL: f32 = 8.0;  // кнопки, переключатели, эффекты, HEX
pub const V2_RADIUS_INNER: f32 = 6.0;    // вложенные превью внутри карточек (12 - 6 = 6)

/// Единая мягкая тень ТОЛЬКО для парящих слоёв (док, попапы, модалки)
pub fn shadow_elevated(pal: Palette) -> Vec<gpui::BoxShadow> {
    let rgb_col = if pal.is_light { 0x18181B } else { 0x000000 };
    vec![gpui::BoxShadow {
        color: ca(rgb_col, if pal.is_light { 24 } else { 110 }).into(),
        offset: gpui::point(gpui::px(0.), gpui::px(8.)),
        blur_radius: gpui::px(24.),
        spread_radius: gpui::px(0.),
        inset: false,
    }]
}

/// Лёгкая тень только для активной пилюли внутри сегментного переключателя и ручки слайдера
pub fn shadow_control(pal: Palette) -> Vec<gpui::BoxShadow> {
    vec![gpui::BoxShadow {
        color: ca(0x000000, if pal.is_light { 18 } else { 70 }).into(),
        offset: gpui::point(gpui::px(0.), gpui::px(1.)),
        blur_radius: gpui::px(3.),
        spread_radius: gpui::px(0.),
        inset: false,
    }]
}
