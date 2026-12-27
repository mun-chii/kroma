use crate::driver::Rgb;
use gpui::RenderImage;
use image::{Frame, RgbaImage, imageops::FilterType};
use smallvec::SmallVec;
use std::collections::HashMap;
use std::f32::consts::TAU;
use std::path::Path;
use std::sync::Arc;

/// Кривая прозрачности нижнего слоя подсветки (из LightEffectPage.xaml.cs)
pub const BACKLIGHT_CURVE: [f32; 10] = [
    0.00, // 0
    0.42, // 1
    0.55, // 2
    0.66, // 3
    0.76, // 4
    0.84, // 5
    0.90, // 6
    0.95, // 7
    0.98, // 8
    1.00, // 9
];

/// Кривая прозрачности верхнего glow-слоя (из LightEffectPage.xaml.cs)
pub const GLOW_OVERLAY_CURVE: [f32; 10] = [
    0.00, // 0
    0.06, // 1
    0.10, // 2
    0.14, // 3
    0.18, // 4
    0.22, // 5
    0.26, // 6
    0.30, // 7
    0.34, // 8
    0.38, // 9
];

/// Возвращает точный цвет без искажения насыщенности и оттенка поканальной гаммой
pub fn boost_for_preview(color: Rgb) -> Rgb {
    color
}

/// Подмешиваем белый к цвету для мягкого ореола подсветки
pub fn lighten_for_glow(color: Rgb, amount: f32) -> Rgb {
    let mix = |v: u8| -> u8 {
        let f = v as f32 + (255.0 - v as f32) * amount;
        f.clamp(0.0, 255.0).round() as u8
    };
    Rgb::new(mix(color.r), mix(color.g), mix(color.b))
}

pub fn backlight_opacity(brightness: u8, max_brightness: u8) -> f32 {
    if max_brightness == 0 {
        return 0.0;
    }
    if max_brightness <= 9 {
        let idx = (brightness as usize).min(9);
        return BACKLIGHT_CURVE[idx];
    }
    let norm = (brightness as f32 / max_brightness as f32).clamp(0.0, 1.0);
    let idx = (norm * 9.0).round() as usize;
    BACKLIGHT_CURVE[idx.min(9)]
}

pub fn glow_opacity(brightness: u8, max_brightness: u8) -> f32 {
    if max_brightness == 0 {
        return 0.0;
    }
    if max_brightness <= 9 {
        let idx = (brightness as usize).min(9);
        return GLOW_OVERLAY_CURVE[idx];
    }
    let norm = (brightness as f32 / max_brightness as f32).clamp(0.0, 1.0);
    let idx = (norm * 9.0).round() as usize;
    GLOW_OVERLAY_CURVE[idx.min(9)]
}

