use crate::driver::{DeviceCommand, Rgb};
use crate::i18n::Lang;
use crate::manager::DeviceManager;
use crate::plugin::{DeviceKind, LoadedPlugin};
use crate::views::glow::{GlowCache, backlight_opacity, boost_for_preview, glow_opacity, sample_key_effect};
use crate::views::theme::{self, c, ca};
use gpui::{
    Bounds, Context, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, ParentElement, Pixels, Render, ScrollHandle, Styled, Window,
    WindowControlArea, canvas, div, img, prelude::*, px, svg,
};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

const COLOR_PRESETS: &[Rgb] = &[
    Rgb::new(0xFF, 0xFF, 0xFF),
    Rgb::new(0x00, 0xBD, 0xFF),
    Rgb::new(0x2E, 0xFF, 0xBF),
    Rgb::new(0x00, 0xFF, 0x44),
    Rgb::new(0xFF, 0xA1, 0x00),
    Rgb::new(0xFF, 0x2A, 0x2A),
    Rgb::new(0xFF, 0x00, 0xF2),
    Rgb::new(0x9D, 0x00, 0xFF),
];

const DPI_PRESETS: &[u16] = &[400, 800, 1200, 1600, 3200, 6400];
const HW_THROTTLE: Duration = Duration::from_millis(65);
const INSPECTOR_WIDTH: f32 = 312.0;
const INSPECTOR_PAD_X: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DeviceTab {
    Lighting,
    Sensor,
    Settings,
    Guide,
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Screen {
    Home,
    Device { plugin_id: String, tab: DeviceTab },
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragSlider {
    Brightness,
    Speed,
    Hue,
    Saturation,
    Value,
    Dpi,
}

#[derive(Default)]
struct SliderBounds {
    brightness: Rc<Cell<Bounds<Pixels>>>,
    speed: Rc<Cell<Bounds<Pixels>>>,
    hue: Rc<Cell<Bounds<Pixels>>>,
    saturation: Rc<Cell<Bounds<Pixels>>>,
    value: Rc<Cell<Bounds<Pixels>>>,
    dpi: Rc<Cell<Bounds<Pixels>>>,
}

impl SliderBounds {
    fn get(&self, slider: DragSlider) -> Bounds<Pixels> {
        match slider {
            DragSlider::Brightness => self.brightness.get(),
            DragSlider::Speed => self.speed.get(),
            DragSlider::Hue => self.hue.get(),
            DragSlider::Saturation => self.saturation.get(),
            DragSlider::Value => self.value.get(),
            DragSlider::Dpi => self.dpi.get(),
        }
    }

    fn slot(&self, slider: DragSlider) -> Rc<Cell<Bounds<Pixels>>> {
        match slider {
            DragSlider::Brightness => Rc::clone(&self.brightness),
            DragSlider::Speed => Rc::clone(&self.speed),
            DragSlider::Hue => Rc::clone(&self.hue),
            DragSlider::Saturation => Rc::clone(&self.saturation),
            DragSlider::Value => Rc::clone(&self.value),
            DragSlider::Dpi => Rc::clone(&self.dpi),
        }
    }
}

pub struct KromaApp {
    plugins: Vec<LoadedPlugin>,
    manager: DeviceManager,
    screen: Screen,
    glow_cache: GlowCache,
    slider_bounds: SliderBounds,
    active_drag: Option<(String, DragSlider)>,
    hsv_by_plugin: HashMap<String, (f32, f32, f32)>,
    last_hw_send: Instant,
    anim_phase: f32,
    last_tick: Instant,
    last_state_version: u64,
    custom_presets: Vec<Rgb>,
    last_colors: HashMap<String, Rgb>,
    per_key_colors: HashMap<String, BTreeMap<u8, Rgb>>,
    per_key_presets: HashMap<String, Vec<(String, BTreeMap<u8, Rgb>)>>,
    paint_drag: Option<(String, Rgb)>,
    lang: Lang,
    autostart_enabled: bool,
    sync_accent: bool,
    last_accent_check: Instant,
    last_applied_accent: Option<Rgb>,
    plugins_dir: PathBuf,
    plugins_snapshot: Vec<(String, u64)>,
    last_plugin_scan: Instant,
    tab_anim: f32,
    effects_expanded: bool,
    card_menu_open: Option<String>,
    hex_editing: bool,
    hex_input: String,
    focus_handle: FocusHandle,
    inspector_scroll: ScrollHandle,
}

impl KromaApp {
    pub fn new(
        plugins: Vec<LoadedPlugin>,
        manager: DeviceManager,
        cx: &mut Context<Self>,
    ) -> Self {
        let (custom_presets, last_colors, per_key_colors, per_key_presets, lang, sync_accent) =
            load_app_config();
        let initial_accent = if sync_accent {
            crate::accent::system_accent()
        } else {
            None
        };
        let mut hsv_by_plugin = HashMap::new();
        for p in &plugins {
            let pid = &p.manifest.id;
            let color = if let Some(acc) = initial_accent {
                if p.manifest.capabilities.static_color {
                    if !p.manifest.effects.is_empty() {
                        manager.send(DeviceCommand::SetColorful {
                            plugin_id: pid.clone(),
                            enabled: false,
                        });
                    }
                    manager.send(DeviceCommand::SetColor {
                        plugin_id: pid.clone(),
                        color: acc,
                    });
                    acc
                } else if let Some(&saved) = last_colors.get(pid) {
                    saved
                } else {
                    manager.state_of(pid).color
                }
            } else if let Some(&saved) = last_colors.get(pid) {
                manager.send(DeviceCommand::SetColor {
                    plugin_id: pid.clone(),
                    color: saved,
                });
                saved
            } else {
                manager.state_of(pid).color
            };
            hsv_by_plugin.insert(pid.clone(), color.to_hsv());
        }

        let plugins_dir = resolve_plugins_dir();
        let plugins_snapshot = scan_plugins_snapshot(&plugins_dir);

        // Фоновый цикл анимации превью (~60 fps, без аллокаций GPU-текстур для per-key)
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(16))
                    .await;
                let keep_going = this.update(cx, |app, cx| {
                    app.tick_animation(cx);
                });
                if keep_going.is_err() {
                    break;
                }
            }
        })
        .detach();

        let last_state_version = manager.version();
        let focus_handle = cx.focus_handle();
        let inspector_scroll = ScrollHandle::new();
        Self {
            plugins,
            manager,
            screen: Screen::Home,
            glow_cache: GlowCache::default(),
            slider_bounds: SliderBounds::default(),
            active_drag: None,
            hsv_by_plugin,
            last_hw_send: Instant::now() - HW_THROTTLE,
            anim_phase: 0.0,
            last_tick: Instant::now(),
            last_state_version,
            custom_presets,
            last_colors,
            per_key_colors,
            per_key_presets,
            paint_drag: None,
            lang,
            autostart_enabled: crate::autostart::is_enabled(),
            sync_accent,
            last_accent_check: Instant::now(),
            last_applied_accent: initial_accent,
            plugins_dir,
            plugins_snapshot,
            last_plugin_scan: Instant::now(),
            tab_anim: 1.0,
            effects_expanded: false,
            card_menu_open: None,
            hex_editing: false,
            hex_input: String::new(),
            focus_handle,
            inspector_scroll,
        }
    }

    fn tick_animation(&mut self, cx: &mut Context<Self>) {
        // Реальный dt (ограничен 50мс), чтобы анимации шли плавно и с одинаковой скоростью
        // независимо от нагрузки или частоты кадров.
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.0, 0.05);
        self.last_tick = now;

        // Всегда синхронизируемся с фоновым потоком HID (чтобы при старте и после Refresh
        // интерфейс сразу подтягивал реальный эффект, яркость, скорость и статус устройства).
        let ver = self.manager.version();
        let mut dirty = false;
        if ver != self.last_state_version {
            self.last_state_version = ver;
            dirty = true;
        }

        // Плавное появление контента при переключении вкладок / экранов (~220мс)
        if self.tab_anim < 1.0 {
            self.tab_anim = (self.tab_anim + dt / 0.22).min(1.0);
            dirty = true;
        }

        // Крутим анимацию и на главной (для живого превью текущей настройки), и внутри устройства
        let should_animate = match &self.screen {
            Screen::Home => self.plugins.iter().any(|p| {
                if p.manifest.effects.is_empty() {
                    return false;
                }
                let st = self.manager.state_of(&p.manifest.id);
                st.brightness > 0 && !matches!(st.effect_id, 0 | 21) && !(st.effect_id == 1 && !st.colorful)
            }),
            Screen::Device { plugin_id, .. } => self
                .plugins
                .iter()
                .find(|p| &p.manifest.id == plugin_id)
                .map(|p| {
                    if p.manifest.effects.is_empty() {
                        return false;
                    }
                    let st = self.manager.state_of(plugin_id);
                    st.brightness > 0 && !matches!(st.effect_id, 0 | 21) && !(st.effect_id == 1 && !st.colorful)
                })
                .unwrap_or(false),
            Screen::Settings => false,
        };

        if should_animate {
            let speed = match &self.screen {
                Screen::Device { plugin_id, .. } => self.manager.state_of(plugin_id).speed,
                Screen::Home | Screen::Settings => self
                    .plugins
                    .iter()
                    .find(|p| !p.manifest.effects.is_empty())
                    .map(|p| self.manager.state_of(&p.manifest.id).speed)
                    .unwrap_or(2),
            };
            let speed_mul = 0.24 + (speed as f32) * 0.22;
            self.anim_phase = (self.anim_phase + dt * speed_mul) % 1000.0;
            dirty = true;
        }

        if self.last_plugin_scan.elapsed() >= Duration::from_secs(2) {
            self.last_plugin_scan = Instant::now();
            let snap = scan_plugins_snapshot(&self.plugins_dir);
            if snap != self.plugins_snapshot {
                self.plugins_snapshot = snap;
                self.reload_plugins(cx);
                dirty = true;
            }
        }

        if self.sync_accent && self.last_accent_check.elapsed() >= Duration::from_secs(3) {
            self.last_accent_check = Instant::now();
            if let Some(acc) = crate::accent::system_accent() {
                if self.last_applied_accent != Some(acc) {
                    self.apply_accent_color(acc);
                    dirty = true;
                }
            }
        }

        if dirty {
            cx.notify();
        }
    }

    fn apply_accent_color(&mut self, acc: Rgb) {
        self.last_applied_accent = Some(acc);
        for p in &self.plugins {
            if !p.manifest.capabilities.static_color {
                continue;
            }
            let pid = p.manifest.id.clone();
            self.hsv_by_plugin.insert(pid.clone(), acc.to_hsv());
            self.last_colors.insert(pid.clone(), acc);
            if !p.manifest.effects.is_empty() {
                let st = self.manager.state_of(&pid);
                if let Some(eff) = p.manifest.effects.iter().find(|e| e.id == st.effect_id) {
                    if !eff.color && !eff.colorful && st.effect_id != 0 {
                        self.manager.send(DeviceCommand::SetEffect {
                            plugin_id: pid.clone(),
                            effect_id: 1,
                        });
                    }
                }
                self.manager.send(DeviceCommand::SetColorful {
                    plugin_id: pid.clone(),
                    enabled: false,
                });
            }
            self.manager.send(DeviceCommand::SetColor {
                plugin_id: pid,
                color: acc,
            });
        }
    }

    fn set_sync_accent(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.sync_accent = enabled;
        if enabled {
            if let Some(acc) = crate::accent::system_accent() {
                self.apply_accent_color(acc);
            }
        } else {
            self.last_applied_accent = None;
        }
        self.save_config();
        cx.notify();
    }

    fn save_config(&self) {
        save_app_config(
            &self.custom_presets,
            &self.last_colors,
            &self.per_key_colors,
            &self.per_key_presets,
            self.lang,
            self.sync_accent,
        );
    }

    fn send_per_key_table(&self, plugin_id: &str) {
        let mut colors = Vec::with_capacity(90);
        let map = self.per_key_colors.get(plugin_id);
        for led in 0u8..90 {
            let rgb = map
                .and_then(|m| m.get(&led).copied())
                .unwrap_or(Rgb::new(0, 0, 0));
            colors.push((led, rgb));
        }
        self.manager.send(DeviceCommand::SetKeyColors {
            plugin_id: plugin_id.to_string(),
            colors,
        });
    }

    fn paint_key(&mut self, plugin_id: &str, led: u8, color: Rgb, cx: &mut Context<Self>) {
        let entry = self
            .per_key_colors
            .entry(plugin_id.to_string())
            .or_default();
        let is_off = color.r == 0 && color.g == 0 && color.b == 0;
        let unchanged = if is_off {
            !entry.contains_key(&led)
        } else {
            entry.get(&led).copied() == Some(color)
        };
        if unchanged {
            return;
        }
        if is_off {
            entry.remove(&led);
        } else {
            entry.insert(led, color);
        }
        self.save_config();
        self.send_per_key_table(plugin_id);
        cx.notify();
    }

    fn save_per_key_preset(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        let current = self
            .per_key_colors
            .get(plugin_id)
            .cloned()
            .unwrap_or_default();
        if current.is_empty() {
            return;
        }
        let list = self
            .per_key_presets
            .entry(plugin_id.to_string())
            .or_default();
        let name = format!("{} {}", self.lang.t("Preset"), list.len() + 1);
        list.push((name, current));
        self.save_config();
        cx.notify();
    }

    fn apply_per_key_preset(&mut self, plugin_id: &str, idx: usize, cx: &mut Context<Self>) {
        let Some((_, map)) = self
            .per_key_presets
            .get(plugin_id)
            .and_then(|v| v.get(idx))
            .cloned()
        else {
            return;
        };
        self.per_key_colors.insert(plugin_id.to_string(), map);
        self.save_config();
        self.send_per_key_table(plugin_id);
        cx.notify();
    }

    fn remove_per_key_preset(&mut self, plugin_id: &str, idx: usize, cx: &mut Context<Self>) {
        if let Some(list) = self.per_key_presets.get_mut(plugin_id) {
            if idx < list.len() {
                list.remove(idx);
                self.save_config();
                cx.notify();
            }
        }
    }

    fn fill_all_keys(&mut self, plugin_id: &str, color: Rgb, cx: &mut Context<Self>) {
        let Some(keymap) = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)
            .and_then(|p| p.keymap.as_ref())
        else {
            return;
        };
        let entry = self
            .per_key_colors
            .entry(plugin_id.to_string())
            .or_default();
        entry.clear();
        for k in &keymap.keys {
            if color.r > 0 || color.g > 0 || color.b > 0 {
                entry.insert(k.led, color);
            }
        }
        self.save_config();
        self.send_per_key_table(plugin_id);
        cx.notify();
    }

    fn clear_all_keys(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        self.per_key_colors
            .entry(plugin_id.to_string())
            .or_default()
            .clear();
        self.save_config();
        self.send_per_key_table(plugin_id);
        cx.notify();
    }

    fn set_lang(&mut self, lang: Lang, cx: &mut Context<Self>) {
        if self.lang != lang {
            self.lang = lang;
            self.save_config();
            cx.notify();
        }
    }

    fn set_autostart(&mut self, enabled: bool, cx: &mut Context<Self>) {
        match crate::autostart::set_enabled(enabled) {
            Ok(()) => self.autostart_enabled = enabled,
            Err(err) => eprintln!("[kroma] autostart error: {err}"),
        }
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.active_drag = None;
        self.screen = Screen::Settings;
        self.tab_anim = 0.0;
        cx.notify();
    }

    fn remember_color(&mut self, plugin_id: &str, color: Rgb) {
        self.sync_accent = false;
        self.last_applied_accent = None;
        self.last_colors.insert(plugin_id.to_string(), color);
        self.save_config();
    }

    fn start_hex_edit(&mut self, current: Rgb, window: &mut Window, cx: &mut Context<Self>) {
        self.hex_editing = true;
        self.hex_input = format!("{:02X}{:02X}{:02X}", current.r, current.g, current.b);
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    fn commit_hex_edit(&mut self, cx: &mut Context<Self>) {
        self.hex_editing = false;
        let hex = self.hex_input.trim().trim_start_matches('#');
        if hex.len() == 6 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                u8::from_str_radix(&hex[0..2], 16),
                u8::from_str_radix(&hex[2..4], 16),
                u8::from_str_radix(&hex[4..6], 16),
            ) {
                let color = Rgb::new(r, g, b);
                if let Screen::Device { plugin_id, .. } = &self.screen {
                    let pid = plugin_id.clone();
                    self.hsv_by_plugin.insert(pid.clone(), color.to_hsv());
                    self.remember_color(&pid, color);
                    self.manager.send(DeviceCommand::SetColor {
                        plugin_id: pid,
                        color,
                    });
                }
            }
        }
        cx.notify();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, cx: &mut Context<Self>) {
        if !self.hex_editing {
            return;
        }
        let key = ev.keystroke.key.as_str();
        match key {
            "enter" => self.commit_hex_edit(cx),
            "escape" => {
                self.hex_editing = false;
                cx.notify();
            }
            "backspace" => {
                self.hex_input.pop();
                cx.notify();
            }
            "v" if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform => {
                if let Some(item) = cx.read_from_clipboard() {
                    if let Some(text) = item.text() {
                        let cleaned: String = text
                            .chars()
                            .filter(|ch| ch.is_ascii_hexdigit())
                            .take(6)
                            .map(|ch| ch.to_ascii_uppercase())
                            .collect();
                        if !cleaned.is_empty() {
                            self.hex_input = cleaned;
                            cx.notify();
                        }
                    }
                }
            }
            other if other.len() == 1 && self.hex_input.len() < 6 => {
                let ch = other.chars().next().unwrap();
                if ch.is_ascii_hexdigit() {
                    self.hex_input.push(ch.to_ascii_uppercase());
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    fn open_device(&mut self, plugin_id: String, cx: &mut Context<Self>) {
        let state = self.manager.state_of(&plugin_id);
        self.hsv_by_plugin
            .entry(plugin_id.clone())
            .or_insert_with(|| state.color.to_hsv());

        let (tab, expanded) = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)
            .map(|p| {
                let tab = if p.manifest.capabilities.has_lighting() {
                    DeviceTab::Lighting
                } else if p.manifest.capabilities.has_dpi() {
                    DeviceTab::Sensor
                } else {
                    DeviceTab::Info
                };
                let idx = p
                    .manifest
                    .effects
                    .iter()
                    .position(|e| e.id == state.effect_id);
                let expanded = idx.map(|i| i >= 6).unwrap_or(false);
                (tab, expanded)
            })
            .unwrap_or((DeviceTab::Lighting, false));

        self.effects_expanded = expanded;
        self.screen = Screen::Device { plugin_id, tab };
        self.tab_anim = 0.0;
        cx.notify();
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.active_drag = None;
        self.screen = Screen::Home;
        self.tab_anim = 0.0;
        cx.notify();
    }

    fn set_tab(&mut self, tab: DeviceTab, cx: &mut Context<Self>) {
        self.active_drag = None;
        if let Screen::Device {
            tab: current_tab, ..
        } = &mut self.screen
        {
            if *current_tab != tab {
                *current_tab = tab;
                self.tab_anim = 0.0;
                cx.notify();
            }
        }
    }

    fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        self.manager.send(DeviceCommand::RefreshAll);
        cx.notify();
    }

    fn start_drag(
        &mut self,
        plugin_id: String,
        slider: DragSlider,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.active_drag = Some((plugin_id.clone(), slider));
        self.apply_slider_at(&plugin_id, slider, ev.position.x, false, cx);
    }

    fn handle_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some((plugin_id, slider)) = self.active_drag.clone() else {
            return;
        };
        if ev.pressed_button != Some(MouseButton::Left) {
            self.finish_drag(cx);
            return;
        }
        self.apply_slider_at(&plugin_id, slider, ev.position.x, false, cx);
    }

    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some((plugin_id, slider)) = self.active_drag.take() else {
            return;
        };
        let state = self.manager.state_of(&plugin_id);
        match slider {
            DragSlider::Brightness => self.manager.send(DeviceCommand::SetBrightness {
                plugin_id,
                level: state.brightness,
            }),
            DragSlider::Speed => self.manager.send(DeviceCommand::SetSpeed {
                plugin_id,
                speed: state.speed,
            }),
            DragSlider::Hue | DragSlider::Saturation | DragSlider::Value => {
                self.remember_color(&plugin_id, state.color);
                self.manager.send(DeviceCommand::SetColor {
                    plugin_id,
                    color: state.color,
                })
            }
            DragSlider::Dpi => self.manager.send(DeviceCommand::SetDpi {
                plugin_id,
                dpi: state.dpi,
            }),
        }
        self.last_hw_send = Instant::now();
        cx.notify();
    }

    fn apply_slider_at(
        &mut self,
        plugin_id: &str,
        slider: DragSlider,
        cursor_x: Pixels,
        force_hw: bool,
        cx: &mut Context<Self>,
    ) {
        let bounds = self.slider_bounds.get(slider);
        let width: f32 = bounds.size.width.into();
        if width <= 1.0 {
            return;
        }
        let origin_x: f32 = bounds.origin.x.into();
        let x: f32 = cursor_x.into();
        let t = ((x - origin_x) / width).clamp(0.0, 1.0);

        let Some(caps) = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)
            .map(|p| p.manifest.capabilities.clone())
        else {
            return;
        };

        let should_send_hw = force_hw || self.last_hw_send.elapsed() >= HW_THROTTLE;

        match slider {
            DragSlider::Brightness => {
                if let Some((min, max)) = caps.brightness_range() {
                    let level = (min as f32 + t * (max - min) as f32).round() as u8;
                    let cmd = DeviceCommand::SetBrightness {
                        plugin_id: plugin_id.to_string(),
                        level,
                    };
                    if should_send_hw {
                        self.manager.send(cmd);
                        self.last_hw_send = Instant::now();
                    } else {
                        self.manager.apply_optimistic(&cmd);
                    }
                }
            }
            DragSlider::Speed => {
                let max = caps.speed_max.unwrap_or(4);
                let speed = (t * max as f32).round() as u8;
                let cmd = DeviceCommand::SetSpeed {
                    plugin_id: plugin_id.to_string(),
                    speed,
                };
                if should_send_hw {
                    self.manager.send(cmd);
                    self.last_hw_send = Instant::now();
                } else {
                    self.manager.apply_optimistic(&cmd);
                }
            }
            DragSlider::Hue | DragSlider::Saturation | DragSlider::Value => {
                let state = self.manager.state_of(plugin_id);
                let (mut h, mut s, mut v) = self
                    .hsv_by_plugin
                    .get(plugin_id)
                    .copied()
                    .unwrap_or_else(|| state.color.to_hsv());

                match slider {
                    DragSlider::Hue => h = t * 359.5,
                    DragSlider::Saturation => s = t,
                    DragSlider::Value => v = t,
                    _ => {}
                }

                self.hsv_by_plugin.insert(plugin_id.to_string(), (h, s, v));
                let color = Rgb::from_hsv(h, s, v);
                let cmd = DeviceCommand::SetColor {
                    plugin_id: plugin_id.to_string(),
                    color,
                };
                if should_send_hw {
                    self.manager.send(cmd);
                    self.last_hw_send = Instant::now();
                } else {
                    self.manager.apply_optimistic(&cmd);
                }
            }
            DragSlider::Dpi => {
                let min = caps.dpi_min.unwrap_or(200) as f32;
                let max = caps.dpi_max.unwrap_or(8000) as f32;
                let step = caps.dpi_step.unwrap_or(50).max(1) as f32;
                let raw = min + t * (max - min);
                let dpi = ((raw / step).round() * step).clamp(min, max) as u16;
                let cmd = DeviceCommand::SetDpi {
                    plugin_id: plugin_id.to_string(),
                    dpi,
                };
                if should_send_hw {
                    self.manager.send(cmd);
                    self.last_hw_send = Instant::now();
                } else {
                    self.manager.apply_optimistic(&cmd);
                }
            }
        }

        cx.notify();
    }

    fn render_topbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let active_plugin = match &self.screen {
            Screen::Home | Screen::Settings => None,
            Screen::Device { plugin_id, .. } => {
                self.plugins.iter().find(|p| &p.manifest.id == plugin_id)
            }
        };

        let mut left = div().flex().items_center().gap_3();
        let mut right = div().flex().items_center().gap_3();

        if let Some(plugin) = active_plugin {
            let state = self.manager.state_of(&plugin.manifest.id);

            left = left
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .id("back-home")
                                .w(px(32.))
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.go_home(cx)))
                                .child(icon("arrow-left", 14.0, theme::TEXT_SECONDARY)),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(c(theme::HAIRLINE_STRONG))),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(theme::TEXT_PRIMARY))
                        .child(plugin.manifest.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(if state.connected {
                            c(theme::TEXT_SECONDARY)
                        } else {
                            c(theme::TEXT_MUTED)
                        })
                        .child(div().size(px(6.)).rounded_full().bg(c(if state.connected {
                            theme::STATUS_ONLINE
                        } else {
                            theme::STATUS_OFFLINE
                        })))
                        .child(if state.connected {
                            state.connection_mode.label()
                        } else {
                            self.lang.offline()
                        }),
                );

            if let Some(pct) = state.battery_percent {
                right = right.child(render_battery_inline(pct, state.battery_charging));
            }
        } else if matches!(self.screen, Screen::Settings) {
            left = left
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .id("back-home-settings")
                                .w(px(32.))
                                .h(px(32.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.go_home(cx)))
                                .child(icon("arrow-left", 14.0, theme::TEXT_SECONDARY)),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(c(theme::HAIRLINE_STRONG))),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(theme::TEXT_PRIMARY))
                        .child(self.lang.t("Settings")),
                );
        } else {
            left = left.child(
                div()
                    .pl_4()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(c(theme::TEXT_PRIMARY))
                    .child("kroma"),
            );
        }

        right = right.child(
            div()
                .flex()
                .items_center()
                .child(
                    div()
                        .id("settings-btn")
                        .w(px(32.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(if matches!(self.screen, Screen::Settings) {
                            c(theme::BG_ELEVATED)
                        } else {
                            c(theme::BG_CHROME)
                        })
                        .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            if matches!(this.screen, Screen::Settings) {
                                this.go_home(cx);
                            } else {
                                this.open_settings(cx);
                            }
                        }))
                        .child(icon("settings", 13.0, theme::TEXT_SECONDARY)),
                )
                .child(
                    div()
                        .id("refresh-btn")
                        .w(px(32.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_devices(cx)))
                        .child(icon("refresh-cw", 13.0, theme::TEXT_SECONDARY)),
                )
                .child(div().w(px(1.)).h(px(14.)).bg(c(theme::HAIRLINE_STRONG)))
                // Квадратные кнопки управления окном (32×32px) вплотную друг к другу с hover
                .child(
                    div()
                        .id("win-min")
                        .w(px(32.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                        .window_control_area(WindowControlArea::Min)
                        .cursor_pointer()
                        .on_click(|_, window, _| window.minimize_window())
                        .child(div().w(px(10.)).h(px(1.)).bg(c(theme::TEXT_SECONDARY))),
                )
                .child(
                    div()
                        .id("win-max")
                        .w(px(32.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                        .window_control_area(WindowControlArea::Max)
                        .cursor_pointer()
                        .on_click(|_, window, _| window.zoom_window())
                        .child(
                            div()
                                .size(px(10.))
                                .border_1()
                                .border_color(c(theme::TEXT_SECONDARY)),
                        ),
                )
                .child(
                    div()
                        .id("win-close")
                        .w(px(32.))
                        .h(px(32.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(c(theme::TEXT_SECONDARY))
                        .hover(|s| s.bg(c(0xC42B1C)).text_color(c(0xFFFFFF)))
                        .window_control_area(WindowControlArea::Close)
                        .cursor_pointer()
                        .on_click(|_, _, cx| {
                            if !crate::tray::hide_app_window() {
                                cx.quit();
                            }
                        })
                        .child(div().text_sm().child("✕")),
                ),
        );

        // Зону перетаскивания ставим ТОЛЬКО на пустую середину, чтобы не перехватывала клики по ← и ↻!
        let drag_spacer = div()
            .flex_1()
            .h_full()
            .window_control_area(WindowControlArea::Drag);

        div()
            .h(px(32.))
            .flex()
            .items_center()
            .bg(c(theme::BG_CHROME))
            .border_b_1()
            .border_color(c(theme::HAIRLINE))
            .child(left)
            .child(drag_spacer)
            .child(right)
    }

    fn open_plugins_folder(&self) {
        let dir = &self.plugins_dir;
        let _ = std::fs::create_dir_all(dir);
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer").arg(dir).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(dir).spawn();
    }

    fn pick_and_install_plugin(&mut self, cx: &mut Context<Self>) {
        let dest_dir = self.plugins_dir.clone();
        cx.spawn(async move |this, cx| {
            let chosen = cx
                .background_executor()
                .spawn(async move { pick_plugin_file() })
                .await;

            let Some(src) = chosen else {
                return;
            };
            let Some(name) = src.file_name().map(|n| n.to_os_string()) else {
                return;
            };
            let _ = std::fs::create_dir_all(&dest_dir);
            let dst = dest_dir.join(name);
            if src != dst {
                if let Err(err) = std::fs::copy(&src, &dst) {
                    eprintln!("[kroma] Не удалось скопировать плагин: {err}");
                    return;
                }
            }
            let _ = this.update(cx, |app, cx| {
                app.reload_plugins(cx);
            });
        })
        .detach();
    }

    fn remove_plugin(&mut self, plugin_id: &str, cx: &mut Context<Self>) {
        self.card_menu_open = None;
        let folder = self.plugins_dir.join(plugin_id);
        if folder.is_dir() {
            let _ = std::fs::remove_dir_all(&folder);
        }
        for ext in ["kroma", "zip"] {
            let archive = self.plugins_dir.join(format!("{plugin_id}.{ext}"));
            if archive.is_file() {
                let _ = std::fs::remove_file(&archive);
            }
        }
        self.reload_plugins(cx);
    }

    fn reload_plugins(&mut self, cx: &mut Context<Self>) {
        self.plugins = crate::plugin::load_plugins(&self.plugins_dir);
        self.plugins_snapshot = scan_plugins_snapshot(&self.plugins_dir);
        for p in &self.plugins {
            let pid = &p.manifest.id;
            let color = self
                .last_colors
                .get(pid)
                .copied()
                .unwrap_or_else(|| self.manager.state_of(pid).color);
            self.hsv_by_plugin
                .entry(pid.clone())
                .or_insert_with(|| color.to_hsv());
        }
        self.manager.send(DeviceCommand::RefreshAll);
        cx.notify();
    }

    fn render_home(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().w_full().max_w(px(1060.)).flex().flex_wrap().gap_4();

        for i in 0..self.plugins.len() {
            let plugin = self.plugins[i].clone();
            let id = plugin.manifest.id.clone();
            let state = self.manager.state_of(&id);
            let max_b = plugin.manifest.capabilities.brightness_max.unwrap_or(9);
            let is_wide = plugin.manifest.kind == DeviceKind::Keyboard;

            // Живое превью текущей настройки прямо на карточке
            let preview = render_device_preview(
                &plugin,
                state.color,
                state.brightness,
                max_b,
                state.effect_id,
                state.colorful,
                self.anim_phase,
                false,
                self.per_key_colors.get(&id),
                &mut self.glow_cache,
            );
            let click_id = id.clone();

            let mut status_row = div()
                .flex()
                .items_center()
                .gap_2()
                .text_xs()
                .text_color(c(theme::TEXT_MUTED))
                .child(div().size(px(6.)).rounded_full().bg(c(if state.connected {
                    theme::STATUS_ONLINE
                } else {
                    theme::STATUS_OFFLINE
                })))
                .child(if state.connected {
                    state.connection_mode.label()
                } else {
                    self.lang.offline()
                });

            if let Some(pct) = state.battery_percent {
                status_row = status_row.child(render_battery_inline(pct, state.battery_charging));
            }

            let menu_open = self.card_menu_open.as_deref() == Some(id.as_str());
            let menu_toggle_id = id.clone();
            let menu_remove_id = id.clone();
            let dots_btn = div()
                .id(gpui::SharedString::from(format!("card-menu-{id}")))
                .size(px(28.))
                .rounded_md()
                .flex()
                .items_center()
                .justify_center()
                .border_1()
                .border_color(c(theme::HAIRLINE_STRONG))
                .bg(if menu_open {
                    c(theme::BG_ELEVATED_HOVER)
                } else {
                    c(theme::BG_INSPECTOR)
                })
                .hover(|s| s.bg(c(theme::BG_ELEVATED_HOVER)))
                .text_sm()
                .text_color(c(theme::TEXT_SECONDARY))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if this.card_menu_open.as_deref() == Some(menu_toggle_id.as_str()) {
                        this.card_menu_open = None;
                    } else {
                        this.card_menu_open = Some(menu_toggle_id.clone());
                    }
                    cx.notify();
                }))
                .child("⋯");

            let card = div()
                .id(gpui::SharedString::from(format!("card-{id}")))
                .relative()
                .when(is_wide, |el| el.w(px(500.)))
                .when(!is_wide, |el| el.w(px(270.)))
                .h(px(310.))
                .rounded_xl()
                .bg(c(theme::BG_INSPECTOR))
                .border_1()
                .border_color(c(theme::HAIRLINE))
                .hover(|s| {
                    s.bg(c(theme::BG_ELEVATED))
                        .border_color(c(theme::HAIRLINE_STRONG))
                })
                .cursor_pointer()
                .flex()
                .flex_col()
                .justify_between()
                .p_5()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.card_menu_open.is_some() {
                        this.card_menu_open = None;
                        cx.notify();
                        return;
                    }
                    this.open_device(click_id.clone(), cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_start()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(
                                    div()
                                        .text_lg()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(c(theme::TEXT_PRIMARY))
                                        .child(plugin.manifest.name.clone()),
                                )
                                .child(status_row),
                        )
                        .child(dots_btn),
                )
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(preview),
                )
                .when(menu_open, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(52.))
                            .right(px(20.))
                            .w(px(172.))
                            .p_1()
                            .rounded_lg()
                            .bg(c(theme::BG_CHROME))
                            .border_1()
                            .border_color(c(theme::HAIRLINE_STRONG))
                            .shadow(vec![gpui::BoxShadow {
                                color: ca(0x000000, 160).into(),
                                offset: gpui::point(px(0.), px(6.)),
                                blur_radius: px(16.),
                                spread_radius: px(0.),
                                inset: false,
                            }])
                            .child(
                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "card-remove-{menu_remove_id}"
                                    )))
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded_md()
                                    .text_xs()
                                    .text_color(c(0xF87171))
                                    .hover(|s| s.bg(ca(0xEF4444, 38)).text_color(c(0xFCA5A5)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.remove_plugin(&menu_remove_id, cx);
                                    }))
                                    .child(self.lang.t("Remove device")),
                            ),
                    )
                });

            row = row.child(card);
        }

        // Карточка «+ Добавить устройство» прямо на главной (открывает папку plugins/)
        row = row.child(
            div()
                .id("add-device-card")
                .w(px(240.))
                .h(px(310.))
                .rounded_xl()
                .bg(c(theme::BG_CHROME))
                .border_1()
                .border_dashed()
                .border_color(c(theme::HAIRLINE_STRONG))
                .hover(|s| {
                    s.bg(c(theme::BG_INSPECTOR))
                        .border_color(c(theme::TEXT_MUTED))
                })
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2p5()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick_and_install_plugin(cx);
                }))
                .child(
                    div()
                        .size(px(40.))
                        .rounded_full()
                        .bg(c(theme::BG_ELEVATED))
                        .border_1()
                        .border_color(c(theme::HAIRLINE_STRONG))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon("plus", 18.0, theme::TEXT_SECONDARY)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(c(theme::TEXT_PRIMARY))
                        .child(self.lang.add_device()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c(theme::TEXT_MUTED))
                        .child(self.lang.t("Select .kroma file")),
                ),
        );

        let ease = 1.0 - (1.0 - self.tab_anim).powi(4);
        let slide_y = (1.0 - ease) * 10.0;
        div()
            .flex_1()
            .opacity(ease)
            .px_10()
            .pt(px(32.0 + slide_y))
            .pb_10()
            .flex()
            .flex_col()
            .items_center()
            .justify_start()
            .child(
                div()
                    .w_full()
                    .max_w(px(1060.))
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(c(theme::TEXT_PRIMARY))
                                    .child(self.lang.devices()),
                            ),
                    )
                    .child(row),
            )
    }

    fn render_device(
        &mut self,
        plugin_id: &str,
        active_tab: DeviceTab,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(plugin) = self
            .plugins
            .iter()
            .find(|p| p.manifest.id == plugin_id)
            .cloned()
        else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(c(theme::TEXT_MUTED))
                .child(self.lang.plugin_not_found());
        };

        let state = self.manager.state_of(plugin_id);
        let caps = &plugin.manifest.capabilities;
        let max_b = caps.brightness_max.unwrap_or(9);

        // Вкладки с нижним подчёркиванием (строго и без «пилюльного» шума)
        let mut tabs = div()
            .h(px(42.))
            .px_6()
            .flex()
            .items_center()
            .gap_5()
            .border_b_1()
            .border_color(c(theme::HAIRLINE));

        if caps.has_lighting() {
            tabs = tabs.child(self.render_underline_tab(
                "tab-light",
                self.lang.tab_lighting(),
                DeviceTab::Lighting,
                active_tab == DeviceTab::Lighting,
                cx,
            ));
        }
        if caps.has_dpi() || !caps.polling_rates.is_empty() {
            tabs = tabs.child(self.render_underline_tab(
                "tab-sensor",
                self.lang.tab_sensor(),
                DeviceTab::Sensor,
                active_tab == DeviceTab::Sensor,
                cx,
            ));
        }
        if caps.static_color || !caps.sleep_options.is_empty() || caps.reset_device {
            tabs = tabs.child(self.render_underline_tab(
                "tab-settings",
                self.lang.t("Settings"),
                DeviceTab::Settings,
                active_tab == DeviceTab::Settings,
                cx,
            ));
        }
        if !plugin.manifest.shortcuts.is_empty() || !plugin.manifest.guide.is_empty() {
            tabs = tabs.child(self.render_underline_tab(
                "tab-guide",
                self.lang.tab_guide(),
                DeviceTab::Guide,
                active_tab == DeviceTab::Guide,
                cx,
            ));
        }
        tabs = tabs.child(self.render_underline_tab(
            "tab-info",
            self.lang.tab_info(),
            DeviceTab::Info,
            active_tab == DeviceTab::Info,
            cx,
        ));

        let body = match active_tab {
            DeviceTab::Lighting => self
                .render_lighting_inspector(&plugin, &state, cx)
                .into_any_element(),
            DeviceTab::Sensor => self
                .render_sensor_inspector(&plugin, &state, cx)
                .into_any_element(),
            DeviceTab::Settings => self
                .render_device_settings_inspector(&plugin, &state, cx)
                .into_any_element(),
            DeviceTab::Guide => self.render_guide_inspector(&plugin).into_any_element(),
            DeviceTab::Info => self
                .render_info_inspector(&plugin, &state)
                .into_any_element(),
        };

        // Ease-out cubic для плавного появления содержимого вкладки
        let ease = 1.0 - (1.0 - self.tab_anim).powi(4);
        let max_off: f32 = self.inspector_scroll.max_offset().y.into();
        let cur_off: f32 = (-self.inspector_scroll.offset().y).into();
        let bounds_h: f32 = self.inspector_scroll.bounds().size.height.into();
        let scroll_bar = (max_off > 1.0 && bounds_h > 16.0).then(|| {
            let pad = 4.0_f32;
            let track_h = (bounds_h - pad * 2.0).max(28.0);
            let thumb_h = (track_h * (bounds_h / (bounds_h + max_off))).clamp(28.0, track_h);
            let t = (cur_off / max_off).clamp(0.0, 1.0);
            let thumb_y = pad + (track_h - thumb_h) * t;
            div()
                .absolute()
                .top(px(thumb_y))
                .right(px(3.))
                .w(px(3.))
                .h(px(thumb_h))
                .rounded_full()
                .bg(ca(theme::TEXT_MUTED, 140))
        });

        let inspector = div()
            .w(px(INSPECTOR_WIDTH))
            .bg(c(theme::BG_INSPECTOR))
            .border_r_1()
            .border_color(c(theme::HAIRLINE))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(tabs)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("inspector-scroll")
                            .track_scroll(&self.inspector_scroll)
                            .size_full()
                            .overflow_y_scroll()
                            .opacity(ease)
                            .px(px(INSPECTOR_PAD_X))
                            .pt(px(16.0 + (1.0 - ease) * 8.0))
                            .pb_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(body),
                    )
                    .when_some(scroll_bar, |el, bar| el.child(bar)),
            );

        // Чистая студийная сцена с реальной пространственной анимацией подсветки
        let preview = render_device_preview(
            &plugin,
            state.color,
            state.brightness,
            max_b,
            state.effect_id,
            state.colorful,
            self.anim_phase,
            true,
            self.per_key_colors.get(plugin_id),
            &mut self.glow_cache,
        );

        let stage_content = if state.effect_id == 21 {
            if let Some(keymap) = plugin.keymap.as_ref() {
                let w = 720.0_f32;
                let h = 300.0_f32;
                let sx = w / keymap.ref_width;
                let sy = h / keymap.ref_height;
                let brush = state.color;
                let mut hit_layer = div().absolute().top_0().left_0().w(px(w)).h(px(h));
                for k in &keymap.keys {
                    let led = k.led;
                    let pid_l = plugin_id.to_string();
                    let pid_r = plugin_id.to_string();
                    let kid = k.id;
                    hit_layer = hit_layer.child(
                        div()
                            .id(gpui::SharedString::from(format!("key-paint-{kid}")))
                            .absolute()
                            .left(px(k.x1 * sx))
                            .top(px(k.y1 * sy))
                            .w(px((k.x2 - k.x1) * sx))
                            .h(px((k.y2 - k.y1) * sy))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(ca(0xFFFFFF, 0))
                            .hover(|st| st.border_color(ca(0xFFFFFF, 190)).bg(ca(0xFFFFFF, 28)))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.paint_drag = Some((pid_l.clone(), brush));
                                    this.paint_key(&pid_l, led, brush, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, _, cx| {
                                    let erase = Rgb::new(0, 0, 0);
                                    this.paint_drag = Some((pid_r.clone(), erase));
                                    this.paint_key(&pid_r, led, erase, cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                                if ev.pressed_button.is_none() {
                                    this.paint_drag = None;
                                    return;
                                }
                                if let Some((drag_pid, drag_color)) = this.paint_drag.clone() {
                                    this.paint_key(&drag_pid, led, drag_color, cx);
                                }
                            })),
                    );
                }
                div()
                    .relative()
                    .w(px(w))
                    .h(px(h))
                    .child(preview)
                    .child(hit_layer)
                    .into_any_element()
            } else {
                preview.into_any_element()
            }
        } else {
            preview.into_any_element()
        };

        let stage = div()
            .flex_1()
            .bg(c(theme::BG_APP))
            .flex()
            .items_center()
            .justify_center()
            .p_10()
            .child(stage_content);

        div()
            .flex_1()
            .flex()
            .overflow_hidden()
            .child(inspector)
            .child(stage)
    }

    fn render_underline_tab(
        &self,
        id: &'static str,
        label: &'static str,
        tab: DeviceTab,
        active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        div()
            .id(id)
            .h_full()
            .relative()
            .flex()
            .items_center()
            .text_xs()
            .font_weight(if active {
                gpui::FontWeight::MEDIUM
            } else {
                gpui::FontWeight::NORMAL
            })
            .text_color(if active {
                c(theme::TEXT_PRIMARY)
            } else {
                c(theme::TEXT_MUTED)
            })
            .hover(|s| s.text_color(c(theme::TEXT_PRIMARY)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
            .child(label)
            .when(active, |el| {
                el.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(c(theme::TEXT_PRIMARY)),
                )
            })
    }

    fn render_lighting_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let plugin_id = plugin.manifest.id.clone();
        let (h, s, v) = self
            .hsv_by_plugin
            .get(&plugin_id)
            .copied()
            .unwrap_or_else(|| state.color.to_hsv());

        let mut root = div().flex().flex_col().gap_4();

        // Яркость
        if let Some((min, max)) = plugin.manifest.capabilities.brightness_range() {
            let current = state.brightness.clamp(min, max);
            let t = if max > min {
                ((current - min) as f32 / (max - min) as f32).clamp(0.0, 1.0)
            } else {
                1.0
            };
            let label = if max <= 9 {
                format!("{current} / {max}")
            } else {
                format!("{current}%")
            };

            let track = self.render_slider(
                "slider-brightness",
                &plugin_id,
                DragSlider::Brightness,
                t,
                (0..16)
                    .map(|i| {
                        if i as f32 / 15.0 <= t {
                            c(theme::TEXT_PRIMARY)
                        } else {
                            c(theme::BG_TRACK)
                        }
                    })
                    .collect(),
                c(theme::TEXT_PRIMARY),
                cx,
            );

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(render_row_header(self.lang.brightness(), label))
                    .child(track),
            );
        }

        let effects = &plugin.manifest.effects;
        let has_effects = !effects.is_empty();
        let current_eff = effects.iter().find(|e| e.id == state.effect_id);
        let is_custom_mode = state.effect_id == 21 && plugin.keymap.is_some();
        let (show_speed, allow_colorful, allow_color) = if has_effects {
            if let Some(eff) = current_eff {
                (
                    eff.speed,
                    eff.colorful,
                    (plugin.manifest.capabilities.static_color && eff.color) || is_custom_mode,
                )
            } else {
                (true, true, plugin.manifest.capabilities.static_color)
            }
        } else {
            (false, false, plugin.manifest.capabilities.static_color)
        };
        let show_color_section = allow_color || allow_colorful;
        let colorful = state.colorful && allow_colorful;

        // Единая секция цвета: переключатель «Один / Colorful» + HSV-слайдеры + пользовательские пресеты
        if show_color_section {
            let pid_single = plugin_id.clone();
            let pid_rainbow = plugin_id.clone();

            let header = div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(c(theme::TEXT_SECONDARY))
                        .child(self.lang.color()),
                )
                .child(if allow_colorful {
                    div()
                        .flex()
                        .rounded(px(5.))
                        .border_1()
                        .border_color(c(theme::HAIRLINE_STRONG))
                        .overflow_hidden()
                        .child(
                            div()
                                .id("color-mode-single")
                                .px_2()
                                .py_0p5()
                                .bg(if !colorful {
                                    c(theme::TEXT_PRIMARY)
                                } else {
                                    c(theme::BG_INSPECTOR)
                                })
                                .text_xs()
                                .text_color(if !colorful {
                                    c(theme::BG_APP)
                                } else {
                                    c(theme::TEXT_MUTED)
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.manager.send(DeviceCommand::SetColorful {
                                        plugin_id: pid_single.clone(),
                                        enabled: false,
                                    });
                                    cx.notify();
                                }))
                                .child(self.lang.single()),
                        )
                        .child(
                            div()
                                .id("color-mode-colorful")
                                .px_2()
                                .py_0p5()
                                .border_l_1()
                                .border_color(c(theme::HAIRLINE))
                                .bg(if colorful {
                                    c(theme::TEXT_PRIMARY)
                                } else {
                                    c(theme::BG_INSPECTOR)
                                })
                                .text_xs()
                                .text_color(if colorful {
                                    c(theme::BG_APP)
                                } else {
                                    c(theme::TEXT_MUTED)
                                })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.sync_accent = false;
                                    this.last_applied_accent = None;
                                    this.save_config();
                                    this.manager.send(DeviceCommand::SetColorful {
                                        plugin_id: pid_rainbow.clone(),
                                        enabled: true,
                                    });
                                    cx.notify();
                                }))
                                .child("Colorful"),
                        )
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .text_color(c(theme::TEXT_PRIMARY))
                        .child(state.color.to_hex())
                        .into_any_element()
                });

            let mut section = div().flex().flex_col().gap_3().child(header);

            if colorful {
                section = section.child(
                    div()
                        .text_xs()
                        .text_color(c(theme::TEXT_MUTED))
                        .child(self.lang.auto_color_cycle()),
                );
            } else if allow_color {
                let hue_stops: Vec<gpui::Rgba> = (0..24)
                    .map(|i| c(Rgb::from_hsv(i as f32 * (360.0 / 23.0), 1.0, 1.0).to_u32()))
                    .collect();
                let sat_stops: Vec<gpui::Rgba> = (0..16)
                    .map(|i| c(Rgb::from_hsv(h, i as f32 / 15.0, v.max(0.25)).to_u32()))
                    .collect();
                let val_stops: Vec<gpui::Rgba> = (0..16)
                    .map(|i| c(Rgb::from_hsv(h, s, i as f32 / 15.0).to_u32()))
                    .collect();

                let hue_slider = self.render_slider(
                    "slider-hue",
                    &plugin_id,
                    DragSlider::Hue,
                    (h / 360.0).clamp(0.0, 1.0),
                    hue_stops,
                    c(theme::TEXT_PRIMARY),
                    cx,
                );
                let sat_slider = self.render_slider(
                    "slider-sat",
                    &plugin_id,
                    DragSlider::Saturation,
                    s.clamp(0.0, 1.0),
                    sat_stops,
                    c(theme::TEXT_PRIMARY),
                    cx,
                );
                let val_slider = self.render_slider(
                    "slider-val",
                    &plugin_id,
                    DragSlider::Value,
                    v.clamp(0.0, 1.0),
                    val_stops,
                    c(theme::TEXT_PRIMARY),
                    cx,
                );

                let mut swatches = div().flex().gap_1p5().flex_wrap().items_center();
                for (idx, &color) in COLOR_PRESETS.iter().enumerate() {
                    let selected = state.color == color;
                    let pid = plugin_id.clone();

                    swatches = swatches.child(
                        div()
                            .id(gpui::SharedString::from(format!("swatch-{idx}")))
                            .size(px(22.))
                            .rounded(px(5.))
                            .bg(c(color.to_u32()))
                            .border_1()
                            .border_color(if selected {
                                c(0xFFFFFF)
                            } else {
                                ca(0xFFFFFF, 35)
                            })
                            .cursor_pointer()
                            .hover(|st| st.border_color(c(0xFFFFFF)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.hsv_by_plugin.insert(pid.clone(), color.to_hsv());
                                this.remember_color(&pid, color);
                                this.manager.send(DeviceCommand::SetColor {
                                    plugin_id: pid.clone(),
                                    color,
                                });
                                cx.notify();
                            })),
                    );
                }

                for (idx, &color) in self.custom_presets.iter().enumerate() {
                    let selected = state.color == color;
                    let pid = plugin_id.clone();

                    swatches = swatches.child(
                        div()
                            .id(gpui::SharedString::from(format!("custom-swatch-{idx}")))
                            .size(px(22.))
                            .rounded(px(5.))
                            .bg(c(color.to_u32()))
                            .border_1()
                            .border_color(if selected {
                                c(0xFFFFFF)
                            } else {
                                ca(0xFFFFFF, 55)
                            })
                            .cursor_pointer()
                            .hover(|st| st.border_color(c(0xFFFFFF)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.hsv_by_plugin.insert(pid.clone(), color.to_hsv());
                                this.remember_color(&pid, color);
                                this.manager.send(DeviceCommand::SetColor {
                                    plugin_id: pid.clone(),
                                    color,
                                });
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, _, cx| {
                                    if idx < this.custom_presets.len() {
                                        this.custom_presets.remove(idx);
                                        this.save_config();
                                        cx.notify();
                                    }
                                }),
                            ),
                    );
                }

                let add_color = state.color;
                swatches = swatches.child(
                    div()
                        .id("add-custom-preset")
                        .size(px(22.))
                        .rounded(px(5.))
                        .bg(c(theme::BG_ELEVATED))
                        .border_1()
                        .border_color(c(theme::HAIRLINE_STRONG))
                        .hover(|st| st.border_color(c(theme::TEXT_PRIMARY)))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !COLOR_PRESETS.contains(&add_color)
                                && !this.custom_presets.contains(&add_color)
                            {
                                this.custom_presets.push(add_color);
                                this.save_config();
                                cx.notify();
                            }
                        }))
                        .child(icon("plus", 12.0, theme::TEXT_SECONDARY)),
                );

                section = section
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(render_row_header(
                                self.lang.hue(),
                                format!("{}°", h.round() as i32),
                            ))
                            .child(hue_slider),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(render_row_header(
                                self.lang.saturation(),
                                format!("{}%", (s * 100.0).round() as i32),
                            ))
                            .child(sat_slider),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(render_row_header(
                                self.lang.value(),
                                format!("{}%", (v * 100.0).round() as i32),
                            ))
                            .child(val_slider),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c(theme::TEXT_MUTED))
                                            .child(self.lang.presets_hint()),
                                    )
                                    .child(if self.hex_editing {
                                        div()
                                            .id("hex-input-active")
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(px(4.))
                                            .bg(c(theme::BG_ELEVATED))
                                            .border_1()
                                            .border_color(c(theme::TEXT_PRIMARY))
                                            .text_xs()
                                            .text_color(c(theme::TEXT_PRIMARY))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.commit_hex_edit(cx);
                                            }))
                                            .child(format!("#{}|", self.hex_input))
                                            .into_any_element()
                                    } else {
                                        let cur_color = state.color;
                                        div()
                                            .id("hex-input-btn")
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded(px(4.))
                                            .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                                            .text_xs()
                                            .text_color(c(theme::TEXT_SECONDARY))
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.start_hex_edit(cur_color, window, cx);
                                            }))
                                            .child(state.color.to_hex())
                                            .into_any_element()
                                    }),
                            )
                            .child(swatches),
                    );

                if is_custom_mode {
                    let pid_fill = plugin_id.clone();
                    let pid_clear = plugin_id.clone();
                    let brush = state.color;
                    section = section
                        .child(
                            div()
                                .text_xs()
                                .text_color(c(theme::TEXT_MUTED))
                                .child(self.lang.t("Click keys to paint (right-click to turn off)")),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    div()
                                        .id("per-key-fill")
                                        .flex_1()
                                        .py_1p5()
                                        .rounded(px(5.))
                                        .bg(c(theme::BG_ELEVATED))
                                        .border_1()
                                        .border_color(c(theme::HAIRLINE_STRONG))
                                        .hover(|s| s.bg(c(theme::BG_ELEVATED_HOVER)))
                                        .flex()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(c(theme::TEXT_PRIMARY))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.fill_all_keys(&pid_fill, brush, cx);
                                        }))
                                        .child(self.lang.t("Fill all")),
                                )
                                .child(
                                    div()
                                        .id("per-key-clear")
                                        .flex_1()
                                        .py_1p5()
                                        .rounded(px(5.))
                                        .bg(c(theme::BG_ELEVATED))
                                        .border_1()
                                        .border_color(c(theme::HAIRLINE_STRONG))
                                        .hover(|s| s.bg(c(theme::BG_ELEVATED_HOVER)))
                                        .flex()
                                        .justify_center()
                                        .text_xs()
                                        .text_color(c(theme::TEXT_SECONDARY))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.clear_all_keys(&pid_clear, cx);
                                        }))
                                        .child(self.lang.t("Clear")),
                                ),
                        );

                    let pid_save = plugin_id.clone();
                    let presets_list = self
                        .per_key_presets
                        .get(&plugin_id)
                        .cloned()
                        .unwrap_or_default();
                    let mut preset_row = div().flex().flex_wrap().gap_1p5();
                    for (idx, (name, _)) in presets_list.iter().enumerate() {
                        let pid_apply = plugin_id.clone();
                        let pid_rm = plugin_id.clone();
                        preset_row = preset_row.child(
                            div()
                                .id(gpui::SharedString::from(format!("pk-preset-{idx}")))
                                .px_2()
                                .py_1()
                                .rounded(px(5.))
                                .bg(c(theme::BG_ELEVATED))
                                .border_1()
                                .border_color(c(theme::HAIRLINE_STRONG))
                                .hover(|s| {
                                    s.bg(c(theme::BG_ELEVATED_HOVER))
                                        .text_color(c(theme::TEXT_PRIMARY))
                                })
                                .text_xs()
                                .text_color(c(theme::TEXT_SECONDARY))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.apply_per_key_preset(&pid_apply, idx, cx);
                                }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |this, _, _, cx| {
                                        this.remove_per_key_preset(&pid_rm, idx, cx);
                                    }),
                                )
                                .child(name.clone()),
                        );
                    }
                    preset_row = preset_row.child(
                        div()
                            .id("pk-preset-save")
                            .px_2()
                            .py_1()
                            .rounded(px(5.))
                            .bg(c(theme::BG_CHROME))
                            .border_1()
                            .border_dashed()
                            .border_color(c(theme::HAIRLINE_STRONG))
                            .hover(|s| s.border_color(c(theme::TEXT_PRIMARY)))
                            .text_xs()
                            .text_color(c(theme::TEXT_SECONDARY))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.save_per_key_preset(&pid_save, cx);
                            }))
                            .child(format!("+ {}", self.lang.t("Save preset"))),
                    );

                    section = section.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(theme::TEXT_MUTED))
                                    .child(self.lang.t("Saved presets")),
                            )
                            .child(preset_row),
                    );
                }
            }

            root = root.child(hairline()).child(section);
        }

        // Режимы подсветки — единая сегментная сетка в стиле переключателя «Один | Colorful»
        if has_effects {
            let mut mode_grid = div()
                .flex()
                .flex_col()
                .rounded_md()
                .overflow_hidden()
                .border_1()
                .border_color(c(theme::HAIRLINE_STRONG));

            const COLLAPSED_EFFECTS: usize = 6;
            let can_collapse = effects.len() > COLLAPSED_EFFECTS;
            let visible_effects = if can_collapse && !self.effects_expanded {
                &effects[..COLLAPSED_EFFECTS]
            } else {
                effects.as_slice()
            };
            let total_rows = visible_effects.chunks(2).count();
            for (row_idx, chunk) in visible_effects.chunks(2).enumerate() {
                let mut row = div().flex();
                if row_idx > 0 {
                    row = row.border_t_1().border_color(c(theme::HAIRLINE));
                }
                let is_first_row = row_idx == 0;
                let is_last_row = row_idx + 1 == total_rows && !can_collapse;
                for (col_idx, eff) in chunk.iter().enumerate() {
                    let eff_id = eff.id;
                    let active = state.effect_id == eff_id;
                    let pid = plugin_id.clone();

                    let mut cell = div()
                        .id(gpui::SharedString::from(format!("eff-{eff_id}")))
                        .flex_1()
                        .px_2p5()
                        .py_1p5()
                        .bg(if active {
                            c(theme::TEXT_PRIMARY)
                        } else {
                            c(theme::BG_INSPECTOR)
                        })
                        .hover(|st| {
                            if active {
                                st
                            } else {
                                st.bg(c(theme::BG_ELEVATED))
                                    .text_color(c(theme::TEXT_SECONDARY))
                            }
                        })
                        .flex()
                        .justify_center()
                        .text_xs()
                        .text_color(if active {
                            c(theme::BG_APP)
                        } else {
                            c(theme::TEXT_MUTED)
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.manager.send(DeviceCommand::SetEffect {
                                plugin_id: pid.clone(),
                                effect_id: eff_id,
                            });
                            cx.notify();
                        }))
                        .child(eff.display_name(self.lang).to_string());

                    if col_idx > 0 {
                        cell = cell.border_l_1().border_color(c(theme::HAIRLINE));
                    }
                    if is_first_row && col_idx == 0 {
                        cell = cell.rounded_tl(px(5.));
                    }
                    if is_first_row && col_idx == 1 {
                        cell = cell.rounded_tr(px(5.));
                    }
                    if is_last_row && col_idx == 0 {
                        cell = cell.rounded_bl(px(5.));
                    }
                    if is_last_row && col_idx == 1 {
                        cell = cell.rounded_br(px(5.));
                    }
                    row = row.child(cell);
                }
                if chunk.len() == 1 {
                    let mut filler = div()
                        .flex_1()
                        .border_l_1()
                        .border_color(c(theme::HAIRLINE))
                        .bg(c(theme::BG_INSPECTOR));
                    if is_first_row {
                        filler = filler.rounded_tr(px(5.));
                    }
                    if is_last_row {
                        filler = filler.rounded_br(px(5.));
                    }
                    row = row.child(filler);
                }
                mode_grid = mode_grid.child(row);
            }

            if can_collapse {
                let label = if self.effects_expanded {
                    self.lang.t("Show less").to_string()
                } else {
                    format!("{} ({})", self.lang.t("Show all"), effects.len())
                };
                mode_grid = mode_grid.child(
                    div()
                        .id("effects-toggle-expand")
                        .py_1p5()
                        .border_t_1()
                        .border_color(c(theme::HAIRLINE))
                        .rounded_bl(px(5.))
                        .rounded_br(px(5.))
                        .bg(c(theme::BG_CHROME))
                        .hover(|st| {
                            st.bg(c(theme::BG_ELEVATED))
                                .text_color(c(theme::TEXT_PRIMARY))
                        })
                        .flex()
                        .justify_center()
                        .text_xs()
                        .text_color(c(theme::TEXT_SECONDARY))
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.effects_expanded = !this.effects_expanded;
                            cx.notify();
                        }))
                        .child(label),
                );
            }

            let speed_max = plugin.manifest.capabilities.speed_max.unwrap_or(4);
            let speed_t = if speed_max > 0 {
                (state.speed.min(speed_max) as f32 / speed_max as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let speed_slider = self.render_slider(
                "slider-speed",
                &plugin_id,
                DragSlider::Speed,
                speed_t,
                (0..16)
                    .map(|i| {
                        if i as f32 / 15.0 <= speed_t {
                            c(theme::TEXT_PRIMARY)
                        } else {
                            c(theme::BG_TRACK)
                        }
                    })
                    .collect(),
                c(theme::TEXT_PRIMARY),
                cx,
            );

            root = root.child(hairline()).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(theme::TEXT_SECONDARY))
                            .child(self.lang.effect()),
                    )
                    .child(mode_grid)
                    .when(show_speed, |el| {
                        el.child(
                            div()
                                .pt_2()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .child(render_row_header(
                                    self.lang.speed(),
                                    format!("{} / {}", state.speed.min(speed_max), speed_max),
                                ))
                                .child(speed_slider),
                        )
                    }),
            );
        }

        if let Some(err) = &state.last_error {
            root = root.child(render_error(err));
        }

        root
    }

    fn render_sensor_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let plugin_id = plugin.manifest.id.clone();
        let mut root = div().flex().flex_col().gap_4();

        if plugin.manifest.capabilities.has_dpi() {
            let min = plugin.manifest.capabilities.dpi_min.unwrap_or(200);
            let max = plugin.manifest.capabilities.dpi_max.unwrap_or(8000);
            let t = if max > min {
                ((state.dpi.clamp(min, max) - min) as f32 / (max - min) as f32).clamp(0.0, 1.0)
            } else {
                0.5
            };

            let dpi_slider = self.render_slider(
                "slider-dpi",
                &plugin_id,
                DragSlider::Dpi,
                t,
                (0..16)
                    .map(|i| {
                        if i as f32 / 15.0 <= t {
                            c(theme::TEXT_PRIMARY)
                        } else {
                            c(theme::BG_TRACK)
                        }
                    })
                    .collect(),
                c(theme::TEXT_PRIMARY),
                cx,
            );

            let mut pills = div().flex().flex_wrap().gap_1p5();
            for &dpi in DPI_PRESETS {
                let active = state.dpi == dpi;
                let pid = plugin_id.clone();
                pills = pills.child(
                    div()
                        .id(gpui::SharedString::from(format!("dpi-{dpi}")))
                        .px_2p5()
                        .py_1()
                        .rounded(px(5.))
                        .bg(if active {
                            c(theme::TEXT_PRIMARY)
                        } else {
                            c(theme::BG_ELEVATED)
                        })
                        .hover(|s| {
                            if active {
                                s
                            } else {
                                s.bg(c(theme::BG_ELEVATED_HOVER))
                            }
                        })
                        .text_xs()
                        .text_color(if active {
                            c(theme::BG_APP)
                        } else {
                            c(theme::TEXT_SECONDARY)
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.manager.send(DeviceCommand::SetDpi {
                                plugin_id: pid.clone(),
                                dpi,
                            });
                            cx.notify();
                        }))
                        .child(format!("{dpi}")),
                );
            }

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(c(theme::TEXT_PRIMARY))
                                    .child(format!("{}", state.dpi)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(theme::TEXT_MUTED))
                                    .child("DPI"),
                            ),
                    )
                    .child(dpi_slider)
                    .child(pills),
            );
        }

        if !plugin.manifest.capabilities.polling_rates.is_empty() {
            let mut seg = div()
                .flex()
                .rounded_md()
                .border_1()
                .border_color(c(theme::HAIRLINE_STRONG))
                .overflow_hidden();

            for (i, &rate) in plugin.manifest.capabilities.polling_rates.iter().enumerate() {
                let active = state.polling_rate == rate;
                let pid = plugin_id.clone();

                let item = div()
                    .id(gpui::SharedString::from(format!("rate-{rate}")))
                    .flex_1()
                    .py_1p5()
                    .flex()
                    .justify_center()
                    .bg(if active {
                        c(theme::BG_ELEVATED_HOVER)
                    } else {
                        c(theme::BG_INSPECTOR)
                    })
                    .hover(|s| s.bg(c(theme::BG_ELEVATED)))
                    .when(i > 0, |el| el.border_l_1().border_color(c(theme::HAIRLINE)))
                    .text_xs()
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(if active {
                        c(theme::TEXT_PRIMARY)
                    } else {
                        c(theme::TEXT_MUTED)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.manager.send(DeviceCommand::SetPollingRate {
                            plugin_id: pid.clone(),
                            rate,
                        });
                        cx.notify();
                    }))
                    .child(format!("{rate}"));

                seg = seg.child(item);
            }

            root = root.child(hairline()).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(render_row_header(self.lang.polling_rate(), "Hz".into()))
                    .child(seg),
            );
        }

        if let Some(err) = &state.last_error {
            root = root.child(render_error(err));
        }

        root
    }

    fn render_guide_inspector(&self, plugin: &LoadedPlugin) -> impl IntoElement {
        let mut root = div().flex().flex_col().gap_5();

        if !plugin.manifest.shortcuts.is_empty() {
            let mut list = div().flex().flex_col();
            for sc in &plugin.manifest.shortcuts {
                list = list.child(
                    div()
                        .flex()
                        .justify_between()
                        .items_center()
                        .gap_3()
                        .py_1p5()
                        .border_b_1()
                        .border_color(c(theme::HAIRLINE))
                        .child(
                            div()
                                .px_1p5()
                                .py_0p5()
                                .rounded(px(4.))
                                .bg(c(theme::BG_ELEVATED))
                                .border_1()
                                .border_color(c(theme::HAIRLINE_STRONG))
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(c(theme::TEXT_PRIMARY))
                                .flex_none()
                                .child(sc.keys.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(c(theme::TEXT_SECONDARY))
                                .child(sc.action.clone()),
                        ),
                );
            }

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(theme::TEXT_SECONDARY))
                            .child(self.lang.shortcuts()),
                    )
                    .child(list),
            );
        }

        if !plugin.manifest.guide.is_empty() {
            let mut sections = div().flex().flex_col().gap_3();
            for g in &plugin.manifest.guide {
                sections = sections.child(
                    div()
                        .p_3()
                        .rounded_lg()
                        .bg(c(theme::BG_ELEVATED))
                        .border_1()
                        .border_color(c(theme::HAIRLINE))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(c(theme::TEXT_PRIMARY))
                                .child(g.title.clone()),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(c(theme::TEXT_SECONDARY))
                                .child(g.text.clone()),
                        ),
                );
            }

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(theme::TEXT_SECONDARY))
                            .child(self.lang.connection()),
                    )
                    .child(sections),
            );
        }

        root
    }

    fn render_device_settings_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let plugin_id = plugin.manifest.id.clone();
        let caps = &plugin.manifest.capabilities;
        let mut root = div().flex().flex_col().gap_5();

        if caps.static_color {
            root = root.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(c(theme::TEXT_SECONDARY))
                                    .child(self.lang.t("Sync with system accent")),
                            )
                            .when_some(
                                self.last_applied_accent
                                    .or_else(crate::accent::system_accent),
                                |el, rgb| {
                                    el.child(
                                        div()
                                            .size(px(11.))
                                            .rounded_full()
                                            .bg(c(rgb.to_u32()))
                                            .border_1()
                                            .border_color(ca(0xFFFFFF, 70)),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .rounded(px(5.))
                            .border_1()
                            .border_color(c(theme::HAIRLINE_STRONG))
                            .overflow_hidden()
                            .child(
                                div()
                                    .id("accent-off")
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_l(px(4.))
                                    .bg(if !self.sync_accent {
                                        c(theme::TEXT_PRIMARY)
                                    } else {
                                        c(theme::BG_INSPECTOR)
                                    })
                                    .text_xs()
                                    .text_color(if !self.sync_accent {
                                        c(theme::BG_APP)
                                    } else {
                                        c(theme::TEXT_MUTED)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_sync_accent(false, cx);
                                    }))
                                    .child(self.lang.t("Off")),
                            )
                            .child(
                                div()
                                    .id("accent-on")
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_r(px(4.))
                                    .border_l_1()
                                    .border_color(c(theme::HAIRLINE))
                                    .bg(if self.sync_accent {
                                        c(theme::TEXT_PRIMARY)
                                    } else {
                                        c(theme::BG_INSPECTOR)
                                    })
                                    .text_xs()
                                    .text_color(if self.sync_accent {
                                        c(theme::BG_APP)
                                    } else {
                                        c(theme::TEXT_MUTED)
                                    })
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_sync_accent(true, cx);
                                    }))
                                    .child(self.lang.t("On")),
                            ),
                    ),
            );
        }

        if !caps.sleep_options.is_empty() {
            let mut grid = div()
                .flex()
                .flex_col()
                .rounded_md()
                .overflow_hidden()
                .border_1()
                .border_color(c(theme::HAIRLINE_STRONG));

            let total_rows = caps.sleep_options.chunks(3).count();
            for (row_idx, chunk) in caps.sleep_options.chunks(3).enumerate() {
                let mut row = div().flex();
                if row_idx > 0 {
                    row = row.border_t_1().border_color(c(theme::HAIRLINE));
                }
                let is_first = row_idx == 0;
                let is_last = row_idx + 1 == total_rows;
                for (col_idx, &secs) in chunk.iter().enumerate() {
                    let hw = (secs / 30).min(255) as u8;
                    let active = state.sleep_hw == Some(hw);
                    let pid = plugin_id.clone();
                    let label = if secs == 0 {
                        self.lang.t("Off").to_string()
                    } else if secs % 60 == 0 {
                        format!("{} {}", secs / 60, self.lang.t("min"))
                    } else {
                        format!("{:.1} {}", secs as f32 / 60.0, self.lang.t("min"))
                    };

                    let mut cell = div()
                        .id(gpui::SharedString::from(format!("sleep-{secs}")))
                        .flex_1()
                        .py_1p5()
                        .bg(if active {
                            c(theme::TEXT_PRIMARY)
                        } else {
                            c(theme::BG_INSPECTOR)
                        })
                        .hover(|st| {
                            if active {
                                st
                            } else {
                                st.bg(c(theme::BG_ELEVATED))
                                    .text_color(c(theme::TEXT_SECONDARY))
                            }
                        })
                        .flex()
                        .justify_center()
                        .text_xs()
                        .text_color(if active {
                            c(theme::BG_APP)
                        } else {
                            c(theme::TEXT_MUTED)
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.manager.send(DeviceCommand::SetSleep {
                                plugin_id: pid.clone(),
                                hw_value: hw,
                            });
                            cx.notify();
                        }))
                        .child(label);

                    if col_idx > 0 {
                        cell = cell.border_l_1().border_color(c(theme::HAIRLINE));
                    }
                    if is_first && col_idx == 0 {
                        cell = cell.rounded_tl(px(5.));
                    }
                    if is_first && col_idx + 1 == chunk.len() && chunk.len() == 3 {
                        cell = cell.rounded_tr(px(5.));
                    }
                    if is_last && col_idx == 0 {
                        cell = cell.rounded_bl(px(5.));
                    }
                    if is_last && col_idx + 1 == chunk.len() && chunk.len() == 3 {
                        cell = cell.rounded_br(px(5.));
                    }
                    row = row.child(cell);
                }
                grid = grid.child(row);
            }

            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(theme::TEXT_SECONDARY))
                            .child(self.lang.t("Sleep timeout")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(c(theme::TEXT_MUTED))
                            .child(self.lang.t("Applies to wireless mode (2.4 GHz / Bluetooth)")),
                    )
                    .child(grid),
            );
        }

        if caps.reset_device {
            let pid = plugin_id.clone();
            root = root.child(hairline()).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(theme::TEXT_SECONDARY))
                            .child(self.lang.t("Factory reset")),
                    )
                    .child(
                        div()
                            .id("device-reset-btn")
                            .py_1p5()
                            .rounded_md()
                            .bg(c(theme::BG_ELEVATED))
                            .border_1()
                            .border_color(c(theme::HAIRLINE_STRONG))
                            .hover(|s| s.bg(c(0xC42B1C)).text_color(c(0xFFFFFF)))
                            .flex()
                            .justify_center()
                            .text_xs()
                            .text_color(c(theme::TEXT_SECONDARY))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.manager.send(DeviceCommand::ResetDevice {
                                    plugin_id: pid.clone(),
                                });
                                cx.notify();
                            }))
                            .child(self.lang.t("Reset")),
                    ),
            );
        }

        if let Some(err) = &state.last_error {
            root = root.child(render_error(err));
        }

        root
    }

    fn render_info_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
    ) -> impl IntoElement {
        let pids = plugin
            .manifest
            .product_ids
            .iter()
            .map(|p| format!("0x{p:04X}"))
            .collect::<Vec<_>>()
            .join(", ");

        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(render_kv("ID", &plugin.manifest.id))
            .child(render_kv(
                self.lang.kind(),
                plugin.manifest.kind.label_for(self.lang),
            ))
            .child(render_kv(
                "VID",
                &format!("0x{:04X}", plugin.manifest.vendor_id),
            ))
            .child(render_kv("PID", &pids))
            .child(render_kv(
                self.lang.connection(),
                if state.connected {
                    state.connection_mode.label()
                } else {
                    self.lang.offline()
                },
            ))
    }

    #[allow(clippy::too_many_arguments)]
    fn render_slider(
        &self,
        id: &'static str,
        plugin_id: &str,
        slider: DragSlider,
        value_01: f32,
        stops: Vec<gpui::Rgba>,
        thumb_border: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let slot = self.slider_bounds.slot(slider);
        let pid = plugin_id.to_string();
        let clamped = value_01.clamp(0.0, 1.0);
        let track_width = INSPECTOR_WIDTH - INSPECTOR_PAD_X * 2.0;
        let thumb_size = 12.0;
        let thumb_x = (track_width - thumb_size) * clamped;

        let mut bar = div().w_full().h(px(4.)).rounded_full().overflow_hidden().flex();
        for stop in stops {
            bar = bar.child(div().flex_1().h_full().bg(stop));
        }

        div()
            .id(id)
            .relative()
            .w_full()
            .h(px(22.))
            .flex()
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    this.start_drag(pid.clone(), slider, ev, cx);
                }),
            )
            .child(
                canvas(
                    move |bounds, _, _| {
                        slot.set(bounds);
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .child(bar)
            .child(
                div()
                    .absolute()
                    .left(px(thumb_x))
                    .size(px(thumb_size))
                    .rounded_full()
                    .bg(c(0xFFFFFF))
                    .border_1()
                    .border_color(thumb_border)
                    .shadow_sm(),
            )
    }
    fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ease = 1.0 - (1.0 - self.tab_anim).powi(4);
        let config_path = config_dir()
            .map(|d| d.join("config.toml").display().to_string())
            .unwrap_or_else(|| "config.toml".into());
        let plugins_path = self.plugins_dir.display().to_string();

        let lang_toggle = div()
            .flex()
            .rounded(px(5.))
            .border_1()
            .border_color(c(theme::HAIRLINE_STRONG))
            .overflow_hidden()
            .child(
                div()
                    .id("lang-en")
                    .px_3()
                    .py_1()
                    .rounded_l(px(4.))
                    .bg(if self.lang == Lang::En {
                        c(theme::TEXT_PRIMARY)
                    } else {
                        c(theme::BG_INSPECTOR)
                    })
                    .text_xs()
                    .text_color(if self.lang == Lang::En {
                        c(theme::BG_APP)
                    } else {
                        c(theme::TEXT_MUTED)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.set_lang(Lang::En, cx)))
                    .child("English"),
            )
            .child(
                div()
                    .id("lang-ru")
                    .px_3()
                    .py_1()
                    .rounded_r(px(4.))
                    .border_l_1()
                    .border_color(c(theme::HAIRLINE))
                    .bg(if self.lang == Lang::Ru {
                        c(theme::TEXT_PRIMARY)
                    } else {
                        c(theme::BG_INSPECTOR)
                    })
                    .text_xs()
                    .text_color(if self.lang == Lang::Ru {
                        c(theme::BG_APP)
                    } else {
                        c(theme::TEXT_MUTED)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.set_lang(Lang::Ru, cx)))
                    .child("Русский"),
            );

        let autostart_on = self.autostart_enabled;
        let autostart_toggle = div()
            .flex()
            .rounded(px(5.))
            .border_1()
            .border_color(c(theme::HAIRLINE_STRONG))
            .overflow_hidden()
            .child(
                div()
                    .id("autostart-off")
                    .px_3()
                    .py_1()
                    .rounded_l(px(4.))
                    .bg(if !autostart_on {
                        c(theme::TEXT_PRIMARY)
                    } else {
                        c(theme::BG_INSPECTOR)
                    })
                    .text_xs()
                    .text_color(if !autostart_on {
                        c(theme::BG_APP)
                    } else {
                        c(theme::TEXT_MUTED)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.set_autostart(false, cx)))
                    .child(self.lang.t("Off")),
            )
            .child(
                div()
                    .id("autostart-on")
                    .px_3()
                    .py_1()
                    .rounded_r(px(4.))
                    .border_l_1()
                    .border_color(c(theme::HAIRLINE))
                    .bg(if autostart_on {
                        c(theme::TEXT_PRIMARY)
                    } else {
                        c(theme::BG_INSPECTOR)
                    })
                    .text_xs()
                    .text_color(if autostart_on {
                        c(theme::BG_APP)
                    } else {
                        c(theme::TEXT_MUTED)
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.set_autostart(true, cx)))
                    .child(self.lang.t("On")),
            );

        let slide_y = (1.0 - ease) * 10.0;
        div()
            .flex_1()
            .opacity(ease)
            .px_10()
            .pt(px(32.0 + slide_y))
            .pb_10()
            .flex()
            .flex_col()
            .items_start()
            .justify_start()
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(theme::TEXT_PRIMARY))
                            .child(self.lang.t("Settings")),
                    )
                    .child(
                        div()
                            .w_full()
                            .rounded_lg()
                            .bg(c(theme::BG_INSPECTOR))
                            .border_1()
                            .border_color(c(theme::HAIRLINE))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .p_4()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(c(theme::TEXT_PRIMARY))
                                            .child(self.lang.t("Language")),
                                    )
                                    .child(lang_toggle),
                            )
                            .child(hairline())
                            .child(
                                div()
                                    .p_4()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(c(theme::TEXT_PRIMARY))
                                            .child(self.lang.t("Launch at startup")),
                                    )
                                    .child(autostart_toggle),
                            )
                            .child(hairline())
                            .child(
                                div()
                                    .p_4()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_4()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(c(theme::TEXT_PRIMARY))
                                                    .child(self.lang.t("Plugins folder")),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(c(theme::TEXT_MUTED))
                                                    .child(plugins_path),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("settings-open-plugins")
                                            .px_3()
                                            .py_1p5()
                                            .rounded_md()
                                            .bg(c(theme::BG_ELEVATED))
                                            .border_1()
                                            .border_color(c(theme::HAIRLINE_STRONG))
                                            .hover(|s| s.bg(c(theme::BG_ELEVATED_HOVER)))
                                            .text_xs()
                                            .text_color(c(theme::TEXT_PRIMARY))
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, _| {
                                                this.open_plugins_folder();
                                            }))
                                            .child(self.lang.t("Open folder")),
                                    ),
                            )
                            .child(hairline())
                            .child(
                                div()
                                    .p_4()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(c(theme::TEXT_PRIMARY))
                                            .child(self.lang.t("Config file")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c(theme::TEXT_MUTED))
                                            .child(config_path),
                                    ),
                            ),
                    ),
            )
    }
}