/// Возвращает `(rgb, brightness_0_1)` для конкретной клавиши по её нормализованным координатам
/// `(nx, ny)` и индексу в «змейке» (`snake_idx / snake_total`).
/// Используется для плавного 60fps per-key рендера БЕЗ аллокаций GPU-текстур на каждый кадр.
#[allow(clippy::too_many_arguments)]
pub fn sample_key_effect(
    effect_id: u8,
    colorful: bool,
    base_color: Rgb,
    key_id: u16,
    nx: f32,
    ny: f32,
    snake_pos: f32,
    phase: f32,
) -> (Rgb, f32) {
    let (base_h, base_s, base_v) = base_color.to_hsv();

    match effect_id {
        0 => (base_color, 0.0),
        // Fixed on: один цвет либо статичные концентрические кольца от центра (красный -> зелёный -> голубой/синий)
        1 => {
            if colorful {
                let dx = nx - 0.5;
                let dy = (ny - 0.5) * 0.65;
                let dist = (dx * dx + dy * dy).sqrt();
                let h = (dist * 460.0).clamp(0.0, 225.0);
                (Rgb::from_hsv(h, 0.95, 1.0), 1.0)
            } else {
                (base_color, 1.0)
            }
        }
        21 => (base_color, 1.0),
        // Retro snake: плавный ping-pong строго по реальным клавишам
        10 => {
            let cycle = (phase * 0.42).rem_euclid(2.0);
            let head = if cycle <= 1.0 { cycle } else { 2.0 - cycle };
            let dist = (snake_pos - head).abs();
            // Плавный хвост длиной ~14% клавиатуры (smoothstep)
            let trail = (1.0 - dist / 0.14).clamp(0.0, 1.0);
            let smooth = trail * trail * (3.0 - 2.0 * trail);
            let h = if colorful {
                let seed = hash_u32((key_id as u32).wrapping_mul(2654435761));
                (seed % 360) as f32
            } else {
                base_h
            };
            let s = if colorful { 0.96 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), smooth)
        }
        // Reaction (12): в каждый момент нажата и светится ТОЛЬКО ОДНА клавиша (быстрый fade-in -> fade-out)
        12 => {
            let step_len = 0.85;
            let press_idx = (phase / step_len).floor() as u32;
            let local = (phase / step_len).rem_euclid(1.0);
            let target_seed = hash_u32(press_idx.wrapping_mul(1664525).wrapping_add(1013904223));
            // Выбираем ровно одну клавишу из 80 (id 1..=80)
            let target_key_id = ((target_seed % 80) + 1) as u16;
            if key_id != target_key_id {
                return (base_color, 0.0);
            }
            let fade = if local < 0.10 {
                local / 0.10
            } else if local < 0.78 {
                (1.0 - (local - 0.10) / 0.68).powf(1.5)
            } else {
                0.0
            };
            let h = if colorful {
                ((target_seed >> 7) % 360) as f32
            } else {
                base_h
            };
            let s = if colorful { 0.95 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), fade)
        }
        // Ripples (7): при Colorful у каждой клавиши свой цвет
        7 => {
            let cycle_len = 2.6;
            let local = (phase / cycle_len).rem_euclid(1.0);
            let drop_idx = (phase / cycle_len).floor() as u32;
            let seed = hash_u32(drop_idx.wrapping_mul(1664525).wrapping_add(1013904223));
            let ox = 0.15 + ((seed % 700) as f32 / 1000.0);
            let oy = 0.18 + (((seed >> 10) % 640) as f32 / 1000.0);
            let dx = nx - ox;
            let dy = (ny - oy) * 0.42;
            let dist = (dx * dx + dy * dy).sqrt();
            let radius = local * 0.95;
            let behind = radius - dist;
            let intensity = if dist > radius {
                let lead = (1.0 - (dist - radius) / 0.12).clamp(0.0, 1.0);
                lead * (1.0 - local).powf(0.85)
            } else {
                let trail = (1.0 - behind / 0.48).clamp(0.0, 1.0);
                trail * (1.0 - local).powf(0.75)
            };
            let h = if colorful {
                let key_seed = hash_u32((key_id as u32).wrapping_mul(2654435761) ^ seed);
                (key_seed % 360) as f32
            } else {
                base_h
            };
            let s = if colorful { 0.96 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), intensity)
        }
        _ => sample_effect(effect_id, colorful, base_h, base_s, base_v, nx, ny, phase),
    }
}

/// GPU плавно интерполирует его под маской `aula_f75_mask.png`, поэтому нагрузка почти нулевая.
#[allow(dead_code)]
pub fn render_spatial_backlight(
    effect_id: u8,
    colorful: bool,
    base_color: Rgb,
    brightness: u8,
    max_brightness: u8,
    phase: f32,
) -> Option<Arc<RenderImage>> {
    let base_alpha = backlight_opacity(brightness, max_brightness);
    if base_alpha <= 0.001 || effect_id == 0 {
        return None;
    }

    const W: u32 = 48;
    const H: u32 = 20;
    let mut buf = vec![0u8; (W * H * 4) as usize];
    let (base_h, base_s, base_v) = base_color.to_hsv();

    for y in 0..H {
        let ny = y as f32 / (H - 1) as f32;
        for x in 0..W {
            let nx = x as f32 / (W - 1) as f32;
            let (col, intensity) = sample_effect(
                effect_id,
                colorful,
                base_h,
                base_s,
                base_v,
                nx,
                ny,
                phase,
            );
            let boosted = boost_for_preview(col);
            let a = (intensity.clamp(0.0, 1.0) * base_alpha * 255.0).round() as u8;
            let o = ((y * W + x) * 4) as usize;
            // gpui::RenderImage использует порядок байтов BGRA
            buf[o] = boosted.b;
            buf[o + 1] = boosted.g;
            buf[o + 2] = boosted.r;
            buf[o + 3] = a;
        }
    }

    let rgba = RgbaImage::from_raw(W, H, buf)?;
    let frames: SmallVec<[Frame; 1]> = SmallVec::from_elem(Frame::new(rgba), 1);
    Some(Arc::new(RenderImage::new(frames)))
}