impl Render for KromaApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.screen.clone() {
            Screen::Home => self.render_home(cx).into_any_element(),
            Screen::Device { plugin_id, tab } => {
                self.render_device(&plugin_id, tab, cx).into_any_element()
            }
            Screen::Settings => self.render_settings(cx).into_any_element(),
        };

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                this.handle_key_down(ev, cx);
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(c(theme::BG_APP))
            .text_color(c(theme::TEXT_PRIMARY))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| {
                this.handle_drag_move(ev, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.paint_drag = None;
                    this.finish_drag(cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, _, _, _| {
                    this.paint_drag = None;
                }),
            )
            .child(self.render_topbar(cx))
            .child(body)
    }
}

fn pick_plugin_file() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let script = r#"Add-Type -AssemblyName System.Windows.Forms
$d = New-Object System.Windows.Forms.OpenFileDialog
$d.Title = 'Select kroma plugin'
$d.Filter = 'Kroma plugin (*.kroma;*.zip)|*.kroma;*.zip|All files (*.*)|*.*'
if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::Out.Write($d.FileName) }"#;
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (!s.is_empty()).then(|| PathBuf::from(s));
    }
    #[cfg(target_os = "linux")]
    {
        let out = std::process::Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Select kroma plugin",
                "--file-filter=Kroma plugin | *.kroma *.zip",
            ])
            .output()
            .or_else(|_| {
                std::process::Command::new("kdialog")
                    .args(["--getopenfilename", ".", "*.kroma *.zip"])
                    .output()
            })
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (!s.is_empty()).then(|| PathBuf::from(s));
    }
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("osascript")
            .args([
                "-e",
                r#"POSIX path of (choose file with prompt "Select kroma plugin" of type {"kroma","zip"})"#,
            ])
            .output()
            .ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (!s.is_empty()).then(|| PathBuf::from(s));
    }
}