#[allow(clippy::too_many_arguments)]
fn sample_effect(
    effect_id: u8,
    colorful: bool,
    base_h: f32,
    base_s: f32,
    base_v: f32,
    nx: f32,
    ny: f32,
    phase: f32,
) -> (Rgb, f32) {
    let t = phase * TAU;

    match effect_id {
        // Fixed on / Self-define
        1 | 21 => (Rgb::from_hsv(base_h, base_s, base_v), 1.0),

        // Respire: плавное дыхание; при Colorful — статичная радуга слева направо (без смены цветов)
        2 => {
            let pulse = 0.15 + 0.85 * ((t * 0.45).sin() * 0.5 + 0.5);
            let h = if colorful {
                (nx * 300.0).rem_euclid(360.0)
            } else {
                base_h
            };
            let s = if colorful { 0.95 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), pulse)
        }

        // Rainbow: вся клавиатура целиком плавно сменяет цвета по очереди
        3 => {
            let h = (phase * 70.0).rem_euclid(360.0);
            (Rgb::from_hsv(h, 0.95, 1.0), 1.0)
        }

        // Rainbow wheel (6) / Windmill (15) — при Colorful крутится спектр,
        // при «Один» крутится градиент выбранного цвета с затемнением
        6 | 15 => {
            let dx = nx - 0.5;
            let dy = (ny - 0.5) * 0.45;
            let angle = dy.atan2(dx);
            let dir = if effect_id == 15 { -1.0 } else { 1.0 };
            if colorful {
                let h = (angle.to_degrees() + dir * phase * 160.0).rem_euclid(360.0);
                (Rgb::from_hsv(h, 0.95, 1.0), 1.0)
            } else {
                let shade = 0.22 + 0.78 * ((angle + dir * phase * 2.8).sin() * 0.5 + 0.5);
                (Rgb::from_hsv(base_h, base_s, base_v), shade)
            }
        }

        // Ripples (7): мягкий всплеск с широким градиентным хвостом, не гаснет сразу в чёрный
        7 => {
            let cycle_len = 2.6;
            let local = (phase / cycle_len).rem_euclid(1.0);
            let drop_idx = (phase / cycle_len).floor() as u32;
            let seed = hash_u32(drop_idx.wrapping_mul(1664525).wrapping_add(1013904223));
            let ox = 0.15 + ((seed % 700) as f32 / 1000.0);
            let oy = 0.18 + (((seed >> 10) % 640) as f32 / 1000.0);
            let dx = nx - ox;
            let dy = (ny - oy) * 0.42;
            let dist = (dx * dx + dy * dy).sqrt();
            let radius = local * 0.95;
            // Широкий градиентный шлейф позади фронта волны
            let behind = radius - dist;
            let intensity = if dist > radius {
                let lead = (1.0 - (dist - radius) / 0.12).clamp(0.0, 1.0);
                lead * (1.0 - local).powf(0.85)
            } else {
                let trail = (1.0 - behind / 0.48).clamp(0.0, 1.0);
                trail * (1.0 - local).powf(0.75)
            };
            let h = if colorful {
                ((seed >> 5) % 360) as f32
            } else {
                base_h
            };
            let s = if colorful { 0.95 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), intensity)
        }

        // Blossoming (17): расходящаяся радужная волна от центра
        17 => {
            let dx = nx - 0.5;
            let dy = (ny - 0.5) * 0.5;
            let dist = (dx * dx + dy * dy).sqrt() * 2.4;
            let wave = ((dist * 3.0 - t * 1.1).sin() * 0.5 + 0.5).powf(1.6);
            let h = (dist * 240.0 - phase * 120.0).rem_euclid(360.0);
            (Rgb::from_hsv(h, 0.95, 1.0), 0.35 + 0.65 * wave)
        }

        // Raindrops (5): реальные капли падают сверху вниз по столбцам и скатываются с коротким следом
        5 => {
            let col = (nx * 15.0).floor().min(14.0) as u32;
            let col_seed = hash_u32(col.wrapping_mul(1664525).wrapping_add(1013904223));
            let speed = 0.45 + ((col_seed % 100) as f32 / 100.0) * 0.45;
            let offset = ((col_seed >> 8) % 1000) as f32 / 1000.0;
            let drop_pos = phase * speed + offset;
            let head_y = drop_pos.rem_euclid(1.45) - 0.15;
            let dist = head_y - ny;
            // Яркая голова капли и короткий след сверху, скатывающийся вниз
            let intensity = if dist >= 0.0 && dist < 0.36 {
                (1.0 - dist / 0.36).powf(1.5)
            } else {
                0.0
            };
            let h = if colorful {
                let drop_idx = (drop_pos / 1.45).floor() as u32;
                (hash_u32(col_seed ^ drop_idx.wrapping_mul(2654435761)) % 360) as f32
            } else {
                base_h
            };
            let s = if colorful { 0.95 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), intensity)
        }

        // Stars twinkle (8): плавное мерцание огоньков по сетке
        8 => {
            let cell_x = (nx * 14.0).floor() as u32;
            let cell_y = (ny * 6.0).floor() as u32;
            let seed = hash_u32(cell_x.wrapping_mul(37) ^ cell_y.wrapping_mul(91));
            let offset = (seed as f32 / u32::MAX as f32) * TAU;
            let twinkle = ((t + offset).sin() * 0.5 + 0.5).powf(3.2);
            let h = if colorful {
                ((seed % 360) as f32 + phase * 30.0).rem_euclid(360.0)
            } else {
                base_h
            };
            let s = if colorful { 0.92 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), 0.12 + 0.88 * twinkle)
        }

        // Retro snake: ходит туда-обратно (ping-pong), при Colorful каждая клавиша своего цвета
        10 => {
            let rows = 6.0;
            let cols = 15.0;
            let row_f = (ny * rows).min(rows - 0.001);
            let row = row_f.floor() as u32;
            let row_x = if row % 2 == 0 { nx } else { 1.0 - nx };
            let col = (row_x * cols).floor() as u32;
            let pos = (row as f32 + row_x) / rows;

            // Ping-pong: 0 -> 1 -> 0 -> 1 ...
            let cycle = (phase * 0.45).rem_euclid(2.0);
            let head = if cycle <= 1.0 { cycle } else { 2.0 - cycle };
            let dist = (pos - head).abs();
            let trail = (1.0 - dist / 0.18).clamp(0.0, 1.0).powf(1.2);

            let key_seed = hash_u32(row.wrapping_mul(53) ^ col.wrapping_mul(17));
            let h = if colorful {
                ((key_seed % 360) as f32).rem_euclid(360.0)
            } else {
                base_h
            };
            let s = if colorful { 0.96 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), 0.05 + 0.95 * trail)
        }

        // Waterfall (16): меняется целиком ПО РЯДУ (все клавиши одного ряда одного цвета)
        16 => {
            let row = (ny * 6.0).floor().min(5.0) / 6.0;
            let h = ((row * 300.0) - phase * 150.0).rem_euclid(360.0);
            (Rgb::from_hsv(h, 0.95, 1.0), 0.95)
        }

        // Neon stream (11): ровный горизонтальный поток без наклона
        11 => {
            let coord = nx;
            let h = ((coord * 300.0) - phase * 150.0).rem_euclid(360.0);
            if colorful {
                (Rgb::from_hsv(h, 0.95, 1.0), 0.95)
            } else {
                let wave = 0.25 + 0.75 * ((coord * TAU - t).sin() * 0.5 + 0.5);
                (Rgb::from_hsv(base_h, base_s, base_v), wave)
            }
        }

        // Pulse wave (13): более быстрая и компактная волна во все стороны
        13 => {
            let dx = nx - 0.5;
            let dy = (ny - 0.5) * 0.48;
            let dist = (dx * dx + dy * dy).sqrt();
            let wave = ((dist * 11.0 - phase * 3.8).sin() * 0.5 + 0.5).powf(2.4);
            if colorful {
                let row_idx = (ny * 6.0).floor() as u32;
                let col_idx = (nx * 16.0).floor() as u32;
                let key_seed = hash_u32(row_idx.wrapping_mul(73) ^ col_idx.wrapping_mul(197));
                let h = (key_seed % 360) as f32;
                (Rgb::from_hsv(h, 0.96, 1.0), 0.10 + 0.90 * wave)
            } else {
                (Rgb::from_hsv(base_h, base_s, base_v), 0.10 + 0.90 * wave)
            }
        }

        // Flash away (4): нажатие клавиши запускает импульс влево и вправо ТОЛЬКО в этом же ряду,
        // при Colorful каждая клавиша своего цвета
        4 => {
            let row = (ny * 6.0).floor().min(5.0) as u32;
            let row_seed = hash_u32(row.wrapping_mul(1664525).wrapping_add(1013904223));
            let period = 2.0 + ((row_seed % 100) as f32 / 100.0) * 1.4;
            let offset = ((row_seed >> 8) % 1000) as f32 / 1000.0;
            let local = (phase / period + offset).rem_euclid(1.0);
            let cycle_idx = (phase / period + offset).floor() as u32;
            let origin_seed = hash_u32(row_seed ^ cycle_idx.wrapping_mul(2654435761));
            let origin_x = 0.15 + ((origin_seed % 700) as f32 / 1000.0);

            let dist = (nx - origin_x).abs();
            let radius = local * 0.78;
            let front = (1.0 - ((dist - radius).abs() / 0.14)).clamp(0.0, 1.0);
            let env = (1.0 - local).powf(1.25);
            let intensity = if local < 0.85 { front * env } else { 0.0 };

            let h = if colorful {
                let col_idx = (nx * 16.0).floor() as u32;
                let key_seed = hash_u32(row.wrapping_mul(73) ^ col_idx.wrapping_mul(197) ^ cycle_idx.wrapping_mul(31));
                (key_seed % 360) as f32
            } else {
                base_h
            };
            let s = if colorful { 0.95 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), intensity)
        }

        // Retinue scanning / Shadow disappear / Fallback
        _ => {
            let center = (phase * 0.45).sin() * 0.5 + 0.5;
            let dist = (nx - center).abs();
            let band = (1.0 - (dist * 3.2)).clamp(0.0, 1.0).powf(1.5);
            let h = if colorful {
                (nx * 280.0 + phase * 90.0).rem_euclid(360.0)
            } else {
                base_h
            };
            let s = if colorful { 0.92 } else { base_s };
            (Rgb::from_hsv(h, s, 1.0), 0.22 + 0.78 * band)
        }
    }
}

fn hash_u32(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    x
}

struct GlowMask {
    width: u32,
    height: u32,
    alpha: Vec<u8>,
    /// Индекс ближайшей клавиши из `keymap.toml` для каждого пикселя маски (вычисляется один раз)
    owner: Option<(usize, Vec<u16>)>,
}

/// Кэш декодированных glow-масок и последнего отрендеренного тинта
#[derive(Default)]
pub struct GlowCache {
    base_images: HashMap<String, Option<Arc<RenderImage>>>,
    masks: HashMap<String, Option<GlowMask>>,
    tinted: HashMap<String, (Rgb, u8, Arc<RenderImage>)>,
    spatial: HashMap<String, (u64, Arc<RenderImage>)>,
}

impl GlowCache {
    /// Синхронно декодирует и кэширует базовое изображение устройства в формате BGRA,
    /// чтобы на первом кадре корпус клавиатуры появлялся **одновременно** с подсветкой.
    pub fn get_or_load_base(
        &mut self,
        plugin_id: &str,
        base_path: &Path,
    ) -> Option<Arc<RenderImage>> {
        self.base_images
            .entry(plugin_id.to_string())
            .or_insert_with(|| {
                let mut rgba = image::open(base_path).ok()?.to_rgba8();
                for px in rgba.chunks_exact_mut(4) {
                    px.swap(0, 2);
                }
                let frames: SmallVec<[Frame; 1]> = SmallVec::from_elem(Frame::new(rgba), 1);
                Some(Arc::new(RenderImage::new(frames)))
            })
            .as_ref()
            .map(Arc::clone)
    }
    /// Возвращает предрасчитанный `Arc<RenderImage>` в формате BGRA (как требует `gpui::RenderImage`)
    pub fn get_or_render(
        &mut self,
        plugin_id: &str,
        mask_path: &Path,
        color: Rgb,
        opacity: f32,
    ) -> Option<Arc<RenderImage>> {
        let opacity_byte = (opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        if opacity_byte == 0 {
            return None;
        }

        if let Some((cached_color, cached_alpha, cached_img)) = self.tinted.get(plugin_id) {
            if *cached_color == color && *cached_alpha == opacity_byte {
                return Some(Arc::clone(cached_img));
            }
        }

        let mask = self
            .masks
            .entry(plugin_id.to_string())
            .or_insert_with(|| load_glow_mask(mask_path))
            .as_ref()?;

        let glow = lighten_for_glow(color, 0.14);
        let mut buf = vec![0u8; (mask.width as usize) * (mask.height as usize) * 4];
        let op_f = opacity_byte as f32 / 255.0;

        for (i, &m) in mask.alpha.iter().enumerate() {
            let a = (m as f32 * op_f).round() as u8;
            let o = i * 4;
            buf[o] = glow.b;
            buf[o + 1] = glow.g;
            buf[o + 2] = glow.r;
            buf[o + 3] = a;
        }

        let rgba = RgbaImage::from_raw(mask.width, mask.height, buf)?;
        let frames: SmallVec<[Frame; 1]> = SmallVec::from_elem(Frame::new(rgba), 1);
        let render_img = Arc::new(RenderImage::new(frames));
        self.tinted.insert(
            plugin_id.to_string(),
            (color, opacity_byte, Arc::clone(&render_img)),
        );
        Some(render_img)
    }

    /// Попиксельно раскрашивает оригинальную `aula_f75_glow.png`, так что светятся
    /// **только** области вокруг активных клавиш в их собственном цвете и яркости.
    pub fn get_or_render_per_key(
        &mut self,
        plugin_id: &str,
        mask_path: &Path,
        keymap: &crate::plugin::Keymap,
        key_colors: &[(Rgb, u8)],
        glow_opacity: f32,
        frame_bucket: u64,
    ) -> Option<Arc<RenderImage>> {
        if glow_opacity <= 0.001 || key_colors.is_empty() {
            return None;
        }
        if let Some((cached_bucket, cached_img)) = self.spatial.get(plugin_id) {
            if *cached_bucket == frame_bucket {
                return Some(Arc::clone(cached_img));
            }
        }

        let mask = self
            .masks
            .entry(plugin_id.to_string())
            .or_insert_with(|| load_glow_mask(mask_path))
            .as_mut()?;

        // Один раз считаем карту «пиксель -> ближайшая клавиша» в разрешении маски
        let needs_owner = match &mask.owner {
            Some((n, _)) => *n != keymap.keys.len(),
            None => true,
        };
        if needs_owner {
            let sx = mask.width as f32 / keymap.ref_width;
            let sy = mask.height as f32 / keymap.ref_height;
            // Используем расстояние до РЕАЛЬНОГО прямоугольника клавиши (а не до центра),
            // чтобы широкие клавиши (Space, Enter, Shift, Backspace) всегда имели один ровный цвет!
            let rects: Vec<(f32, f32, f32, f32)> = keymap
                .keys
                .iter()
                .map(|k| (k.x1 * sx, k.y1 * sy, k.x2 * sx, k.y2 * sy))
                .collect();
            let mut owner = vec![0u16; (mask.width as usize) * (mask.height as usize)];
            for y in 0..mask.height {
                let fy = y as f32;
                for x in 0..mask.width {
                    let fx = x as f32;
                    let mut best = 0usize;
                    let mut best_d = f32::MAX;
                    for (idx, &(x1, y1, x2, y2)) in rects.iter().enumerate() {
                        let dx = if fx < x1 {
                            x1 - fx
                        } else if fx > x2 {
                            fx - x2
                        } else {
                            0.0
                        };
                        let dy = if fy < y1 {
                            y1 - fy
                        } else if fy > y2 {
                            fy - y2
                        } else {
                            0.0
                        };
                        let d = dx * dx + dy * dy;
                        if d < best_d {
                            best_d = d;
                            best = idx;
                            if d == 0.0 {
                                break;
                            }
                        }
                    }
                    owner[(y * mask.width + x) as usize] = best as u16;
                }
            }
            mask.owner = Some((keymap.keys.len(), owner));
        }

        let (_, owner) = mask.owner.as_ref()?;
        let precomputed: Vec<(Rgb, f32)> = key_colors
            .iter()
            .map(|&(col, a)| {
                let g = lighten_for_glow(col, 0.14);
                (g, (a as f32 / 255.0) * glow_opacity * 1.25)
            })
            .collect();

        let mut buf = vec![0u8; (mask.width as usize) * (mask.height as usize) * 4];
        for (i, &m) in mask.alpha.iter().enumerate() {
            if m == 0 {
                continue;
            }
            let k_idx = owner[i] as usize;
            let (glow, factor) = precomputed[k_idx];
            let a = (m as f32 * factor).round() as u8;
            if a == 0 {
                continue;
            }
            let o = i * 4;
            buf[o] = glow.b;
            buf[o + 1] = glow.g;
            buf[o + 2] = glow.r;
            buf[o + 3] = a;
        }

        let rgba = RgbaImage::from_raw(mask.width, mask.height, buf)?;
        let frames: SmallVec<[Frame; 1]> = SmallVec::from_elem(Frame::new(rgba), 1);
        let render_img = Arc::new(RenderImage::new(frames));
        self.spatial
            .insert(plugin_id.to_string(), (frame_bucket, Arc::clone(&render_img)));
        Some(render_img)
    }
}

fn load_glow_mask(path: &Path) -> Option<GlowMask> {
    let img = image::open(path).ok()?.to_rgba8();
    let (w, h) = img.dimensions();

    let img = if w > 960 {
        let new_h = ((h as f32) * (960.0 / w as f32)).round() as u32;
        image::imageops::resize(&img, 960, new_h.max(1), FilterType::Triangle)
    } else {
        img
    };

    let (width, height) = img.dimensions();
    let raw = img.into_raw();

    let has_transparency = raw.chunks_exact(4).any(|px| px[3] < 250);
    let alpha: Vec<u8> = raw
        .chunks_exact(4)
        .map(|px| {
            if has_transparency {
                px[3]
            } else {
                ((px[0] as u16 * 77 + px[1] as u16 * 150 + px[2] as u16 * 29) >> 8) as u8
            }
        })
        .collect();

    Some(GlowMask {
        width,
        height,
        alpha,
        owner: None,
    })
}