fn resolve_plugins_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join("plugins");
            if candidate.is_dir() {
                return candidate;
            }
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("plugins")
}

fn scan_plugins_snapshot(dir: &std::path::Path) -> Vec<(String, u64)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().ok();
        let stamp = meta
            .and_then(|m| {
                m.modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .or_else(|| Some(m.len()))
            })
            .unwrap_or(0);
        items.push((name, stamp));
    }
    items.sort();
    items
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct KeyPresetConfig {
    name: String,
    colors: BTreeMap<String, String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct AppConfig {
    #[serde(default)]
    lang: Option<Lang>,
    #[serde(default)]
    sync_accent: bool,
    #[serde(default)]
    custom_presets: Vec<String>,
    #[serde(default)]
    last_colors: BTreeMap<String, String>,
    #[serde(default)]
    per_key_colors: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    per_key_presets: BTreeMap<String, Vec<KeyPresetConfig>>,
}

fn parse_hex_rgb(raw: &str) -> Option<Rgb> {
    let hex = raw.trim().trim_start_matches('#');
    if hex.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
    Some(Rgb::new(r, g, b))
}

type LoadedAppConfig = (
    Vec<Rgb>,
    HashMap<String, Rgb>,
    HashMap<String, BTreeMap<u8, Rgb>>,
    HashMap<String, Vec<(String, BTreeMap<u8, Rgb>)>>,
    Lang,
    bool,
);

fn load_app_config() -> LoadedAppConfig {
    let sys_lang = crate::i18n::detect_system_lang();
    let Some(dir) = config_dir() else {
        return (
            Vec::new(),
            HashMap::new(),
            HashMap::new(),
            HashMap::new(),
            sys_lang,
            false,
        );
    };
    let toml_path = dir.join("config.toml");
    if let Ok(content) = std::fs::read_to_string(&toml_path) {
        if let Ok(cfg) = toml::from_str::<AppConfig>(&content) {
            let presets = cfg
                .custom_presets
                .iter()
                .filter_map(|s| parse_hex_rgb(s))
                .collect();
            let colors = cfg
                .last_colors
                .iter()
                .filter_map(|(id, s)| Some((id.clone(), parse_hex_rgb(s)?)))
                .collect();
            let mut per_key = HashMap::new();
            for (pid, table) in cfg.per_key_colors {
                let mut m = BTreeMap::new();
                for (k, v) in table {
                    if let (Ok(led), Some(rgb)) = (k.parse::<u8>(), parse_hex_rgb(&v)) {
                        m.insert(led, rgb);
                    }
                }
                per_key.insert(pid, m);
            }
            let mut pk_presets = HashMap::new();
            for (pid, list) in cfg.per_key_presets {
                let mut out_list = Vec::new();
                for item in list {
                    let mut m = BTreeMap::new();
                    for (k, v) in item.colors {
                        if let (Ok(led), Some(rgb)) = (k.parse::<u8>(), parse_hex_rgb(&v)) {
                            m.insert(led, rgb);
                        }
                    }
                    out_list.push((item.name, m));
                }
                pk_presets.insert(pid, out_list);
            }
            return (
                presets,
                colors,
                per_key,
                pk_presets,
                cfg.lang.unwrap_or(sys_lang),
                cfg.sync_accent,
            );
        }
    }

    // Одноразовая миграция со старых .txt-файлов, если они остались
    let mut presets = Vec::new();
    let mut colors = HashMap::new();
    let per_key = HashMap::new();
    let pk_presets = HashMap::new();
    if let Ok(content) = std::fs::read_to_string(dir.join("custom_colors.txt")) {
        presets = content.lines().filter_map(parse_hex_rgb).collect();
    }
    if let Ok(content) = std::fs::read_to_string(dir.join("last_colors.txt")) {
        for line in content.lines() {
            if let Some((id, raw)) = line.split_once('=') {
                if let Some(rgb) = parse_hex_rgb(raw) {
                    colors.insert(id.trim().to_string(), rgb);
                }
            }
        }
    }
    if !presets.is_empty() || !colors.is_empty() {
        save_app_config(&presets, &colors, &per_key, &pk_presets, sys_lang, false);
    }
    (presets, colors, per_key, pk_presets, sys_lang, false)
}

fn save_app_config(
    presets: &[Rgb],
    colors: &HashMap<String, Rgb>,
    per_key_colors: &HashMap<String, BTreeMap<u8, Rgb>>,
    per_key_presets: &HashMap<String, Vec<(String, BTreeMap<u8, Rgb>)>>,
    lang: Lang,
    sync_accent: bool,
) {
    let Some(dir) = config_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let mut pk_serialized = BTreeMap::new();
    for (pid, map) in per_key_colors {
        if map.is_empty() {
            continue;
        }
        let mut inner = BTreeMap::new();
        for (&led, &rgb) in map {
            inner.insert(led.to_string(), rgb.to_hex());
        }
        pk_serialized.insert(pid.clone(), inner);
    }
    let mut pk_presets_serialized = BTreeMap::new();
    for (pid, list) in per_key_presets {
        if list.is_empty() {
            continue;
        }
        let items: Vec<KeyPresetConfig> = list
            .iter()
            .map(|(name, map)| KeyPresetConfig {
                name: name.clone(),
                colors: map
                    .iter()
                    .map(|(&led, &rgb)| (led.to_string(), rgb.to_hex()))
                    .collect(),
            })
            .collect();
        pk_presets_serialized.insert(pid.clone(), items);
    }
    let cfg = AppConfig {
        lang: Some(lang),
        sync_accent,
        custom_presets: presets.iter().map(|c| c.to_hex()).collect(),
        last_colors: colors
            .iter()
            .map(|(id, c)| (id.clone(), c.to_hex()))
            .collect(),
        per_key_colors: pk_serialized,
        per_key_presets: pk_presets_serialized,
    };
    if let Ok(text) = toml::to_string_pretty(&cfg) {
        let _ = std::fs::write(dir.join("config.toml"), text);
    }
}

fn config_dir() -> Option<PathBuf> {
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

fn hairline() -> impl IntoElement {
    div().w_full().h(px(1.)).bg(c(theme::HAIRLINE))
}

fn render_row_header(label: &str, value: String) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .items_center()
        .child(
            div()
                .text_xs()
                .text_color(c(theme::TEXT_SECONDARY))
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(c(theme::TEXT_PRIMARY))
                .child(value),
        )
}

fn render_error(msg: &str) -> impl IntoElement {
    div()
        .pt_3()
        .border_t_1()
        .border_color(ca(theme::STATUS_ERROR, 70))
        .text_xs()
        .text_color(c(theme::STATUS_ERROR))
        .child(msg.to_string())
}

fn icon(name: &'static str, size: f32, color: u32) -> impl IntoElement {
    svg()
        .path(format!("icons/{name}.svg"))
        .size(px(size))
        .text_color(c(color))
        .flex_none()
}


fn render_battery_inline(percent: u8, charging: bool) -> impl IntoElement {
    let icon_name = if charging {
        "battery-charging"
    } else if percent <= 20 {
        "battery-low"
    } else if percent <= 60 {
        "battery-medium"
    } else {
        "battery-full"
    };
    let color = if charging {
        theme::TEXT_PRIMARY
    } else if percent <= 20 {
        theme::STATUS_ERROR
    } else {
        theme::TEXT_SECONDARY
    };

    div()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(c(color))
        .child(icon(icon_name, 13.0, color))
        .child(format!("{percent}%"))
}

fn render_kv(key: &str, value: &str) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .items_center()
        .py_1()
        .border_b_1()
        .border_color(c(theme::HAIRLINE))
        .child(
            div()
                .text_xs()
                .text_color(c(theme::TEXT_MUTED))
                .child(key.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(c(theme::TEXT_PRIMARY))
                .child(value.to_string()),
        )
}

fn render_device_preview(
    plugin: &LoadedPlugin,
    color: Rgb,
    brightness: u8,
    max_brightness: u8,
    effect_id: u8,
    colorful: bool,
    phase: f32,
    large: bool,
    custom_colors: Option<&BTreeMap<u8, Rgb>>,
    glow_cache: &mut GlowCache,
) -> impl IntoElement {
    let img_path: PathBuf = plugin.base_image_path();
    if img_path.exists() {
        // Точное соотношение сторон aula_f75_mask.png: 1536x640 (2.40).
        // Подложка и заливка подсветки спрятаны строго внутрь рамки корпуса, чтобы не вылезали сверху.
        let (w, h, inset_x, inset_y, radius) = if large {
            (720., 300., 24., 18., 16.)
        } else {
            (384., 160., 13., 10., 10.)
        };

        let is_spatial = !plugin.manifest.effects.is_empty()
            && effect_id != 0
            && !(effect_id == 1 && !colorful);

        let base_color = boost_for_preview(color);
        let fill_alpha = if effect_id == 0 && !plugin.manifest.effects.is_empty() {
            0
        } else {
            (backlight_opacity(brightness, max_brightness) * 255.0).round() as u8
        };
        let glow_op = if effect_id == 0 && !plugin.manifest.effects.is_empty() {
            0.0
        } else {
            glow_opacity(brightness, max_brightness)
        };

        let mut stack = div()
            .relative()
            .w(px(w))
            .h(px(h))
            .child(
                div()
                    .absolute()
                    .top(px(inset_y))
                    .bottom(px(inset_y))
                    .left(px(inset_x))
                    .right(px(inset_x))
                    .rounded(px(radius))
                    .bg(c(0x2B2D33)),
            );

        let mut per_key_glow_colors: Option<Vec<(Rgb, u8)>> = None;

        if is_spatial {
            if let Some(keymap) = &plugin.keymap {
                // Плавный zero-allocation per-key рендер строго по реальным координатам из keymap.toml
                let sx = w / keymap.ref_width;
                let sy = h / keymap.ref_height;
                let base_alpha = backlight_opacity(brightness, max_brightness);

                // Порядок клавиш «змейкой» (ряд 0 L->R, ряд 1 R->L, ...)
                let mut order: Vec<usize> = (0..keymap.keys.len()).collect();
                order.sort_by(|&a, &b| {
                    let ka = &keymap.keys[a];
                    let kb = &keymap.keys[b];
                    ka.row.cmp(&kb.row).then_with(|| {
                        if ka.row % 2 == 0 {
                            ka.x1.total_cmp(&kb.x1)
                        } else {
                            kb.x1.total_cmp(&ka.x1)
                        }
                    })
                });
                let total = (order.len().saturating_sub(1)).max(1) as f32;

                let mut key_colors = vec![(color, 0u8); keymap.keys.len()];
                let mut key_layer = div().absolute().top_0().left_0().w(px(w)).h(px(h));
                for (snake_idx, &k_idx) in order.iter().enumerate() {
                    let k = &keymap.keys[k_idx];
                    let nx = ((k.x1 + k.x2) * 0.5 / keymap.ref_width).clamp(0.0, 1.0);
                    let ny = ((k.y1 + k.y2) * 0.5 / keymap.ref_height).clamp(0.0, 1.0);
                    let snake_pos = snake_idx as f32 / total;

                    let (col, intensity) = if effect_id == 21 {
                        if let Some(rgb) = custom_colors.and_then(|m| m.get(&k.led).copied()) {
                            (rgb, 1.0)
                        } else {
                            (Rgb::new(0, 0, 0), 0.0)
                        }
                    } else {
                        sample_key_effect(
                            effect_id,
                            colorful,
                            color,
                            k.id,
                            nx,
                            ny,
                            snake_pos,
                            phase,
                        )
                    };
                    let a = (intensity.clamp(0.0, 1.0) * base_alpha * 255.0).round() as u8;
                    key_colors[k_idx] = (col, (intensity.clamp(0.0, 1.0) * 255.0).round() as u8);
                    if a < 4 {
                        continue;
                    }
                    let boosted = boost_for_preview(col);
                    // Полная высота клавиши без обрезки, аккуратный pad и умеренное размытие —
                    // чтобы у каждой клавиши был ровно свой цвет без перетекания градиента на соседние.
                    let pad = if large { 1.2 } else { 0.6 };
                    let blur = if large { 4.5 } else { 2.5 };
                    let kw = (k.x2 - k.x1) * sx;
                    let kh = (k.y2 - k.y1) * sy;
                    let halo_color: gpui::Hsla = ca(boosted.to_u32(), a).into();
                    key_layer = key_layer.child(
                        div()
                            .absolute()
                            .left(px(k.x1 * sx - pad))
                            .top(px(k.y1 * sy - pad))
                            .w(px(kw + pad * 2.0))
                            .h(px(kh + pad * 2.0))
                            .bg(ca(boosted.to_u32(), a))
                            .shadow(vec![gpui::BoxShadow {
                                color: halo_color,
                                offset: gpui::point(px(0.), px(0.)),
                                blur_radius: px(blur),
                                spread_radius: px(0.),
                                inset: false,
                            }]),
                    );
                }
                stack = stack.child(key_layer);
                per_key_glow_colors = Some(key_colors);
            }
        } else {
            stack = stack.child(
                div()
                    .absolute()
                    .top(px(inset_y))
                    .bottom(px(inset_y))
                    .left(px(inset_x))
                    .right(px(inset_x))
                    .rounded(px(radius))
                    .bg(ca(base_color.to_u32(), fill_alpha)),
            );
        }

        stack = stack.child(
            img(img_path)
                .absolute()
                .top_0()
                .left_0()
                .w(px(w))
                .h(px(h)),
        );

        // Всегда используем оригинальную маску aula_f75_glow.png поверх клавиатуры:
        // для анимаций — попиксельно красим только активные клавиши в их собственный цвет!
        if glow_op > 0.001 {
            if let Some(glow_path) = plugin.glow_map_path() {
                if glow_path.exists() {
                    let rendered = if let (Some(key_colors), Some(keymap)) =
                        (per_key_glow_colors.as_ref(), plugin.keymap.as_ref())
                    {
                        // Квантуем обновление маски до ~20 fps; для Custom (21) хешируем цвета всех клавиш,
                        // чтобы превью обновлялось мгновенно и не оставляло старый glow на пустых клавишах
                        let mut bucket = ((phase * 20.0).floor() as u64)
                            ^ ((effect_id as u64) << 40)
                            ^ ((brightness as u64) << 48)
                            ^ ((colorful as u64) << 56)
                            ^ ((color.to_u32() as u64) << 16);
                        if effect_id == 21 {
                            let mut h: u64 = 0xcbf29ce484222325;
                            for &(col, a) in key_colors.iter() {
                                let v = ((col.to_u32() as u64) << 8) | (a as u64);
                                h ^= v;
                                h = h.wrapping_mul(0x100000001b3);
                            }
                            bucket = h ^ ((brightness as u64) << 48);
                        }
                        glow_cache.get_or_render_per_key(
                            &plugin.manifest.id,
                            &glow_path,
                            keymap,
                            key_colors,
                            glow_op,
                            bucket,
                        )
                    } else {
                        glow_cache.get_or_render(&plugin.manifest.id, &glow_path, color, glow_op)
                    };
                    if let Some(glow_img) = rendered {
                        stack = stack.child(
                            img(glow_img)
                                .absolute()
                                .top_0()
                                .left_0()
                                .w(px(w))
                                .h(px(h)),
                        );
                    }
                }
            }
        }

        return stack.into_any_element();
    }

    if plugin.manifest.kind == DeviceKind::Mouse {
        let scale = if large { 1.65 } else { 0.80 };
        let body_w = px(112. * scale);
        let body_h = px(190. * scale);
        let base_norm = if max_brightness > 0 {
            (brightness as f32 / max_brightness as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (eff_color, eff_norm) = match effect_id {
            0 => (color, 0.0),
            2 => {
                // Плавное дыхание по синусоиде
                let wave = ((phase * 2.4).sin() + 1.0) * 0.5;
                (color, base_norm * (0.12 + 0.88 * wave.powf(1.6)))
            }
            3 => {
                // Плавный цикл цветов по спектру HSV
                let hue = (phase * 95.0) % 360.0;
                (Rgb::from_hsv(hue, 0.95, 1.0), base_norm)
            }
            _ => (color, base_norm),
        };
        let glow_hex = boost_for_preview(eff_color).to_u32();
        let border_alpha = (255.0 * eff_norm).round() as u8;
        let fill_alpha = (115.0 * eff_norm).round() as u8;
        let halo_alpha = (95.0 * eff_norm).round() as u8;
        let logo_halo_alpha = (145.0 * eff_norm).round() as u8;

        return div()
            .w(body_w)
            .h(body_h)
            .rounded_full()
            .bg(c(0x16161A))
            .border_2()
            .border_color(if border_alpha > 10 {
                ca(glow_hex, border_alpha)
            } else {
                c(theme::HAIRLINE_STRONG)
            })
            .when(halo_alpha > 6, |el| {
                el.shadow(vec![gpui::BoxShadow {
                    color: ca(glow_hex, halo_alpha).into(),
                    offset: gpui::point(px(0.), px(0.)),
                    blur_radius: px(22. * scale),
                    spread_radius: px(0.),
                    inset: false,
                }])
            })
            .flex()
            .flex_col()
            .items_center()
            .pt(px(28. * scale))
            .gap(px(42. * scale))
            .child(
                div()
                    .w(px(12. * scale))
                    .h(px(30. * scale))
                    .rounded_full()
                    .bg(c(0x0B0B0D))
                    .border_1()
                    .border_color(c(theme::HAIRLINE_STRONG)),
            )
            .child(
                div()
                    .w(px(40. * scale))
                    .h(px(40. * scale))
                    .rounded_full()
                    .bg(ca(glow_hex, fill_alpha))
                    .border_2()
                    .border_color(if border_alpha > 10 {
                        ca(glow_hex, border_alpha)
                    } else {
                        c(theme::HAIRLINE_STRONG)
                    })
                    .when(logo_halo_alpha > 8, |el| {
                        el.shadow(vec![gpui::BoxShadow {
                            color: ca(glow_hex, logo_halo_alpha).into(),
                            offset: gpui::point(px(0.), px(0.)),
                            blur_radius: px(16. * scale),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                    }),
            )
            .into_any_element();
    }

    div()
        .text_xs()
        .text_color(c(theme::TEXT_MUTED))
        .child("Нет изображения")
        .into_any_element()
}
