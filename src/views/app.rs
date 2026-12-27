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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct V2Flags {
    home: bool,
    device: bool,
    settings: bool,
    popups: bool,
    controls: bool,
    sliders: bool,
    light_theme: bool,
}

impl Default for V2Flags {
    fn default() -> Self {
        Self {
            home: false,
            device: true,
            settings: false,
            popups: false,
            controls: true,
            sliders: true,
            light_theme: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum CloseAction {
    #[default]
    Ask,
    Minimize,
    Quit,
}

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
    screen_history: Vec<Screen>,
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
    preset_renaming: Option<(String, usize)>,
    preset_name_input: String,
    paint_drag: Option<(String, Rgb)>,
    lang: Lang,
    autostart_enabled: bool,
    sync_accent: bool,
    last_accent_check: Instant,
    accent_check_in_flight: bool,
    last_applied_accent: Option<Rgb>,
    cached_accent: Option<Rgb>,
    plugins_dir: PathBuf,
    plugins_snapshot: Vec<(String, u64)>,
    last_plugin_scan: Instant,
    plugin_scan_in_flight: bool,
    tab_anim: f32,
    effects_expanded: bool,
    effects_anim: f32,
    card_menu_open: Option<String>,
    card_menu_anim: f32,
    hex_editing: bool,
    hex_input: String,
    focus_handle: FocusHandle,
    inspector_scroll: ScrollHandle,
    profiles: Vec<GlobalProfile>,
    profiles_menu_open: bool,
    profiles_menu_anim: f32,
    profile_naming: bool,
    profile_renaming: Option<usize>,
    profile_name_input: String,
    active_profile_name: Option<String>,
    registry_entries: Vec<crate::registry::RegistryEntry>,
    available_plugins: Vec<crate::registry::RegistryEntry>,
    installing_plugin: Option<String>,
    registry_refreshing: bool,
    close_action: CloseAction,
    close_dialog_open: bool,
    close_dialog_anim: f32,
    close_remember_checked: bool,
    v2_mode: bool,
    v2_flags: V2Flags,
    v2_device_index: usize,
    v2_dock_offset: usize,
    secret_taps: u8,
    onboarding_done: bool,
    audio_viz: Option<crate::audio::AudioVisualizer>,
    audio_mode: Option<crate::audio::AudioMode>,
    audio_plugin_id: Option<String>,
    audio_stop: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    audio_color: Option<std::sync::Arc<std::sync::Mutex<Rgb>>>,
    last_audio_hw_send: Instant,
    win_buttons: crate::window_controls::WindowButtonLayout,
}

impl KromaApp {
    pub fn new(
        plugins: Vec<LoadedPlugin>,
        manager: DeviceManager,
        cx: &mut Context<Self>,
    ) -> Self {
        let (
            custom_presets,
            mut last_colors,
            per_key_colors,
            per_key_presets,
            mut profiles,
            lang,
            sync_accent,
            close_action,
            v2_mode,
            v2_flags,
        ) = load_app_config();
        if !profiles.iter().any(|p| p.name == "Default") {
            let mut devices = BTreeMap::new();
            for p in &plugins {
                let pid = p.manifest.id.clone();
                let st = manager.state_of(&pid);
                devices.insert(
                    pid,
                    DeviceProfileState {
                        color: last_colors
                            .get(&p.manifest.id)
                            .copied()
                            .unwrap_or(st.color)
                            .to_hex(),
                        brightness: st.brightness,
                        speed: st.speed,
                        effect_id: st.effect_id,
                        colorful: st.colorful,
                        dpi: st.dpi,
                        polling_rate: st.polling_rate,
                    },
                );
            }
            profiles.insert(
                0,
                GlobalProfile {
                    name: "Default".to_string(),
                    devices,
                },
            );
        }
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
            } else if let Some(def_rgb) = p
                .manifest
                .default_color
                .as_deref()
                .and_then(parse_hex_rgb)
            {
                if p.manifest.capabilities.static_color {
                    last_colors.insert(pid.clone(), def_rgb);
                    manager.send(DeviceCommand::SetColor {
                        plugin_id: pid.clone(),
                        color: def_rgb,
                    });
                }
                def_rgb
            } else {
                manager.state_of(pid).color
            };
            hsv_by_plugin.insert(pid.clone(), color.to_hsv());
        }

        let plugins_dir = resolve_plugins_dir();
        let plugins_snapshot = scan_plugins_snapshot(&plugins_dir);
        let installed_ids: Vec<String> = plugins.iter().map(|p| p.manifest.id.clone()).collect();

        // Фоново читаем акцент системы один раз, чтобы вкладка «Настройки» никогда
        // не запускала reg.exe прямо во время рендера/анимации
        cx.spawn(async move |this, cx| {
            let acc = cx
                .background_executor()
                .spawn(async move { crate::accent::system_accent() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.cached_accent != acc {
                    app.cached_accent = acc;
                    cx.notify();
                }
            });
        })
        .detach();

        // Фоновая загрузка базы плагинов и поиск подключённых устройств без установленного плагина
        if crate::registry::REGISTRY_ENABLED {
            cx.spawn(async move |this, cx| {
                let (entries, available) = cx
                    .background_executor()
                    .spawn(async move {
                        let entries = crate::registry::fetch_registry(None);
                        let available = crate::registry::scan_available(&entries, &installed_ids);
                        (entries, available)
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.registry_entries = entries;
                    app.available_plugins = available;
                    cx.notify();
                });
            })
            .detach();
        } else {
            let _ = installed_ids;
        }

        // Фоновый таймер только для пассивных проверок (HID version, папка плагинов, акцент).
        // Сами анимации работают на нативном vsync через window.request_animation_frame()!
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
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
            screen_history: Vec::new(),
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
            preset_renaming: None,
            preset_name_input: String::new(),
            paint_drag: None,
            lang,
            autostart_enabled: crate::autostart::is_enabled(),
            sync_accent,
            last_accent_check: Instant::now(),
            accent_check_in_flight: false,
            last_applied_accent: initial_accent,
            cached_accent: initial_accent,
            plugins_dir,
            plugins_snapshot,
            last_plugin_scan: Instant::now(),
            plugin_scan_in_flight: false,
            tab_anim: 1.0,
            effects_expanded: false,
            effects_anim: 1.0,
            card_menu_open: None,
            card_menu_anim: 0.0,
            hex_editing: false,
            hex_input: String::new(),
            focus_handle,
            inspector_scroll,
            profiles,
            profiles_menu_open: false,
            profiles_menu_anim: 0.0,
            profile_naming: false,
            profile_renaming: None,
            profile_name_input: String::new(),
            active_profile_name: Some("Default".to_string()),
            registry_entries: Vec::new(),
            available_plugins: Vec::new(),
            installing_plugin: None,
            registry_refreshing: false,
            close_action,
            close_dialog_open: false,
            close_dialog_anim: 0.0,
            close_remember_checked: false,
            v2_mode,
            v2_flags,
            v2_device_index: 0,
            v2_dock_offset: 0,
            secret_taps: 0,
            onboarding_done: load_onboarding_done(),
            audio_viz: None,
            audio_mode: None,
            audio_plugin_id: None,
            audio_stop: None,
            audio_color: None,
            last_audio_hw_send: Instant::now(),
            win_buttons: crate::window_controls::detect(),
        }
    }

    /// Продвигает все активные анимации на реальном vsync-кадре.
    /// Возвращает `true`, если нужно запросить следующий кадр (`window.request_animation_frame()`).
    fn advance_animations(&mut self) -> bool {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().clamp(0.0, 0.05);
        self.last_tick = now;

        let mut animating = false;
        if self.tab_anim < 1.0 {
            let tab_dt = dt.min(0.032);
            self.tab_anim = (self.tab_anim + tab_dt / 0.24).min(1.0);
            animating = true;
        }
        if self.close_dialog_open && self.close_dialog_anim < 1.0 {
            let modal_dt = dt.min(0.032);
            self.close_dialog_anim = (self.close_dialog_anim + modal_dt / 0.18).min(1.0);
            animating = true;
        }
        if self.card_menu_open.is_some() && self.card_menu_anim < 1.0 {
            let menu_dt = dt.min(0.032);
            self.card_menu_anim = (self.card_menu_anim + menu_dt / 0.15).min(1.0);
            animating = true;
        }
        if self.profiles_menu_open && self.profiles_menu_anim < 1.0 {
            let p_dt = dt.min(0.032);
            self.profiles_menu_anim = (self.profiles_menu_anim + p_dt / 0.16).min(1.0);
            animating = true;
        }
        if self.effects_anim < 1.0 {
            let e_dt = dt.min(0.032);
            self.effects_anim = (self.effects_anim + e_dt / 0.18).min(1.0);
            animating = true;
        }

        let is_loading = self.manager.version() == 0;
        if self.tick_audio_visualizer() {
            animating = true;
        }
        let should_animate = is_loading
            || match &self.screen {
                Screen::Home => self.plugins.iter().any(|p| {
                    if p.manifest.effects.is_empty() {
                        return false;
                    }
                    let st = self.manager.state_of(&p.manifest.id);
                    st.brightness > 0
                        && !matches!(st.effect_id, 0 | 21)
                        && !(st.effect_id == 1 && !st.colorful)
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
                        st.brightness > 0
                            && !matches!(st.effect_id, 0 | 21)
                            && !(st.effect_id == 1 && !st.colorful)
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
            animating = true;
        }

        animating
    }

    fn tick_animation(&mut self, cx: &mut Context<Self>) {
        // Синхронизируемся с фоновым потоком HID (при старте, hotplug и после Refresh)
        let ver = self.manager.version();
        let mut dirty = false;
        if ver != self.last_state_version {
            self.last_state_version = ver;
            dirty = true;
        }

        if !self.plugin_scan_in_flight && self.last_plugin_scan.elapsed() >= Duration::from_secs(2) {
            self.last_plugin_scan = Instant::now();
            self.plugin_scan_in_flight = true;
            let dir = self.plugins_dir.clone();
            cx.spawn(async move |this, cx| {
                let snap = cx
                    .background_executor()
                    .spawn(async move { scan_plugins_snapshot(&dir) })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.plugin_scan_in_flight = false;
                    if snap != app.plugins_snapshot {
                        app.plugins_snapshot = snap;
                        app.reload_plugins(cx);
                    }
                });
            })
            .detach();
        }

        if self.sync_accent
            && !self.accent_check_in_flight
            && self.last_accent_check.elapsed() >= Duration::from_secs(3)
        {
            self.last_accent_check = Instant::now();
            self.accent_check_in_flight = true;
            cx.spawn(async move |this, cx| {
                let acc = cx
                    .background_executor()
                    .spawn(async move { crate::accent::system_accent() })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    app.accent_check_in_flight = false;
                    if let Some(acc) = acc {
                        app.cached_accent = Some(acc);
                        if app.last_applied_accent != Some(acc) {
                            app.apply_accent_color(acc);
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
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
            &self.profiles,
            self.lang,
            self.sync_accent,
            self.close_action,
            self.v2_mode,
            self.v2_flags,
        );
    }

    fn palette(&self) -> theme::Palette {
        if self.v2_flags.light_theme {
            theme::Palette::light()
        } else {
            theme::Palette::dark()
        }
    }

    fn tap_version_badge(&mut self, cx: &mut Context<Self>) {
        self.secret_taps = self.secret_taps.saturating_add(1);
        if self.secret_taps >= 5 {
            self.secret_taps = 0;
            if self.v2_mode && !self.v2_flags.settings {
                // Если пользователь выключил Settings layout в V2 Labs — возвращаем его обратно в V2 Settings
                self.v2_flags.settings = true;
            } else {
                self.v2_mode = !self.v2_mode;
                if self.v2_mode {
                    self.v2_flags.settings = true;
                }
            }
            self.tab_anim = 0.0;
            self.last_tick = Instant::now();
            self.save_config();
            cx.notify();
        }
    }

    fn set_close_action(&mut self, action: CloseAction, cx: &mut Context<Self>) {
        self.close_action = action;
        self.save_config();
        cx.notify();
    }

    fn handle_close_request(&mut self, cx: &mut Context<Self>) {
        crate::dlog!("[kroma-close] close_action={:?}", self.close_action);
        match self.close_action {
            CloseAction::Ask => {
                self.close_dialog_open = true;
                self.close_dialog_anim = 0.0;
                self.close_remember_checked = false;
                self.last_tick = Instant::now();
                cx.notify();
            }
            CloseAction::Minimize => {
                self.sync_active_profile();
                self.save_config();
                if !crate::tray::hide_app_window() {
                    cx.quit();
                }
            }
            CloseAction::Quit => {
                self.sync_active_profile();
                self.save_config();
                cx.quit();
            }
        }
    }

    fn confirm_close(&mut self, action: CloseAction, cx: &mut Context<Self>) {
        self.sync_active_profile();
        if self.close_remember_checked {
            self.close_action = action;
        }
        self.save_config();
        self.close_dialog_open = false;
        self.close_remember_checked = false;
        match action {
            CloseAction::Minimize => {
                if !crate::tray::hide_app_window() {
                    cx.quit();
                }
            }
            CloseAction::Quit | CloseAction::Ask => cx.quit(),
        }
        cx.notify();
    }

    fn snapshot_device_profiles(&self) -> BTreeMap<String, DeviceProfileState> {
        let mut devices = BTreeMap::new();
        for p in &self.plugins {
            let pid = p.manifest.id.clone();
            let st = self.manager.state_of(&pid);
            let color = self
                .last_colors
                .get(&pid)
                .copied()
                .unwrap_or(st.color)
                .to_hex();
            devices.insert(
                pid,
                DeviceProfileState {
                    color,
                    brightness: st.brightness,
                    speed: st.speed,
                    effect_id: st.effect_id,
                    colorful: st.colorful,
                    dpi: st.dpi,
                    polling_rate: st.polling_rate,
                },
            );
        }
        devices
    }

    fn sync_active_profile(&mut self) {
        let Some(active_name) = self.active_profile_name.clone() else {
            return;
        };
        let devices = self.snapshot_device_profiles();
        if let Some(prof) = self.profiles.iter_mut().find(|p| p.name == active_name) {
            prof.devices = devices;
        }
    }

    fn save_global_profile(&mut self, custom_name: &str, cx: &mut Context<Self>) {
        let devices = self.snapshot_device_profiles();
        let trimmed = custom_name.trim();
        let name = if trimmed.is_empty() {
            format!("{} {}", self.lang.t("Profile"), self.profiles.len() + 1)
        } else {
            trimmed.to_string()
        };
        self.active_profile_name = Some(name.clone());
        self.profiles.push(GlobalProfile { name, devices });
        self.profile_naming = false;
        self.profile_name_input.clear();
        self.save_config();
        cx.notify();
    }

    fn apply_global_profile(&mut self, idx: usize, cx: &mut Context<Self>) {
        let Some(profile) = self.profiles.get(idx).cloned() else {
            return;
        };
        // Если уже активен этот профиль — просто закрываем меню, ничего не перезаписывая.
        if self.active_profile_name.as_deref() == Some(profile.name.as_str()) {
            self.profiles_menu_open = false;
            cx.notify();
            return;
        }
        // Сохраняем текущие правки именно в предыдущий активный профиль перед переключением.
        self.sync_active_profile();
        self.active_profile_name = Some(profile.name.clone());
        self.profiles_menu_open = false;
        for p in &self.plugins {
            let pid = &p.manifest.id;
            let Some(dp) = profile.devices.get(pid) else {
                continue;
            };
            let caps = &p.manifest.capabilities;
            if caps.brightness_range().is_some() {
                self.manager.send(DeviceCommand::SetBrightness {
                    plugin_id: pid.clone(),
                    level: dp.brightness,
                });
            }
            if !p.manifest.effects.is_empty() {
                self.manager.send(DeviceCommand::SetEffect {
                    plugin_id: pid.clone(),
                    effect_id: dp.effect_id,
                });
                self.manager.send(DeviceCommand::SetSpeed {
                    plugin_id: pid.clone(),
                    speed: dp.speed,
                });
                self.manager.send(DeviceCommand::SetColorful {
                    plugin_id: pid.clone(),
                    enabled: dp.colorful,
                });
            }
            if caps.static_color {
                if let Some(rgb) = parse_hex_rgb(&dp.color) {
                    self.hsv_by_plugin.insert(pid.clone(), rgb.to_hsv());
                    self.last_colors.insert(pid.clone(), rgb);
                    self.manager.send(DeviceCommand::SetColor {
                        plugin_id: pid.clone(),
                        color: rgb,
                    });
                }
            }
            if caps.has_dpi() {
                self.manager.send(DeviceCommand::SetDpi {
                    plugin_id: pid.clone(),
                    dpi: dp.dpi,
                });
            }
            if !caps.polling_rates.is_empty() {
                self.manager.send(DeviceCommand::SetPollingRate {
                    plugin_id: pid.clone(),
                    rate: dp.polling_rate,
                });
            }
        }
        self.save_config();
        cx.notify();
    }

    fn commit_profile_rename(&mut self, cx: &mut Context<Self>) {
        let Some(idx) = self.profile_renaming.take() else {
            return;
        };
        let new_name = self.profile_name_input.trim().to_string();
        self.profile_name_input.clear();
        if new_name.is_empty() || new_name == "Default" {
            cx.notify();
            return;
        }
        if let Some(p) = self.profiles.get_mut(idx) {
            if p.name != "Default" {
                let old_name = p.name.clone();
                p.name = new_name.clone();
                if self.active_profile_name.as_deref() == Some(old_name.as_str()) {
                    self.active_profile_name = Some(new_name);
                }
                self.save_config();
            }
        }
        cx.notify();
    }

    fn remove_global_profile(&mut self, idx: usize, cx: &mut Context<Self>) {
        if let Some(p) = self.profiles.get(idx) {
            if p.name == "Default" {
                return;
            }
            let removed_name = p.name.clone();
            let was_active = self.active_profile_name.as_deref() == Some(removed_name.as_str());
            self.profiles.remove(idx);
            if was_active {
                // Сбрасываем active_profile_name перед apply_global_profile, чтобы
                // настройки удалённого профиля НЕ записались поверх Default.
                self.active_profile_name = None;
                if let Some(default_idx) = self.profiles.iter().position(|pr| pr.name == "Default") {
                    self.apply_global_profile(default_idx, cx);
                    return;
                }
                self.active_profile_name = Some("Default".to_string());
            }
            self.save_config();
            cx.notify();
        }
    }

    fn stop_audio_thread(&mut self) {
        if let Some(flag) = self.audio_stop.take() {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn set_audio_mode(
        &mut self,
        plugin_id: &str,
        mode: Option<crate::audio::AudioMode>,
        cx: &mut Context<Self>,
    ) {
        self.stop_audio_thread();
        let Some(new_mode) = mode else {
            self.audio_mode = None;
            self.audio_plugin_id = None;
            self.audio_viz = None;
            cx.notify();
            return;
        };

        if self.audio_viz.is_none() {
            match crate::audio::AudioVisualizer::start() {
                Ok(viz) => {
                    self.audio_viz = Some(viz);
                }
                Err(err) => {
                    crate::dlog!("[audio] start error: {err}");
                    self.audio_mode = None;
                    self.audio_plugin_id = None;
                    cx.notify();
                    return;
                }
            }
        }

        self.audio_mode = Some(new_mode);
        self.audio_plugin_id = Some(plugin_id.to_string());
        self.last_audio_hw_send = Instant::now() - Duration::from_secs(1);
        self.manager.send(DeviceCommand::SetEffect {
            plugin_id: plugin_id.to_string(),
            effect_id: 21,
        });

        // Отдельный фоновый поток (~21.7 fps / 46ms) шлёт Music Sync напрямую в HID-воркер —
        // работает плавно без прерываний и НЕ останавливается, когда окно свёрнуто в трей!
        if let (Some(viz), Some(plugin)) = (
            self.audio_viz.as_ref(),
            self.plugins.iter().find(|p| p.manifest.id == plugin_id),
        ) {
            if let Some(keymap) = plugin.keymap.clone() {
                let reader = viz.reader();
                let tx = self.manager.sender();
                let states = std::sync::Arc::clone(&self.manager.states);
                let pid = plugin_id.to_string();
                let fallback_color = self
                    .last_colors
                    .get(&pid)
                    .copied()
                    .unwrap_or_else(|| self.manager.state_of(&pid).color);
                let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                let stop_bg = std::sync::Arc::clone(&stop);
                let live_color = std::sync::Arc::new(std::sync::Mutex::new(fallback_color));
                let live_color_bg = std::sync::Arc::clone(&live_color);
                self.audio_stop = Some(stop);
                self.audio_color = Some(live_color);

                std::thread::Builder::new()
                    .name("kroma-audio-sync".into())
                    .spawn(move || {
                        let start = Instant::now();
                        while !stop_bg.load(std::sync::atomic::Ordering::Relaxed) {
                            let tick_start = Instant::now();
                            let frame = reader.snapshot();
                            let (conn_mode, colorful) = states
                                .lock()
                                .ok()
                                .and_then(|m| {
                                    m.get(&pid).map(|s| (s.connection_mode, s.colorful))
                                })
                                .unwrap_or((
                                    crate::driver::ConnectionMode::Disconnected,
                                    false,
                                ));
                            if conn_mode == crate::driver::ConnectionMode::Usb {
                                let base = live_color_bg
                                    .lock()
                                    .map(|c| *c)
                                    .unwrap_or(fallback_color);
                                let now_hue = (start.elapsed().as_secs_f32() * 48.0).rem_euclid(360.0);
                                let colors = build_music_colors(
                                    &keymap,
                                    new_mode,
                                    &frame,
                                    base,
                                    colorful,
                                    now_hue,
                                );
                                let _ = tx.send(DeviceCommand::SetMusicColors {
                                    plugin_id: pid.clone(),
                                    colors,
                                });
                            }
                            let elapsed = tick_start.elapsed();
                            if elapsed < Duration::from_millis(50) {
                                std::thread::sleep(Duration::from_millis(50) - elapsed);
                            }
                        }
                    })
                    .ok();
            }
        }
        cx.notify();
    }

    fn tick_audio_visualizer(&mut self) -> bool {
        let (Some(mode), Some(pid)) = (self.audio_mode, self.audio_plugin_id.clone()) else {
            return false;
        };
        let Some(viz) = self.audio_viz.as_ref() else {
            return false;
        };
        let Some(plugin) = self.plugins.iter().find(|p| p.manifest.id == pid) else {
            return false;
        };
        let Some(keymap) = plugin.keymap.as_ref() else {
            return false;
        };

        let frame = viz.snapshot();
        let st = self.manager.state_of(&pid);
        let base_color = self.last_colors.get(&pid).copied().unwrap_or(st.color);
        let now_hue = (self.anim_phase * 48.0).rem_euclid(360.0);
        let hw_colors = build_music_colors(keymap, mode, &frame, base_color, st.colorful, now_hue);
        let map: BTreeMap<u8, Rgb> = hw_colors.into_iter().collect();
        self.per_key_colors.insert(pid, map);
        // Отправка на железо теперь идёт из выделенного потока `kroma-audio-sync` (работает даже в трее).
        true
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
        if let Some((ref pid, ridx)) = self.preset_renaming {
            if pid == plugin_id && ridx == idx {
                self.preset_renaming = None;
                self.preset_name_input.clear();
            }
        }
        if let Some(list) = self.per_key_presets.get_mut(plugin_id) {
            if idx < list.len() {
                list.remove(idx);
                self.save_config();
                cx.notify();
            }
        }
    }

    fn commit_preset_rename(&mut self, cx: &mut Context<Self>) {
        let Some((plugin_id, idx)) = self.preset_renaming.take() else {
            return;
        };
        let new_name = self.preset_name_input.trim().to_string();
        self.preset_name_input.clear();
        if !new_name.is_empty() {
            if let Some(list) = self.per_key_presets.get_mut(&plugin_id) {
                if let Some((name, _)) = list.get_mut(idx) {
                    *name = new_name;
                    self.save_config();
                }
            }
        }
        cx.notify();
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
            Err(err) => crate::dlog!("[kroma] autostart error: {err}"),
        }
        cx.notify();
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        self.active_drag = None;
        if !matches!(self.screen, Screen::Settings) {
            self.screen_history.push(self.screen.clone());
        }
        self.screen = Screen::Settings;
        self.tab_anim = 0.0;
        self.last_tick = Instant::now();
        cx.notify();
    }

    fn remember_color(&mut self, plugin_id: &str, color: Rgb) {
        self.sync_accent = false;
        self.last_applied_accent = None;
        self.last_colors.insert(plugin_id.to_string(), color);
        if self.audio_plugin_id.as_deref() == Some(plugin_id) {
            if let Some(ac) = self.audio_color.as_ref() {
                if let Ok(mut g) = ac.lock() {
                    *g = color;
                }
            }
        }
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
        if self.preset_renaming.is_some() {
            let key = ev.keystroke.key.as_str();
            match key {
                "enter" => self.commit_preset_rename(cx),
                "escape" => {
                    self.preset_renaming = None;
                    self.preset_name_input.clear();
                    cx.notify();
                }
                "backspace" => {
                    self.preset_name_input.pop();
                    cx.notify();
                }
                "v" if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform => {
                    if let Some(item) = cx.read_from_clipboard() {
                        if let Some(text) = item.text() {
                            for ch in text.chars() {
                                if !ch.is_control()
                                    && self.preset_name_input.chars().count() < 28
                                {
                                    self.preset_name_input.push(ch);
                                }
                            }
                            cx.notify();
                        }
                    }
                }
                _ => {
                    if let Some(ch) = ev.keystroke.key_char.as_deref() {
                        for c in ch.chars() {
                            if !c.is_control() && self.preset_name_input.chars().count() < 28 {
                                self.preset_name_input.push(c);
                            }
                        }
                        cx.notify();
                    }
                }
            }
            return;
        }
        if self.profile_naming || self.profile_renaming.is_some() {
            let key = ev.keystroke.key.as_str();
            match key {
                "enter" => {
                    if self.profile_renaming.is_some() {
                        self.commit_profile_rename(cx);
                    } else {
                        let name = self.profile_name_input.clone();
                        self.save_global_profile(&name, cx);
                    }
                }
                "escape" => {
                    self.profile_naming = false;
                    self.profile_renaming = None;
                    self.profile_name_input.clear();
                    cx.notify();
                }
                "backspace" => {
                    self.profile_name_input.pop();
                    cx.notify();
                }
                "v" if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform => {
                    if let Some(item) = cx.read_from_clipboard() {
                        if let Some(text) = item.text() {
                            for ch in text.chars() {
                                if !ch.is_control() && self.profile_name_input.chars().count() < 28
                                {
                                    self.profile_name_input.push(ch);
                                }
                            }
                            cx.notify();
                        }
                    }
                }
                _ => {
                    if let Some(ch) = ev.keystroke.key_char.as_deref() {
                        for c in ch.chars() {
                            if !c.is_control() && self.profile_name_input.chars().count() < 28 {
                                self.profile_name_input.push(c);
                            }
                        }
                        cx.notify();
                    }
                }
            }
            return;
        }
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
        if !matches!(self.screen, Screen::Device { plugin_id: ref pid, .. } if pid == &plugin_id) {
            self.screen_history.push(self.screen.clone());
        }
        self.screen = Screen::Device { plugin_id, tab };
        self.tab_anim = 0.0;
        self.last_tick = Instant::now();
        cx.notify();
    }

    #[allow(dead_code)]
    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.active_drag = None;
        self.screen_history.clear();
        self.screen = Screen::Home;
        self.tab_anim = 0.0;
        self.last_tick = Instant::now();
        cx.notify();
    }

    fn go_back(&mut self, cx: &mut Context<Self>) {
        self.active_drag = None;
        self.screen = self.screen_history.pop().unwrap_or(Screen::Home);
        self.tab_anim = 0.0;
        self.last_tick = Instant::now();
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
                self.last_tick = Instant::now();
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
        let pal = self.palette();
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
                                .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
                                .child(icon("arrow-left", 14.0, pal.text_secondary)),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(c(pal.hairline_strong))),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(pal.text_primary))
                        .child(plugin.manifest.name.clone()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(if state.connected {
                            c(pal.text_secondary)
                        } else {
                            c(pal.text_muted)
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
                right = right.child(render_battery_inline_p(pct, state.battery_charging, pal));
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
                                .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| this.go_back(cx)))
                                .child(icon("arrow-left", 14.0, pal.text_secondary)),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(c(pal.hairline_strong))),
                )
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(pal.text_primary))
                        .child(self.lang.t("Settings")),
                );
        } else {
            left = left.child(
                div()
                    .pl_4()
                    .text_sm()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(c(pal.text_primary))
                    .child("kroma"),
            );
        }

        let mut right_actions = div()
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
                        c(pal.bg_elevated_hover)
                    } else {
                        c(pal.bg_chrome)
                    })
                    .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        if matches!(this.screen, Screen::Settings) {
                            this.go_back(cx);
                        } else {
                            this.open_settings(cx);
                        }
                    }))
                    .child(icon("settings", 13.0, pal.text_secondary)),
            )
            .child(
                div()
                    .id("refresh-btn")
                    .w(px(32.))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| this.refresh_devices(cx)))
                    .child(icon("refresh-cw", 13.0, pal.text_secondary)),
            );

        if !self.win_buttons.right.is_empty() {
            right_actions = right_actions
                .child(div().w(px(1.)).h(px(14.)).bg(c(pal.hairline_strong)));
            for &btn in &self.win_buttons.right {
                right_actions = right_actions.child(render_window_button(btn, pal, cx));
            }
        }
        right = right.child(right_actions);

        let left_win_controls = (!self.win_buttons.left.is_empty()).then(|| {
            let mut box_el = div().flex().items_center();
            for &btn in &self.win_buttons.left {
                box_el = box_el.child(render_window_button(btn, pal, cx));
            }
            box_el.child(div().w(px(1.)).h(px(14.)).bg(c(pal.hairline_strong)))
        });

        // Зону перетаскивания ставим ТОЛЬКО на пустую середину, чтобы не перехватывала клики по ← и ↻!
        let drag_spacer = div()
            .flex_1()
            .h_full()
            .window_control_area(WindowControlArea::Drag);

        div()
            .h(px(32.))
            .flex()
            .items_center()
            .bg(c(pal.bg_chrome))
            .border_b_1()
            .border_color(c(pal.hairline))
            .when_some(left_win_controls, |el, controls| el.child(controls))
            .child(left)
            .child(drag_spacer)
            .child(right)
    }

    fn open_folder(&self, dir: &std::path::Path) {
        let _ = std::fs::create_dir_all(dir);
        #[cfg(target_os = "windows")]
        let _ = std::process::Command::new("explorer").arg(dir).spawn();
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(dir).spawn();
    }

    fn open_plugins_folder(&self) {
        self.open_folder(&self.plugins_dir);
    }

    fn open_config_folder(&self) {
        if let Some(dir) = config_dir() {
            self.open_folder(&dir);
        }
    }

    fn open_url(&self, url: &str) {
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            let _ = std::process::Command::new("cmd")
                .args(["/C", "start", "", url])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }
        #[cfg(target_os = "linux")]
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
        #[cfg(target_os = "macos")]
        let _ = std::process::Command::new("open").arg(url).spawn();
    }

    fn refresh_registry(&mut self, cx: &mut Context<Self>) {
        if !crate::registry::REGISTRY_ENABLED || self.registry_refreshing {
            return;
        }
        self.registry_refreshing = true;
        let installed_ids: Vec<String> =
            self.plugins.iter().map(|p| p.manifest.id.clone()).collect();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (entries, available) = cx
                .background_executor()
                .spawn(async move {
                    let entries = crate::registry::fetch_registry(None);
                    let available = crate::registry::scan_available(&entries, &installed_ids);
                    (entries, available)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.registry_refreshing = false;
                app.registry_entries = entries;
                app.available_plugins = available;
                cx.notify();
            });
        })
        .detach();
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
                    crate::dlog!("[kroma] Не удалось скопировать плагин: {err}");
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

    fn install_registry_plugin(
        &mut self,
        entry: crate::registry::RegistryEntry,
        cx: &mut Context<Self>,
    ) {
        if self.installing_plugin.is_some() {
            return;
        }
        self.installing_plugin = Some(entry.id.clone());
        let dest_dir = self.plugins_dir.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { crate::registry::download_plugin(&entry, &dest_dir) })
                .await;

            let _ = this.update(cx, |app, cx| {
                app.installing_plugin = None;
                match res {
                    Ok(_) => app.reload_plugins(cx),
                    Err(err) => {
                        crate::dlog!("[kroma-registry] {err}");
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn reload_plugins(&mut self, cx: &mut Context<Self>) {
        self.plugins = crate::plugin::load_plugins(&self.plugins_dir);
        self.plugins_snapshot = scan_plugins_snapshot(&self.plugins_dir);
        let installed_ids: Vec<String> =
            self.plugins.iter().map(|p| p.manifest.id.clone()).collect();
        self.available_plugins = if crate::registry::REGISTRY_ENABLED {
            crate::registry::scan_available(&self.registry_entries, &installed_ids)
        } else {
            Vec::new()
        };
        for p in &self.plugins {
            let pid = &p.manifest.id;
            let color = if let Some(&saved) = self.last_colors.get(pid) {
                saved
            } else if let Some(def_rgb) = p
                .manifest
                .default_color
                .as_deref()
                .and_then(parse_hex_rgb)
            {
                if p.manifest.capabilities.static_color {
                    self.last_colors.insert(pid.clone(), def_rgb);
                    self.manager.send(DeviceCommand::SetColor {
                        plugin_id: pid.clone(),
                        color: def_rgb,
                    });
                }
                def_rgb
            } else {
                self.manager.state_of(pid).color
            };
            self.hsv_by_plugin
                .entry(pid.clone())
                .or_insert_with(|| color.to_hsv());
        }
        self.manager.send(DeviceCommand::RefreshAll);
        cx.notify();
    }

    fn render_home(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.palette();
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
                .text_color(c(pal.text_muted))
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
                status_row = status_row.child(render_battery_inline_p(
                    pct,
                    state.battery_charging,
                    pal,
                ));
            }

            let menu_open = self.card_menu_open.as_deref() == Some(id.as_str());
            let menu_toggle_id = id.clone();
            let menu_remove_id = id.clone();
            let dots_btn = div()
                .id(gpui::SharedString::from(format!("card-menu-{id}")))
                .size(px(26.))
                .rounded(px(theme::RADIUS_CONTROL))
                .flex()
                .items_center()
                .justify_center()
                .bg(if menu_open {
                    c(pal.bg_elevated_hover)
                } else {
                    ca(0x000000, 0)
                })
                .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.profiles_menu_open = false;
                    this.profile_naming = false;
                    if this.card_menu_open.as_deref() == Some(menu_toggle_id.as_str()) {
                        this.card_menu_open = None;
                    } else {
                        this.card_menu_open = Some(menu_toggle_id.clone());
                        this.card_menu_anim = 0.0;
                        this.last_tick = Instant::now();
                    }
                    cx.notify();
                }))
                .child(icon("more-horizontal", 15.0, pal.text_secondary));

            let card = div()
                .id(gpui::SharedString::from(format!("card-{id}")))
                .relative()
                .overflow_hidden()
                .when(is_wide, |el| el.w(px(520.)))
                .when(!is_wide, |el| el.w(px(270.)))
                .h(px(276.))
                .rounded(px(theme::RADIUS_CARD))
                .bg(c(pal.bg_inspector))
                .border_1()
                .border_color(c(pal.hairline))
                .hover(move |s| {
                    s.bg(c(pal.bg_elevated))
                        .border_color(c(pal.hairline_strong))
                })
                .cursor_pointer()
                .flex()
                .flex_col()
                .justify_between()
                .p_5()
                .gap_4()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.card_menu_open.is_some() || this.profiles_menu_open {
                        this.card_menu_open = None;
                        this.profiles_menu_open = false;
                        this.profile_naming = false;
                        this.profile_renaming = None;
                        this.profile_name_input.clear();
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
                                        .text_base()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(c(pal.text_primary))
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
                    let menu_ease = 1.0 - (1.0 - self.card_menu_anim).powi(3);
                    let menu_y = (1.0 - menu_ease) * -6.0;
                    el.child(
                        div()
                            .absolute()
                            .top(px(46. + menu_y))
                            .right(px(16.))
                            .opacity(menu_ease)
                            .w(px(168.))
                            .p_1()
                            .rounded(px(theme::RADIUS_CONTROL))
                            .bg(c(pal.bg_chrome))
                            .border_1()
                            .border_color(c(pal.hairline_strong))
                            .child(
                                div()
                                    .id(gpui::SharedString::from(format!(
                                        "card-remove-{menu_remove_id}"
                                    )))
                                    .w_full()
                                    .px_2p5()
                                    .py_1p5()
                                    .rounded(px(theme::RADIUS_SM))
                                    .text_xs()
                                    .text_color(c(0xF87171))
                                    .hover(|s| s.bg(ca(0xEF4444, 30)).text_color(c(0xFCA5A5)))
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

        // Обнаруженные подключённые устройства из базы registry.toml (установка в один клик)
        for entry in self.available_plugins.clone() {
            let is_installing = self.installing_plugin.as_deref() == Some(entry.id.as_str());
            let eid = entry.id.clone();
            let entry_clone = entry.clone();
            row = row.child(
                div()
                    .id(gpui::SharedString::from(format!("avail-{eid}")))
                    .w(px(250.))
                    .h(px(276.))
                    .rounded(px(theme::RADIUS_CARD))
                    .bg(c(theme::BG_INSPECTOR))
                    .border_1()
                    .border_color(c(theme::HAIRLINE_STRONG))
                    .p_4()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(c(theme::TEXT_PRIMARY))
                                    .child(entry.name.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(c(theme::TEXT_MUTED))
                                    .child(div().size(px(6.)).rounded_full().bg(c(theme::STATUS_ONLINE)))
                                    .child(self.lang.t("Detected")),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon(
                                if entry.kind == DeviceKind::Mouse {
                                    "mouse"
                                } else {
                                    "keyboard"
                                },
                                40.0,
                                theme::TEXT_MUTED,
                            )),
                    )
                    .child(
                        div()
                            .id(gpui::SharedString::from(format!("install-{eid}")))
                            .w_full()
                            .py_1p5()
                            .rounded(px(theme::RADIUS_CONTROL))
                            .bg(c(theme::BG_ELEVATED))
                            .border_1()
                            .border_color(c(theme::HAIRLINE_STRONG))
                            .hover(|s| {
                                s.bg(c(theme::BG_ELEVATED_HOVER))
                                    .border_color(c(theme::TEXT_MUTED))
                            })
                            .flex()
                            .justify_center()
                            .text_xs()
                            .text_color(c(theme::TEXT_PRIMARY))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.install_registry_plugin(entry_clone.clone(), cx);
                            }))
                            .child(if is_installing {
                                self.lang.t("Installing...")
                            } else {
                                self.lang.t("Install")
                            }),
                    ),
            );
        }

        let prof_menu_open = self.profiles_menu_open;
        let prof_label = self
            .active_profile_name
            .clone()
            .unwrap_or_else(|| self.lang.t("Profiles").to_string());
        let prof_naming = self.profile_naming;

        // Карточка «+ Добавить устройство» рядом с устройствами (как в V1 на GitHub)
        row = row.child(
            div()
                .id("add-device-card")
                .w(px(220.))
                .h(px(276.))
                .rounded(px(theme::RADIUS_CARD))
                .bg(c(pal.bg_chrome))
                .border_1()
                .border_color(c(pal.hairline))
                .hover(move |s| {
                    s.bg(c(pal.bg_inspector))
                        .border_color(c(pal.hairline_strong))
                })
                .cursor_pointer()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_2()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick_and_install_plugin(cx);
                }))
                .child(icon("plus", 18.0, pal.text_muted))
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(c(pal.text_secondary))
                        .child(self.lang.add_device()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c(pal.text_muted))
                        .child(self.lang.t("Select .kroma file")),
                ),
        );

        let prof_ease = 1.0 - (1.0 - self.profiles_menu_anim).powi(3);
        let prof_y = (1.0 - prof_ease) * -6.0;
        let mut prof_dropdown = div()
            .absolute()
            .top(px(34. + prof_y))
            .right_0()
            .opacity(prof_ease)
            .w(px(220.))
            .p_1p5()
            .rounded(px(theme::RADIUS_CARD))
            .bg(c(pal.bg_inspector))
            .border_1()
            .border_color(c(pal.hairline_strong))
            .shadow(theme::shadow_elevated(pal))
            .flex()
            .flex_col()
            .gap_0p5();

        for (idx, prof) in self.profiles.iter().enumerate() {
            let is_default = prof.name == "Default";
            let is_active = self.active_profile_name.as_deref() == Some(prof.name.as_str());
            if self.profile_renaming == Some(idx) {
                prof_dropdown = prof_dropdown.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .p_0p5()
                        .child(
                            div()
                                .flex_1()
                                .h(px(theme::CONTROL_H))
                                .px_2p5()
                                .flex()
                                .items_center()
                                .rounded(px(theme::RADIUS_CONTROL))
                                .bg(c(pal.bg_app))
                                .border_1()
                                .border_color(c(pal.hairline_strong))
                                .text_xs()
                                .text_color(c(pal.text_primary))
                                .child(format!("{}|", self.profile_name_input)),
                        )
                        .child(
                            crate::views::ui::button_styled(
                                gpui::SharedString::from(format!("global-profile-ok-{idx}")),
                                pal,
                                self.v2_mode && self.v2_flags.controls,
                            )
                            .w(px(theme::CONTROL_H))
                            .px_0()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.commit_profile_rename(cx);
                            }))
                            .child(icon("check", 13.0, pal.text_primary)),
                        ),
                );
                continue;
            }
            let cur_name = prof.name.clone();
            let mut item_row = div()
                .id(gpui::SharedString::from(format!("global-profile-row-{idx}")))
                .h(px(30.))
                .pl_2()
                .pr_1p5()
                .flex()
                .items_center()
                .justify_between()
                .gap_1p5()
                .rounded(px(theme::RADIUS_CONTROL))
                .bg(if is_active {
                    c(pal.bg_elevated)
                } else {
                    c(pal.bg_inspector)
                })
                .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                .child(
                    div()
                        .id(gpui::SharedString::from(format!("global-profile-{idx}")))
                        .flex_1()
                        .h_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .font_weight(if is_active {
                            gpui::FontWeight::MEDIUM
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(if is_active {
                            c(pal.text_primary)
                        } else {
                            c(pal.text_secondary)
                        })
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                            cx.stop_propagation();
                            if !is_default && ev.click_count() >= 2 {
                                this.profile_naming = false;
                                this.profile_renaming = Some(idx);
                                this.profile_name_input = cur_name.clone();
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                                return;
                            }
                            this.apply_global_profile(idx, cx);
                        }))
                        .child(
                            div()
                                .w(px(12.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .flex_shrink_0()
                                .when(is_active, |el| {
                                    el.child(icon("check", 12.0, pal.text_primary))
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(prof.name.clone()),
                        ),
                );
            let cur_name_edit = prof.name.clone();
            if !is_default {
                item_row = item_row
                    .child(
                        div()
                            .id(gpui::SharedString::from(format!("global-profile-edit-{idx}")))
                            .size(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_SM))
                            .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.profile_naming = false;
                                this.profile_renaming = Some(idx);
                                this.profile_name_input = cur_name_edit.clone();
                                this.focus_handle.focus(window, cx);
                                cx.notify();
                            }))
                            .child(icon("pencil", 11.0, pal.text_muted)),
                    )
                    .child(
                        div()
                            .id(gpui::SharedString::from(format!("global-profile-rm-{idx}")))
                            .size(px(20.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(theme::RADIUS_SM))
                            .hover(|s| s.bg(ca(0xEF4444, 42)))
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_global_profile(idx, cx);
                            }))
                            .child(icon("x", 11.0, pal.text_muted)),
                    );
            }
            prof_dropdown = prof_dropdown.child(item_row);
        }

        if !self.profiles.is_empty() {
            prof_dropdown = prof_dropdown.child(
                div().my_1().child(crate::views::ui::hairline_p(pal)),
            );
        }

        if prof_naming {
            let is_empty = self.profile_name_input.is_empty();
            let input_display = if is_empty {
                self.lang.t("Profile name...").to_string()
            } else {
                format!("{}|", self.profile_name_input)
            };
            prof_dropdown = prof_dropdown.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .p_0p5()
                    .child(
                        div()
                            .flex_1()
                            .h(px(theme::CONTROL_H))
                            .px_2p5()
                            .flex()
                            .items_center()
                            .rounded(px(theme::RADIUS_CONTROL))
                            .bg(c(pal.bg_app))
                            .border_1()
                            .border_color(c(pal.hairline_strong))
                            .text_xs()
                            .text_color(if is_empty {
                                c(pal.text_muted)
                            } else {
                                c(pal.text_primary)
                            })
                            .child(input_display),
                    )
                    .child(
                        crate::views::ui::button_styled("profile-save-confirm", pal, self.v2_mode && self.v2_flags.controls)
                            .w(px(theme::CONTROL_H))
                            .px_0()
                            .justify_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                let name = this.profile_name_input.clone();
                                this.save_global_profile(&name, cx);
                            }))
                            .child(icon("check", 13.0, pal.text_primary)),
                    ),
            );
        } else {
            prof_dropdown = prof_dropdown.child(
                div()
                    .id("profile-new-btn")
                    .h(px(30.))
                    .px_2()
                    .flex()
                    .items_center()
                    .gap_2()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .text_xs()
                    .text_color(c(pal.text_secondary))
                    .hover(move |s| {
                        s.bg(c(pal.bg_elevated_hover))
                            .text_color(c(pal.text_primary))
                    })
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.profile_naming = true;
                        this.profile_name_input.clear();
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon("plus", 12.0, pal.text_muted)),
                    )
                    .child(self.lang.t("New profile")),
            );
        }

        let is_loading = self.manager.version() == 0;
        let main_content = if is_loading {
            let phase = self.anim_phase * 5.2;
            let mut ring = div().relative().size(px(32.));
            for i in 0..8 {
                let angle = (i as f32) * (std::f32::consts::TAU / 8.0);
                let r = 12.0_f32;
                let cx_pos = 16.0 + angle.cos() * r - 2.0;
                let cy_pos = 16.0 + angle.sin() * r - 2.0;
                let wave = (((i as f32) - phase).rem_euclid(8.0) / 8.0).clamp(0.0, 1.0);
                let alpha = (36.0 + (1.0 - wave) * 219.0) as u8;
                ring = ring.child(
                    div()
                        .absolute()
                        .left(px(cx_pos))
                        .top(px(cy_pos))
                        .size(px(4.))
                        .rounded_full()
                        .bg(ca(pal.text_primary, alpha)),
                );
            }
            div()
                .w_full()
                .py_16()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(ring)
                .child(
                    div()
                        .text_xs()
                        .text_color(c(pal.text_muted))
                        .child(self.lang.t("Connecting devices...")),
                )
                .into_any_element()
        } else if self.plugins.is_empty() && self.available_plugins.is_empty() {
            div()
                .w_full()
                .py_16()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(img("kroma.png").size(px(44.)).rounded(px(10.)))
                .child(
                    div()
                        .text_base()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(c(pal.text_primary))
                        .child(self.lang.t("Welcome to kroma")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(c(pal.text_muted))
                        .child(self.lang.t("Add a .kroma plugin to get started.")),
                )
                .child(
                    div()
                        .pt_2()
                        .child(
                            crate::views::ui::button_styled("v1-welcome-add", pal, self.v2_mode && self.v2_flags.controls)
                                .gap_1p5()
                                .text_color(c(pal.text_primary))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pick_and_install_plugin(cx);
                                }))
                                .child(icon("plus", 12.0, pal.text_secondary))
                                .child(self.lang.add_device()),
                        ),
                )
                .into_any_element()
        } else {
            row.into_any_element()
        };

        let ease = 1.0 - (1.0 - self.tab_anim).powi(3);
        let slide_y = (1.0 - ease) * 8.0;
        let veil_alpha = ((1.0 - ease).clamp(0.0, 1.0) * 255.0).round() as u8;
        div()
            .id("home-scroll")
            .flex_1()
            .overflow_y_scroll()
            .px_10()
            .pt(px(theme::PAGE_PAD_TOP))
            .pb_10()
            .flex()
            .flex_col()
            .items_center()
            .justify_start()
            .child(
                div()
                    .w_full()
                    .max_w(px(1060.))
                    .relative()
                    .top(px(slide_y))
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .child(
                                        div()
                                            .text_xl()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(c(pal.text_primary))
                                            .child(self.lang.devices()),
                                    )
                                    .when(!is_loading, |el| {
                                        el.child(crate::views::ui::badge_p(
                                            self.plugins.len().to_string(),
                                            pal,
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .id("profiles-dropdown-btn")
                                    .h(px(theme::CONTROL_H))
                                    .px_3()
                                    .rounded(px(theme::RADIUS_CONTROL))
                                    .bg(if prof_menu_open {
                                        c(pal.bg_elevated_hover)
                                    } else {
                                        c(pal.bg_elevated)
                                    })
                                    .border_1()
                                    .border_color(c(pal.hairline_strong))
                                    .hover(move |s| {
                                        s.bg(c(pal.bg_elevated_hover))
                                            .border_color(c(pal.text_muted))
                                    })
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(c(pal.text_primary))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.card_menu_open = None;
                                        this.profiles_menu_open = !this.profiles_menu_open;
                                        if this.profiles_menu_open {
                                            this.profiles_menu_anim = 0.0;
                                            this.last_tick = Instant::now();
                                        } else {
                                            this.profile_naming = false;
                                            this.profile_name_input.clear();
                                        }
                                        cx.notify();
                                    }))
                                    .child(prof_label)
                                    .child(icon(
                                        if prof_menu_open {
                                            "chevron-up"
                                        } else {
                                            "chevron-down"
                                        },
                                        13.0,
                                        pal.text_muted,
                                    )),
                            ),
                    )
                    .child(main_content)
                    .when(prof_menu_open, |el| el.child(prof_dropdown))
                    .when(veil_alpha > 0, |el| {
                        el.child(
                            div()
                                .absolute()
                                .inset_0()
                                .bg(ca(pal.bg_app, veil_alpha)),
                        )
                    }),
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

        let pal = self.palette();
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
            .border_color(c(pal.hairline));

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
        if !caps.sleep_options.is_empty() || caps.reset_device {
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
        let ease = 1.0 - (1.0 - self.tab_anim).powi(3);
        let slide_y = (1.0 - ease) * 8.0;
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
                .bg(ca(pal.text_muted, 140))
        });

        let inspector = crate::views::ui::sidebar_p(pal)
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
                            .pt(px(16.))
                            .pb_4()
                            .flex()
                            .flex_col()
                            .gap_4()
                            .child(div().relative().top(px(slide_y)).child(body)),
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
                            .rounded(px(theme::RADIUS_SM))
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
            .relative()
            .bg(c(pal.bg_app))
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
        let pal = self.palette();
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
                c(pal.text_primary)
            } else {
                c(pal.text_muted)
            })
            .hover(move |s| s.text_color(c(pal.text_primary)))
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
                        .bg(c(pal.text_primary)),
                )
            })
    }

    fn render_lighting_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pal = self.palette();
        let plugin_id = plugin.manifest.id.clone();
        let (h, s, v) = self
            .hsv_by_plugin
            .get(&plugin_id)
            .copied()
            .unwrap_or_else(|| state.color.to_hsv());

        let is_v2_dev = self.v2_mode && self.v2_flags.device;
        let is_v2_ctrl = self.v2_mode && self.v2_flags.controls;
        let mut left_col = div().flex().flex_col().gap_1p5();
        let mut right_col = div().flex().flex_col().gap_1p5();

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

            let active_fill = if pal.is_light { 0x8E8E9A } else { pal.text_primary };
            let track = self.render_slider(
                "slider-brightness",
                &plugin_id,
                DragSlider::Brightness,
                t,
                (0..16)
                    .map(|i| {
                        if i as f32 / 15.0 <= t {
                            c(active_fill)
                        } else {
                            c(pal.bg_track)
                        }
                    })
                    .collect(),
                c(pal.text_secondary),
                cx,
            );

            left_col = left_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(render_row_header_p(self.lang.brightness(), label, pal))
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
        let mut per_key_block: Option<gpui::Div> = None;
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
                        .text_color(c(pal.text_secondary))
                        .child(self.lang.color()),
                )
                .child(if allow_colorful {
                    crate::views::ui::segment_group_styled(pal, is_v2_ctrl)
                        .child(
                            crate::views::ui::segment_item_styled(
                                "color-mode-single",
                                self.lang.single().to_string(),
                                !colorful,
                                true,
                                false,
                                pal,
                                is_v2_ctrl,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.manager.send(DeviceCommand::SetColorful {
                                    plugin_id: pid_single.clone(),
                                    enabled: false,
                                });
                                cx.notify();
                            })),
                        )
                        .child(
                            crate::views::ui::segment_item_styled(
                                "color-mode-colorful",
                                "Colorful".to_string(),
                                colorful,
                                false,
                                true,
                                pal,
                                is_v2_ctrl,
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.sync_accent = false;
                                this.last_applied_accent = None;
                                this.save_config();
                                this.manager.send(DeviceCommand::SetColorful {
                                    plugin_id: pid_rainbow.clone(),
                                    enabled: true,
                                });
                                cx.notify();
                            })),
                        )
                        .into_any_element()
                } else {
                    div()
                        .text_xs()
                        .text_color(c(pal.text_primary))
                        .child(state.color.to_hex())
                        .into_any_element()
                });

            let mut section = div().flex().flex_col().gap_2().child(header);

            if colorful {
                section = section.child(
                    div()
                        .text_xs()
                        .text_color(c(pal.text_muted))
                        .child(self.lang.auto_color_cycle()),
                );
            } else if allow_color {
                let hue_stops: Vec<gpui::Rgba> = (0..64)
                    .map(|i| c(Rgb::from_hsv(i as f32 * (360.0 / 63.0), 1.0, 1.0).to_u32()))
                    .collect();
                let sat_stops: Vec<gpui::Rgba> = (0..48)
                    .map(|i| c(Rgb::from_hsv(h, i as f32 / 47.0, v.max(0.25)).to_u32()))
                    .collect();
                let val_stops: Vec<gpui::Rgba> = (0..48)
                    .map(|i| c(Rgb::from_hsv(h, s, i as f32 / 47.0).to_u32()))
                    .collect();

                let hue_slider = self.render_slider(
                    "slider-hue",
                    &plugin_id,
                    DragSlider::Hue,
                    (h / 360.0).clamp(0.0, 1.0),
                    hue_stops,
                    c(pal.text_secondary),
                    cx,
                );
                let sat_slider = self.render_slider(
                    "slider-sat",
                    &plugin_id,
                    DragSlider::Saturation,
                    s.clamp(0.0, 1.0),
                    sat_stops,
                    c(pal.text_secondary),
                    cx,
                );
                let val_slider = self.render_slider(
                    "slider-val",
                    &plugin_id,
                    DragSlider::Value,
                    v.clamp(0.0, 1.0),
                    val_stops,
                    c(pal.text_secondary),
                    cx,
                );

                let mut swatches = div().flex().gap_1p5().flex_wrap().items_center();
                if let Some(acc) = self.last_applied_accent.or(self.cached_accent) {
                    let acc_active = self.sync_accent;
                    swatches = swatches
                        .child(
                            div()
                                .id("swatch-system-accent")
                                .size(px(22.))
                                .rounded_full()
                                .bg(c(acc.to_u32()))
                                .border_1()
                                .border_color(if acc_active {
                                    c(pal.text_primary)
                                } else if pal.is_light {
                                    ca(0x18181B, 42)
                                } else {
                                    ca(0xFFFFFF, 45)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(move |st| st.border_color(c(pal.text_primary)))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_sync_accent(true, cx);
                                }))
                                .when(acc_active, |el| {
                                    let lum = (acc.r as u32) * 299
                                        + (acc.g as u32) * 587
                                        + (acc.b as u32) * 114;
                                    let tick_col = if lum > 150_000 { 0x18181B } else { 0xFFFFFF };
                                    el.child(icon("check", 11.0, tick_col))
                                }),
                        )
                        .child(
                            div()
                                .w(px(1.))
                                .h(px(14.))
                                .mx_0p5()
                                .bg(c(pal.hairline_strong)),
                        );
                }
                for (idx, &color) in COLOR_PRESETS.iter().enumerate() {
                    let selected = !self.sync_accent && state.color == color;
                    let pid = plugin_id.clone();

                    swatches = swatches.child(
                        div()
                            .id(gpui::SharedString::from(format!("swatch-{idx}")))
                            .size(px(22.))
                            .rounded_full()
                            .bg(c(color.to_u32()))
                            .border_1()
                            .border_color(if selected {
                                c(pal.text_primary)
                            } else if pal.is_light {
                                ca(0x18181B, 42)
                            } else {
                                ca(0xFFFFFF, 35)
                            })
                            .cursor_pointer()
                            .hover(move |st| st.border_color(c(pal.text_primary)))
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
                            .rounded_full()
                            .bg(c(color.to_u32()))
                            .border_1()
                            .border_color(if selected {
                                c(pal.text_primary)
                            } else if pal.is_light {
                                ca(0x18181B, 48)
                            } else {
                                ca(0xFFFFFF, 55)
                            })
                            .cursor_pointer()
                            .hover(move |st| st.border_color(c(pal.text_primary)))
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
                        .rounded_full()
                        .bg(c(pal.bg_elevated))
                        .border_1()
                        .border_color(c(pal.hairline_strong))
                        .hover(move |st| st.border_color(c(pal.text_primary)))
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
                        .child(icon("plus", 12.0, pal.text_secondary)),
                );

                section = section
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(render_row_header_p(
                                self.lang.hue(),
                                format!("{}°", h.round() as i32),
                                pal,
                            ))
                            .child(hue_slider),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(render_row_header_p(
                                self.lang.saturation(),
                                format!("{}%", (s * 100.0).round() as i32),
                                pal,
                            ))
                            .child(sat_slider),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(render_row_header_p(
                                self.lang.value(),
                                format!("{}%", (v * 100.0).round() as i32),
                                pal,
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
                                            .text_color(c(pal.text_muted))
                                            .child(self.lang.presets_hint()),
                                    )
                                    .child(if self.hex_editing {
                                        div()
                                            .id("hex-input-active")
                                            .px_2p5()
                                            .py_0p5()
                                            .rounded(px(if is_v2_ctrl {
                                                theme::V2_RADIUS_CONTROL
                                            } else {
                                                theme::RADIUS_SM
                                            }))
                                            .bg(c(pal.bg_elevated))
                                            .border_1()
                                            .border_color(c(pal.hairline_strong))
                                            .text_xs()
                                            .text_color(c(pal.text_primary))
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
                                            .px_2()
                                            .py_0p5()
                                            .rounded(px(if is_v2_ctrl {
                                                theme::V2_RADIUS_CONTROL
                                            } else {
                                                theme::RADIUS_SM
                                            }))
                                            .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                                            .text_xs()
                                            .text_color(c(pal.text_secondary))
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
                    let mut pk = div()
                        .flex()
                        .flex_col()
                        .gap_2p5()
                        .child(
                            div()
                                .text_xs()
                                .text_color(c(pal.text_muted))
                                .child(self.lang.t("Click keys to paint (right-click to turn off)")),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    crate::views::ui::button_styled("per-key-fill", pal, is_v2_ctrl)
                                        .flex_1()
                                        .flex_basis(px(0.))
                                        .justify_center()
                                        .text_color(c(pal.text_primary))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.fill_all_keys(&pid_fill, brush, cx);
                                        }))
                                        .child(self.lang.t("Fill all")),
                                )
                                .child(
                                    crate::views::ui::button_styled(
                                        "per-key-clear",
                                        pal,
                                        is_v2_ctrl,
                                    )
                                    .flex_1()
                                    .flex_basis(px(0.))
                                    .justify_center()
                                    .text_color(c(pal.text_secondary))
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

                    let keymap_opt = plugin.keymap.as_ref();
                    let mut preset_grid = div().flex().flex_col().gap_2();
                    for (row_idx, chunk) in presets_list.chunks(2).enumerate() {
                        let mut row = div().w_full().flex().gap_2();
                        for (col_idx, (name, preset_colors)) in chunk.iter().enumerate() {
                            let idx = row_idx * 2 + col_idx;
                            let pid_apply = plugin_id.clone();
                            let pid_rm = plugin_id.clone();

                            let preview_box = if let Some(km) = keymap_opt {
                                let rw = km.ref_width.max(1.0);
                                let rh = km.ref_height.max(1.0);
                                let mut min_x = rw;
                                let mut min_y = rh;
                                let mut max_x = 0.0_f32;
                                let mut max_y = 0.0_f32;
                                for k in &km.keys {
                                    min_x = min_x.min(k.x1);
                                    min_y = min_y.min(k.y1);
                                    max_x = max_x.max(k.x2);
                                    max_y = max_y.max(k.y2);
                                }
                                let span_x = (max_x - min_x).max(1.0);
                                let span_y = (max_y - min_y).max(1.0);
                                let is_v2_dev = self.v2_mode && self.v2_flags.device;
                                let box_h = if is_v2_dev { 38.0_f32 } else { 36.0_f32 };
                                let max_w = if is_v2_dev { 132.0_f32 } else { 104.0_f32 };
                                let pad_y = 4.0_f32;
                                let scale = (max_w / span_x)
                                    .min((box_h - pad_y * 2.0) / span_y);
                                let draw_w = span_x * scale;
                                let draw_h = span_y * scale;

                                let mut inner = div()
                                    .relative()
                                    .w(px(draw_w))
                                    .h(px(draw_h));

                                for k in &km.keys {
                                    let x = (k.x1 - min_x) * scale;
                                    let y = (k.y1 - min_y) * scale;
                                    let kw = ((k.x2 - k.x1) * scale - 0.8).max(2.0);
                                    let kh = ((k.y2 - k.y1) * scale - 0.8).max(2.0);
                                    let col = preset_colors
                                        .get(&k.led)
                                        .copied()
                                        .map(|rgb| c(rgb.to_u32()))
                                        .unwrap_or_else(|| {
                                            if pal.is_light {
                                                ca(0x27272A, 28)
                                            } else {
                                                ca(0xFFFFFF, 20)
                                            }
                                        });
                                    inner = inner.child(
                                        div()
                                            .absolute()
                                            .left(px(x))
                                            .top(px(y))
                                            .w(px(kw))
                                            .h(px(kh))
                                            .rounded(px(1.5))
                                            .bg(col),
                                    );
                                }
                                div()
                                    .w_full()
                                    .h(px(box_h))
                                    .rounded(px(if is_v2_dev {
                                        theme::V2_RADIUS_INNER
                                    } else {
                                        theme::RADIUS_SM
                                    }))
                                    .bg(c(if pal.is_light {
                                        0xE4E4EA
                                    } else {
                                        pal.bg_app
                                    }))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .overflow_hidden()
                                    .child(inner)
                            } else {
                                // Запасной вариант без keymap — полоса из цветов схемы
                                let mut strip = div()
                                    .w_full()
                                    .h(px(34.))
                                    .p_1p5()
                                    .rounded(px(if is_v2_dev {
                                        theme::V2_RADIUS_INNER
                                    } else {
                                        theme::RADIUS_SM
                                    }))
                                    .bg(c(if pal.is_light {
                                        0xE4E4EA
                                    } else {
                                        pal.bg_app
                                    }))
                                    .flex()
                                    .items_center()
                                    .gap_1();
                                for rgb in preset_colors.values().take(6) {
                                    strip = strip.child(
                                        div()
                                            .flex_1()
                                            .h_full()
                                            .rounded(px(2.))
                                            .bg(c(rgb.to_u32())),
                                    );
                                }
                                strip
                            };

                            row = row.child(
                                div()
                                    .id(gpui::SharedString::from(format!("pk-preset-{idx}")))
                                    .w_0()
                                    .flex_1()
                                    .flex_basis(px(0.))
                                    .min_w_0()
                                    .p_1p5()
                                    .rounded(px(if is_v2_dev {
                                        theme::V2_RADIUS_CARD
                                    } else {
                                        theme::RADIUS_CONTROL
                                    }))
                                    .bg(c(if is_v2_dev && pal.is_light {
                                        0xFFFFFF
                                    } else {
                                        pal.bg_elevated
                                    }))
                                    .border_1()
                                    .border_color(c(pal.hairline_strong))
                                    .hover(move |s| {
                                        s.bg(c(pal.bg_elevated_hover))
                                            .border_color(c(pal.text_muted))
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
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
                                    .child(preview_box)
                                    .child(
                                        if self.preset_renaming.as_ref()
                                            == Some(&(plugin_id.clone(), idx))
                                        {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .h(px(20.))
                                                        .px_1p5()
                                                        .flex()
                                                        .items_center()
                                                        .rounded(px(theme::RADIUS_SM))
                                                        .bg(c(pal.bg_app))
                                                        .border_1()
                                                        .border_color(c(pal.hairline_strong))
                                                        .text_xs()
                                                        .text_color(c(pal.text_primary))
                                                        .overflow_hidden()
                                                        .child(format!(
                                                            "{}|",
                                                            self.preset_name_input
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .id(gpui::SharedString::from(format!(
                                                            "pk-preset-ok-{idx}"
                                                        )))
                                                        .size(px(20.))
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .rounded(px(theme::RADIUS_SM))
                                                        .bg(c(pal.bg_chrome))
                                                        .border_1()
                                                        .border_color(c(pal.hairline_strong))
                                                        .hover(move |s| {
                                                            s.border_color(c(pal.text_muted))
                                                        })
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(
                                                            |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.commit_preset_rename(cx);
                                                            },
                                                        ))
                                                        .child(icon(
                                                            "check",
                                                            10.0,
                                                            pal.text_primary,
                                                        )),
                                                )
                                                .into_any_element()
                                        } else {
                                            div()
                                                .px_0p5()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .id(gpui::SharedString::from(format!(
                                                            "pk-preset-name-{idx}"
                                                        )))
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_xs()
                                                        .text_color(c(pal.text_secondary))
                                                        .hover(move |s| {
                                                            s.text_color(c(pal.text_primary))
                                                        })
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .on_click(cx.listener({
                                                            let pid_rn = plugin_id.clone();
                                                            let cur_name = name.clone();
                                                            move |this,
                                                                  ev: &gpui::ClickEvent,
                                                                  window,
                                                                  cx| {
                                                                if ev.click_count() >= 2 {
                                                                    cx.stop_propagation();
                                                                    this.preset_renaming =
                                                                        Some((pid_rn.clone(), idx));
                                                                    this.preset_name_input =
                                                                        cur_name.clone();
                                                                    this.focus_handle
                                                                        .focus(window, cx);
                                                                    cx.notify();
                                                                }
                                                            }
                                                        }))
                                                        .child(name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .id(gpui::SharedString::from(format!(
                                                            "pk-preset-rm-{idx}"
                                                        )))
                                                        .size(px(16.))
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .rounded(px(theme::RADIUS_SM))
                                                        .hover(|s| s.bg(ca(0xEF4444, 42)))
                                                        .on_click(cx.listener({
                                                            let pid_rm_btn = plugin_id.clone();
                                                            move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                this.remove_per_key_preset(
                                                                    &pid_rm_btn,
                                                                    idx,
                                                                    cx,
                                                                );
                                                            }
                                                        }))
                                                        .child(icon(
                                                            "x",
                                                            10.0,
                                                            pal.text_muted,
                                                        )),
                                                )
                                                .into_any_element()
                                        },
                                    ),
                            );
                        }
                        if chunk.len() == 1 {
                            let pid_save_slot = pid_save.clone();
                            row = row.child(
                                div()
                                    .id("pk-preset-save")
                                    .w_0()
                                    .flex_1()
                                    .flex_basis(px(0.))
                                    .min_w_0()
                                    .p_1p5()
                                    .rounded(px(if is_v2_dev {
                                        theme::V2_RADIUS_CARD
                                    } else {
                                        theme::RADIUS_CONTROL
                                    }))
                                    .bg(c(pal.segment_inactive_bg))
                                    .border_1()
                                    .border_color(c(pal.hairline))
                                    .hover(move |s| {
                                        s.bg(c(pal.bg_elevated_hover))
                                            .border_color(c(pal.hairline_strong))
                                            .text_color(c(pal.text_primary))
                                    })
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap_1()
                                    .text_xs()
                                    .text_color(c(pal.text_muted))
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.save_per_key_preset(&pid_save_slot, cx);
                                    }))
                                    .child(icon("plus", 14.0, pal.text_muted))
                                    .child(self.lang.t("Save preset")),
                            );
                        }
                        preset_grid = preset_grid.child(row);
                    }

                    if presets_list.len() % 2 == 0 {
                        preset_grid = preset_grid.child(
                            crate::views::ui::button_styled("pk-preset-save", pal, is_v2_ctrl)
                                .w_full()
                                .justify_center()
                                .gap_1p5()
                                .text_color(c(pal.text_secondary))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.save_per_key_preset(&pid_save, cx);
                                }))
                                .child(icon("plus", 12.0, pal.text_muted))
                                .child(self.lang.t("Save preset")),
                        );
                    }

                    pk = pk.child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(pal.text_muted))
                                    .child(self.lang.t("Saved presets")),
                            )
                            .child(preset_grid),
                    );
                    if self.v2_mode && self.v2_flags.device {
                        per_key_block = Some(pk);
                    } else {
                        section = section.child(pk);
                    }
                }
            }

            left_col = if self.v2_mode && self.v2_flags.device {
                left_col.child(section)
            } else {
                left_col
                    .child(crate::views::ui::hairline_p(pal))
                    .child(section)
            };
        }

        // Режимы подсветки:
        //   - V2: единые круглые кнопки-пилюли одинаковой ширины и высоты
        //   - V1: откат к классической квадратной сегментной сетке
        if has_effects {
            const COLLAPSED_EFFECTS: usize = 6;
            let can_collapse = effects.len() > COLLAPSED_EFFECTS;
            let visible_effects = if can_collapse && !self.effects_expanded {
                &effects[..COLLAPSED_EFFECTS]
            } else {
                effects.as_slice()
            };

            let mode_grid = if is_v2_dev {
                let mut grid = div().flex().flex_col().gap_2();
                let cols = 4usize;
                for chunk in effects.chunks(cols) {
                    let mut row = div().w_full().flex().gap_1p5();
                    for eff in chunk {
                        let eff_id = eff.id;
                        let active = state.effect_id == eff_id;
                        let pid = plugin_id.clone();

                        let cell = div()
                            .id(gpui::SharedString::from(format!("eff-{eff_id}")))
                            .w_0()
                            .flex_1()
                            .flex_basis(px(0.))
                            .h(px(38.))
                            .px_2()
                            .rounded(px(theme::V2_RADIUS_CONTROL))
                            .bg(if active {
                                c(if pal.is_light { 0xFFFFFF } else { 0x2A2A33 })
                            } else if pal.is_light {
                                ca(0x18181B, 10)
                            } else {
                                ca(0xFFFFFF, 8)
                            })
                            .border_1()
                            .border_color(if active {
                                if pal.is_light {
                                    ca(0x18181B, 34)
                                } else {
                                    ca(0xFFFFFF, 34)
                                }
                            } else {
                                ca(0x000000, 0)
                            })
                            .hover(move |st| {
                                if active {
                                    st
                                } else {
                                    st.bg(if pal.is_light {
                                        ca(0xFFFFFF, 175)
                                    } else {
                                        ca(0xFFFFFF, 20)
                                    })
                                    .text_color(c(pal.text_primary))
                                }
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .px_1p5()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_xs()
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                c(pal.text_primary)
                            } else {
                                c(pal.text_secondary)
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.stop_audio_thread();
                                this.audio_mode = None;
                                this.audio_plugin_id = None;
                                this.audio_viz = None;
                                this.manager.send(DeviceCommand::SetEffect {
                                    plugin_id: pid.clone(),
                                    effect_id: eff_id,
                                });
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(eff.display_name(self.lang).to_string()),
                            );

                        row = row.child(cell);
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(div().w_0().flex_1().flex_basis(px(0.)));
                    }
                    grid = grid.child(row);
                }
                grid
            } else {
                let mut grid = div()
                    .flex()
                    .flex_col()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .overflow_hidden()
                    .border_1()
                    .border_color(c(pal.hairline_strong));

                for (row_idx, chunk) in visible_effects.chunks(2).enumerate() {
                    let mut row = div().flex();
                    if row_idx > 0 {
                        row = row.border_t_1().border_color(c(pal.hairline));
                    }
                    for (col_idx, eff) in chunk.iter().enumerate() {
                        let eff_id = eff.id;
                        let active = state.effect_id == eff_id;
                        let pid = plugin_id.clone();

                        let mut cell = div()
                            .id(gpui::SharedString::from(format!("eff-{eff_id}")))
                            .w_0()
                            .flex_1()
                            .flex_basis(px(0.))
                            .h(px(28.))
                            .px_2p5()
                            .bg(if active {
                                c(pal.segment_active_bg)
                            } else {
                                c(pal.segment_inactive_bg)
                            })
                            .hover(move |st| {
                                if active {
                                    st
                                } else {
                                    st.bg(c(pal.bg_elevated_hover))
                                        .text_color(c(pal.text_primary))
                                }
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .px_1p5()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_xs()
                            .font_weight(if active {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                c(pal.segment_active_fg)
                            } else {
                                c(pal.text_secondary)
                            })
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.stop_audio_thread();
                                this.audio_mode = None;
                                this.audio_plugin_id = None;
                                this.audio_viz = None;
                                this.manager.send(DeviceCommand::SetEffect {
                                    plugin_id: pid.clone(),
                                    effect_id: eff_id,
                                });
                                cx.notify();
                            }))
                            .child(eff.display_name(self.lang).to_string());

                        if col_idx > 0 {
                            cell = cell.border_l_1().border_color(c(pal.hairline));
                        }
                        row = row.child(cell);
                    }
                    if chunk.len() == 1 {
                        row = row.child(
                            div()
                                .w_0()
                                .flex_1()
                                .flex_basis(px(0.))
                                .border_l_1()
                                .border_color(c(pal.hairline))
                                .bg(c(pal.segment_inactive_bg)),
                        );
                    }
                    grid = grid.child(row);
                }

                if can_collapse {
                    let label = if self.effects_expanded {
                        self.lang.t("Show less").to_string()
                    } else {
                        format!("{} ({})", self.lang.t("Show all"), effects.len())
                    };
                    grid = grid.child(
                        div()
                            .id("effects-toggle-expand")
                            .py_1p5()
                            .border_t_1()
                            .border_color(c(pal.hairline))
                            .bg(c(pal.bg_elevated))
                            .hover(move |st| {
                                st.bg(c(pal.bg_elevated_hover))
                                    .text_color(c(pal.text_primary))
                            })
                            .flex()
                            .justify_center()
                            .text_xs()
                            .text_color(c(pal.text_secondary))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.effects_expanded = !this.effects_expanded;
                                this.effects_anim = 0.0;
                                this.last_tick = Instant::now();
                                cx.notify();
                            }))
                            .child(label),
                    );
                }
                grid
            };

            let speed_max = plugin.manifest.capabilities.speed_max.unwrap_or(4);
            let speed_t = if speed_max > 0 {
                (state.speed.min(speed_max) as f32 / speed_max as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let active_fill = if pal.is_light { 0x8E8E9A } else { pal.text_primary };
            let speed_slider = self.render_slider(
                "slider-speed",
                &plugin_id,
                DragSlider::Speed,
                speed_t,
                (0..16)
                    .map(|i| {
                        if i as f32 / 15.0 <= speed_t {
                            c(active_fill)
                        } else {
                            c(pal.bg_track)
                        }
                    })
                    .collect(),
                c(pal.text_secondary),
                cx,
            );

            right_col = right_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2p5()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(pal.text_secondary))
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
                                .child(render_row_header_p(
                                    self.lang.speed(),
                                    format!("{} / {}", state.speed.min(speed_max), speed_max),
                                    pal,
                                ))
                                .child(speed_slider),
                        )
                    })
                    .when(plugin.manifest.capabilities.static_color && plugin.keymap.is_some(), |el| {
                        let is_v2_ctrl = self.v2_mode && self.v2_flags.controls;
                        let active_audio = if self.audio_plugin_id.as_deref() == Some(plugin_id.as_str()) {
                            self.audio_mode
                        } else {
                            None
                        };
                        let pid_off = plugin_id.clone();
                        let pid_eq = plugin_id.clone();
                        let pid_pulse = plugin_id.clone();
                        el.child(
                            div()
                                .pt_2()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(c(pal.text_secondary))
                                        .child(self.lang.t("Audio")),
                                )
                                .child(
                                    crate::views::ui::segment_group_styled(pal, is_v2_ctrl)
                                        .child(
                                            crate::views::ui::segment_item_styled(
                                                "audio-off",
                                                self.lang.t("Off").to_string(),
                                                active_audio.is_none(),
                                                true,
                                                false,
                                                pal,
                                                is_v2_ctrl,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_audio_mode(&pid_off, None, cx);
                                            })),
                                        )
                                        .child(
                                            crate::views::ui::segment_item_styled(
                                                "audio-eq",
                                                self.lang.t("Equalizer").to_string(),
                                                active_audio == Some(crate::audio::AudioMode::Equalizer),
                                                false,
                                                false,
                                                pal,
                                                is_v2_ctrl,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_audio_mode(
                                                    &pid_eq,
                                                    Some(crate::audio::AudioMode::Equalizer),
                                                    cx,
                                                );
                                            })),
                                        )
                                        .child(
                                            crate::views::ui::segment_item_styled(
                                                "audio-pulse",
                                                self.lang.t("Beat").to_string(),
                                                active_audio == Some(crate::audio::AudioMode::Pulse),
                                                false,
                                                true,
                                                pal,
                                                is_v2_ctrl,
                                            )
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_audio_mode(
                                                    &pid_pulse,
                                                    Some(crate::audio::AudioMode::Pulse),
                                                    cx,
                                                );
                                            })),
                                        ),
                                ),
                        )
                    }),
            );
        }

        let mut root = if self.v2_mode && self.v2_flags.device && has_effects {
            let mut row = div()
                .w_full()
                .flex()
                .items_start()
                .gap_6()
                .child(left_col.w_0().flex_1().flex_basis(px(0.)).min_w_0())
                .child(div().w(px(1.)).self_stretch().bg(c(pal.hairline)))
                .child(right_col.w_0().flex_1().flex_basis(px(0.)).min_w_0());
            if let Some(pk) = per_key_block {
                row = row
                    .child(div().w(px(1.)).self_stretch().bg(c(pal.hairline)))
                    .child(pk.w_0().flex_1().flex_basis(px(0.)).min_w_0());
            }
            div().w_full().flex().flex_col().gap_2().child(row)
        } else {
            if let Some(pk) = per_key_block {
                right_col = right_col
                    .child(crate::views::ui::hairline_p(pal))
                    .child(pk);
            }
            let mut stacked = div().flex().flex_col().gap_4().child(left_col);
            if has_effects {
                stacked = stacked
                    .child(crate::views::ui::hairline_p(pal))
                    .child(right_col);
            }
            if let Some(err) = &state.last_error {
                stacked = stacked.child(render_error(err));
            }
            stacked
        };

        let _ = &mut root;
        root
    }

    fn render_sensor_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pal = self.palette();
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

            let active_fill = if pal.is_light { 0x8E8E9A } else { pal.text_primary };
            let dpi_slider = self.render_slider(
                "slider-dpi",
                &plugin_id,
                DragSlider::Dpi,
                t,
                (0..16)
                    .map(|i| {
                        if i as f32 / 15.0 <= t {
                            c(active_fill)
                        } else {
                            c(pal.bg_track)
                        }
                    })
                    .collect(),
                c(pal.text_secondary),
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
                        .rounded(px(theme::RADIUS_CONTROL))
                        .bg(if active {
                            c(pal.segment_active_bg)
                        } else {
                            c(pal.segment_inactive_bg)
                        })
                        .border_1()
                        .border_color(c(pal.hairline_strong))
                        .hover(move |s| {
                            if active {
                                s
                            } else {
                                s.bg(c(pal.bg_elevated_hover))
                            }
                        })
                        .text_xs()
                        .font_weight(if active {
                            gpui::FontWeight::MEDIUM
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(if active {
                            c(pal.segment_active_fg)
                        } else {
                            c(pal.text_secondary)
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
                                    .text_color(c(pal.text_primary))
                                    .child(format!("{}", state.dpi)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(pal.text_muted))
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
                .rounded(px(theme::RADIUS_CONTROL))
                .border_1()
                .border_color(c(pal.hairline_strong))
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
                        c(pal.segment_active_bg)
                    } else {
                        c(pal.segment_inactive_bg)
                    })
                    .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                    .when(i > 0, |el| el.border_l_1().border_color(c(pal.hairline)))
                    .text_xs()
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .text_color(if active {
                        c(pal.segment_active_fg)
                    } else {
                        c(pal.text_secondary)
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

            root = root.child(crate::views::ui::hairline_p(pal)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(render_row_header_p(
                        self.lang.polling_rate(),
                        "Hz".into(),
                        pal,
                    ))
                    .child(seg),
            );
        }

        if let Some(err) = &state.last_error {
            root = root.child(render_error(err));
        }

        root
    }

    fn render_guide_inspector(&self, plugin: &LoadedPlugin) -> impl IntoElement {
        let pal = self.palette();
        let is_v2_dev = self.v2_mode && self.v2_flags.device;
        let lang_code = match self.lang {
            Lang::En => "en",
            Lang::Ru => "ru",
        };
        let key_bg = if pal.is_light {
            0xFFFFFF
        } else {
            pal.bg_elevated
        };

        let mut shortcuts_col: Option<gpui::Div> = None;
        let mut guide_col: Option<gpui::Div> = None;

        if !plugin.manifest.shortcuts.is_empty() {
            let make_sc_row = |sc: &crate::plugin::ShortcutSpec| {
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .gap_2p5()
                    .py_1p5()
                    .border_b_1()
                    .border_color(c(pal.hairline))
                    .child(
                        div()
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(if is_v2_dev {
                                theme::V2_RADIUS_INNER
                            } else {
                                theme::RADIUS_SM
                            }))
                            .bg(c(key_bg))
                            .border_1()
                            .border_color(c(pal.hairline_strong))
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(pal.text_primary))
                            .flex_none()
                            .child(plugin.tr(lang_code, &sc.keys).to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_xs()
                            .text_color(c(pal.text_secondary))
                            .child(plugin.tr(lang_code, &sc.action).to_string()),
                    )
            };

            let list = if is_v2_dev {
                // 2 компактные подколонки — все сочетания влезают без скролла
                let mut grid = div().flex().flex_col();
                for chunk in plugin.manifest.shortcuts.chunks(2) {
                    let mut row = div().w_full().flex().gap_4();
                    for sc in chunk {
                        row = row.child(
                            make_sc_row(sc)
                                .w_0()
                                .flex_1()
                                .flex_basis(px(0.))
                                .min_w_0(),
                        );
                    }
                    for _ in chunk.len()..2 {
                        row = row.child(div().w_0().flex_1().flex_basis(px(0.)));
                    }
                    grid = grid.child(row);
                }
                grid
            } else {
                let mut l = div().flex().flex_col();
                for sc in &plugin.manifest.shortcuts {
                    l = l.child(make_sc_row(sc));
                }
                l
            };

            shortcuts_col = Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(pal.text_secondary))
                            .child(self.lang.shortcuts()),
                    )
                    .child(list),
            );
        }

        if !plugin.manifest.guide.is_empty() {
            let mut sections = if is_v2_dev {
                div().flex().flex_col()
            } else {
                div().flex().flex_col().gap_2p5()
            };
            for (i, g) in plugin.manifest.guide.iter().enumerate() {
                if is_v2_dev {
                    sections = sections.child(
                        div()
                            .py_2p5()
                            .when(i > 0, |el| el.border_t_1().border_color(c(pal.hairline)))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(c(pal.text_primary))
                                    .child(plugin.tr(lang_code, &g.title).to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(pal.text_secondary))
                                    .child(plugin.tr(lang_code, &g.text).to_string()),
                            ),
                    );
                } else {
                    sections = sections.child(
                        div()
                            .p_3()
                            .rounded(px(theme::RADIUS_CARD))
                            .bg(c(pal.bg_elevated))
                            .border_1()
                            .border_color(c(pal.hairline))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(c(pal.text_primary))
                                    .child(plugin.tr(lang_code, &g.title).to_string()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(pal.text_secondary))
                                    .child(plugin.tr(lang_code, &g.text).to_string()),
                            ),
                    );
                }
            }

            guide_col = Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(pal.text_secondary))
                            .child(self.lang.connection()),
                    )
                    .child(sections),
            );
        }

        if is_v2_dev && shortcuts_col.is_some() && guide_col.is_some() {
            div()
                .w_full()
                .flex()
                .items_start()
                .gap_8()
                .child(shortcuts_col.unwrap().w_0().flex_1().flex_basis(px(0.)).min_w_0())
                .child(div().w(px(1.)).self_stretch().bg(c(pal.hairline)))
                .child(guide_col.unwrap().w_0().flex_1().flex_basis(px(0.)).min_w_0())
        } else {
            let mut root = div().flex().flex_col().gap_5();
            if let Some(s) = shortcuts_col {
                root = root.child(s);
            }
            if let Some(g) = guide_col {
                root = root.child(g);
            }
            root
        }
    }

    fn render_device_settings_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let pal = self.palette();
        let plugin_id = plugin.manifest.id.clone();
        let caps = &plugin.manifest.capabilities;
        let is_v2_dev = self.v2_mode && self.v2_flags.device;
        let card_bg = if pal.is_light { 0xFFFFFF } else { 0x1A1A20 };
        let card_border = if pal.is_light {
            ca(0x18181B, 18)
        } else {
            ca(0xFFFFFF, 18)
        };

        let mut left_col = div().flex().flex_col().gap_3();
        let mut right_col = div().flex().flex_col().gap_2p5();
        let has_left = caps.reset_device;

        if !caps.sleep_options.is_empty() {
            let grid = if is_v2_dev {
                let cols = if has_left { 3 } else { 5 };
                let mut g = div().flex().flex_col().gap_2();
                for chunk in caps.sleep_options.chunks(cols) {
                    let mut row = div().w_full().flex().gap_2();
                    for &secs in chunk {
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

                        let cell = div()
                            .id(gpui::SharedString::from(format!("sleep-{secs}")))
                            .w_0()
                            .flex_1()
                            .flex_basis(px(0.))
                            .h(px(32.))
                            .rounded(px(theme::V2_RADIUS_CONTROL))
                            .bg(if active {
                                c(if pal.is_light { 0xFFFFFF } else { 0x2A2A33 })
                            } else if pal.is_light {
                                ca(0x18181B, 10)
                            } else {
                                ca(0xFFFFFF, 8)
                            })
                            .border_1()
                            .border_color(if active {
                                if pal.is_light {
                                    ca(0x18181B, 34)
                                } else {
                                    ca(0xFFFFFF, 34)
                                }
                            } else {
                                ca(0x000000, 0)
                            })
                            .hover(move |st| {
                                if active {
                                    st
                                } else {
                                    st.bg(if pal.is_light {
                                        ca(0xFFFFFF, 175)
                                    } else {
                                        ca(0xFFFFFF, 20)
                                    })
                                    .text_color(c(pal.text_primary))
                                }
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .px_1p5()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_xs()
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                c(pal.text_primary)
                            } else {
                                c(pal.text_secondary)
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

                        row = row.child(cell);
                    }
                    for _ in chunk.len()..cols {
                        row = row.child(div().w_0().flex_1().flex_basis(px(0.)));
                    }
                    g = g.child(row);
                }
                g
            } else {
                let mut g = div()
                    .flex()
                    .flex_col()
                    .rounded(px(theme::RADIUS_CONTROL))
                    .overflow_hidden()
                    .border_1()
                    .border_color(c(pal.hairline_strong));

                for (row_idx, chunk) in caps.sleep_options.chunks(3).enumerate() {
                    let mut row = div().flex();
                    if row_idx > 0 {
                        row = row.border_t_1().border_color(c(pal.hairline));
                    }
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
                            .w_0()
                            .flex_1()
                            .flex_basis(px(0.))
                            .h(px(28.))
                            .bg(if active {
                                c(pal.segment_active_bg)
                            } else {
                                c(pal.segment_inactive_bg)
                            })
                            .hover(move |st| {
                                if active {
                                    st
                                } else {
                                    st.bg(c(pal.bg_elevated_hover))
                                        .text_color(c(pal.text_primary))
                                }
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .px_1p5()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_xs()
                            .font_weight(if active {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                c(pal.segment_active_fg)
                            } else {
                                c(pal.text_secondary)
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
                            cell = cell.border_l_1().border_color(c(pal.hairline));
                        }
                        row = row.child(cell);
                    }
                    for _ in chunk.len()..3 {
                        row = row.child(
                            div()
                                .w_0()
                                .flex_1()
                                .flex_basis(px(0.))
                                .border_l_1()
                                .border_color(c(pal.hairline))
                                .bg(c(pal.segment_inactive_bg)),
                        );
                    }
                    g = g.child(row);
                }
                g
            };

            right_col = right_col.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(c(pal.text_secondary))
                                    .child(self.lang.t("Sleep timeout")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(pal.text_muted))
                                    .child(self.lang.t(
                                        "Applies to wireless mode (2.4 GHz / Bluetooth)",
                                    )),
                            ),
                    )
                    .child(grid),
            );
        }

        if caps.reset_device {
            let pid = plugin_id.clone();
            left_col = left_col.child(
                div()
                    .p_3p5()
                    .rounded(px(12.))
                    .bg(c(card_bg))
                    .border_1()
                    .border_color(card_border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(pal.text_primary))
                            .child(self.lang.t("Factory reset")),
                    )
                    .child(
                        div()
                            .id("device-reset-btn")
                            .h(px(28.))
                            .px_4()
                            .rounded_full()
                            .bg(ca(0xEF4444, if pal.is_light { 18 } else { 26 }))
                            .border_1()
                            .border_color(ca(0xEF4444, 65))
                            .hover(|s| {
                                s.bg(c(0xDC2626))
                                    .border_color(c(0xDC2626))
                                    .text_color(c(0xFFFFFF))
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .px_1p5()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(c(if pal.is_light { 0xDC2626 } else { 0xFCA5A5 }))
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

        let mut root = if is_v2_dev && !caps.sleep_options.is_empty() && has_left {
            div()
                .w_full()
                .flex()
                .items_start()
                .gap_8()
                .child(left_col.w_0().flex_1().flex_basis(px(0.)).min_w_0())
                .child(div().w(px(1.)).self_stretch().bg(c(pal.hairline)))
                .child(right_col.w_0().flex_1().flex_basis(px(0.)).min_w_0())
        } else if is_v2_dev && !caps.sleep_options.is_empty() {
            div()
                .w_full()
                .flex()
                .justify_center()
                .child(right_col.w_full().max_w(px(640.)))
        } else {
            let mut stacked = div().flex().flex_col().gap_4();
            if has_left {
                stacked = stacked.child(left_col);
            }
            if !caps.sleep_options.is_empty() {
                stacked = stacked.child(right_col);
            }
            stacked
        };

        if !is_v2_dev {
            if let Some(err) = &state.last_error {
                root = root.child(render_error(err));
            }
        }

        root
    }

    fn render_info_inspector(
        &self,
        plugin: &LoadedPlugin,
        state: &crate::driver::DeviceState,
    ) -> gpui::AnyElement {
        let pal = self.palette();
        let is_wireless = state.connected
            && state.connection_mode == crate::driver::ConnectionMode::Radio24Ghz
            && plugin.manifest.wireless_vendor_id.is_some();
        let (active_vid, active_pids) = if is_wireless {
            let vid = plugin.manifest.wireless_vendor_id.unwrap_or(plugin.manifest.vendor_id);
            let pids = plugin
                .manifest
                .wireless_product_ids
                .iter()
                .map(|p| format!("0x{p:04X}"))
                .collect::<Vec<_>>()
                .join(", ");
            (vid, pids)
        } else {
            let pids = plugin
                .manifest
                .product_ids
                .iter()
                .map(|p| format!("0x{p:04X}"))
                .collect::<Vec<_>>()
                .join(", ");
            (plugin.manifest.vendor_id, pids)
        };

        let cols = if self.v2_mode && self.v2_flags.device { 2 } else { 1 };
        if cols == 1 {
            return div()
                .flex()
                .flex_col()
                .gap_4()
                .child(render_kv_p("ID", &plugin.manifest.id, pal))
                .child(render_kv_p(
                    self.lang.kind(),
                    plugin.manifest.kind.label_for(self.lang),
                    pal,
                ))
                .child(render_kv_p("VID", &format!("0x{active_vid:04X}"), pal))
                .child(render_kv_p("PID", &active_pids, pal))
                .child(render_kv_p(
                    self.lang.connection(),
                    if state.connected {
                        state.connection_mode.label()
                    } else {
                        self.lang.offline()
                    },
                    pal,
                ))
                .into_any_element();
        }

        let make_row = |k: &str, v: String, dot: Option<u32>| {
            div()
                .flex()
                .justify_between()
                .items_center()
                .py_3()
                .border_b_1()
                .border_color(c(pal.hairline))
                .child(
                    div()
                        .text_xs()
                        .text_color(c(pal.text_muted))
                        .child(k.to_string()),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(c(pal.text_primary))
                        .when_some(dot, |el, col| {
                            el.child(div().size(px(6.)).rounded_full().bg(c(col)))
                        })
                        .child(v),
                )
        };

        let status_dot = Some(if state.connected {
            theme::STATUS_ONLINE
        } else {
            theme::STATUS_OFFLINE
        });

        let left_col = div()
            .w_0()
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .pb_2()
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(c(pal.text_secondary))
                    .child(self.lang.t("Device")),
            )
            .child(make_row("ID", plugin.manifest.id.clone(), None))
            .child(make_row(
                self.lang.kind(),
                plugin.manifest.kind.label_for(self.lang).to_string(),
                None,
            ))
            .child(make_row(
                self.lang.connection(),
                if state.connected {
                    state.connection_mode.label().to_string()
                } else {
                    self.lang.offline().to_string()
                },
                status_dot,
            ));

        let right_col = div()
            .w_0()
            .flex_1()
            .flex_basis(px(0.))
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .pb_2()
                    .text_xs()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(c(pal.text_secondary))
                    .child("HID"),
            )
            .child(make_row("VID", format!("0x{active_vid:04X}"), None))
            .child(make_row("PID", active_pids, None));

        div()
            .w_full()
            .flex()
            .items_start()
            .gap_8()
            .child(left_col)
            .child(div().w(px(1.)).self_stretch().bg(c(pal.hairline)))
            .child(right_col)
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_slider(
        &self,
        id: &'static str,
        plugin_id: &str,
        slider: DragSlider,
        value_01: f32,
        stops: Vec<gpui::Rgba>,
        _thumb_border: gpui::Rgba,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let pal = self.palette();
        let slot = self.slider_bounds.slot(slider);
        let pid = plugin_id.to_string();
        let clamped = value_01.clamp(0.0, 1.0);
        let measured: f32 = slot.get().size.width.into();
        let track_width = if measured > 20.0 {
            measured
        } else {
            INSPECTOR_WIDTH - INSPECTOR_PAD_X * 2.0
        };
        let is_v2_slider = self.v2_mode && self.v2_flags.sliders;
        if !is_v2_slider {
            let thumb_size = 13.0_f32;
            let thumb_x = (track_width - thumb_size) * clamped;
            let mut bar = div()
                .w_full()
                .h(px(4.))
                .rounded_full()
                .overflow_hidden()
                .flex();
            for stop in stops {
                bar = bar.child(div().flex_1().h_full().bg(stop));
            }
            return div()
                .id(id)
                .relative()
                .w_full()
                .h(px(20.))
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
                        .border_color(if pal.is_light {
                            ca(0x18181B, 55)
                        } else {
                            ca(0xFFFFFF, 90)
                        })
                        .shadow(theme::shadow_control(pal)),
                )
                .into_any_element();
        }

        // V2 слайдер: универсальный круглый пилюльный трек 8px + круглая тактильная ручка 18px
        let bar_h = 7.0_f32;
        let thumb_size = 16.0_f32;
        let thumb_x = (track_width - thumb_size) * clamped;

        let is_color_axis = matches!(
            slider,
            DragSlider::Hue | DragSlider::Saturation | DragSlider::Value
        );

        let mut fill = div().size_full().flex();
        for stop in stops {
            fill = fill.child(div().flex_1().h_full().bg(stop));
        }

        let bar = if is_color_axis {
            div()
                .relative()
                .w_full()
                .h(px(bar_h))
                .rounded_full()
                .overflow_hidden()
                .border_1()
                .border_color(if pal.is_light {
                    ca(0x18181B, 28)
                } else {
                    ca(0xFFFFFF, 26)
                })
                .child(fill)
        } else {
            let fill_w = (track_width * clamped).max(0.0);
            let active_bg = if pal.is_light { 0x52525B } else { 0xF5F5F7 };
            let tray_bg = if pal.is_light {
                ca(0x18181B, 22)
            } else {
                ca(0xFFFFFF, 24)
            };
            div()
                .relative()
                .w_full()
                .h(px(bar_h))
                .rounded_full()
                .overflow_hidden()
                .bg(tray_bg)
                .when(fill_w > 0.5, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left_0()
                            .top_0()
                            .bottom_0()
                            .w(px(fill_w))
                            .rounded_full()
                            .bg(c(active_bg)),
                    )
                })
        };

        let indicator = div()
            .absolute()
            .left(px(thumb_x))
            .size(px(thumb_size))
            .rounded_full()
            .bg(c(0xFFFFFF))
            .border_1()
            .border_color(if pal.is_light {
                ca(0x18181B, 38)
            } else {
                ca(0xFFFFFF, 90)
            })
            .shadow(theme::shadow_control(pal));

        div()
            .id(id)
            .relative()
            .w_full()
            .h(px(19.))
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
            .child(indicator)
            .into_any_element()
    }
    fn render_device_v2(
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
                .text_color(c(self.palette().text_muted))
                .child(self.lang.plugin_not_found());
        };

        let pal = self.palette();
        let state = self.manager.state_of(plugin_id);
        let caps = &plugin.manifest.capabilities;
        let max_b = caps.brightness_max.unwrap_or(9);

        let make_pill_tab = |id: &'static str, label: &'static str, tab: DeviceTab, active: bool| {
            div()
                .id(id)
                .h(px(28.))
                .px_3p5()
                .rounded_full()
                .bg(if active {
                    c(pal.segment_active_bg)
                } else {
                    ca(0x000000, 0)
                })
                .hover(move |s| {
                    if active {
                        s
                    } else {
                        s.bg(c(pal.bg_elevated_hover))
                    }
                })
                .flex()
                .items_center()
                .text_xs()
                .font_weight(if active {
                    gpui::FontWeight::MEDIUM
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active {
                    c(pal.segment_active_fg)
                } else {
                    c(pal.text_secondary)
                })
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.set_tab(tab, cx)))
                .child(label)
        };

        let mut tab_bar = div()
            .flex()
            .items_center()
            .gap_1()
            .p_1()
            .rounded_full()
            .bg(c(pal.bg_app))
            .border_1()
            .border_color(c(pal.hairline));

        if caps.has_lighting() {
            tab_bar = tab_bar.child(make_pill_tab(
                "v2-tab-light",
                self.lang.tab_lighting(),
                DeviceTab::Lighting,
                active_tab == DeviceTab::Lighting,
            ));
        }
        if caps.has_dpi() || !caps.polling_rates.is_empty() {
            tab_bar = tab_bar.child(make_pill_tab(
                "v2-tab-sensor",
                self.lang.tab_sensor(),
                DeviceTab::Sensor,
                active_tab == DeviceTab::Sensor,
            ));
        }
        if !caps.sleep_options.is_empty() || caps.reset_device {
            tab_bar = tab_bar.child(make_pill_tab(
                "v2-tab-settings",
                self.lang.t("Settings"),
                DeviceTab::Settings,
                active_tab == DeviceTab::Settings,
            ));
        }
        if !plugin.manifest.shortcuts.is_empty() || !plugin.manifest.guide.is_empty() {
            tab_bar = tab_bar.child(make_pill_tab(
                "v2-tab-guide",
                self.lang.tab_guide(),
                DeviceTab::Guide,
                active_tab == DeviceTab::Guide,
            ));
        }
        tab_bar = tab_bar.child(make_pill_tab(
            "v2-tab-info",
            self.lang.tab_info(),
            DeviceTab::Info,
            active_tab == DeviceTab::Info,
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

        let ease = 1.0 - (1.0 - self.tab_anim).powi(3);
        let slide_y = (1.0 - ease) * 8.0;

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

        let mut stage_wrap = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .px_8()
            .py_2();
        if caps.static_color && active_tab == DeviceTab::Lighting && state.effect_id == 21 {
            if let Some(keymap) = plugin.keymap.as_ref() {
                let is_wide = plugin.manifest.kind == DeviceKind::Keyboard;
                let (w, h) = if is_wide {
                    // Точно совпадает с render_device_preview(..., true, ...) чтобы клавиатура не прыгала!
                    (720.0_f32, 300.0_f32)
                } else {
                    (220.0_f32, 300.0_f32)
                };
                let mut key_overlay = div().relative().w(px(w)).h(px(h)).child(preview);
                let brush = state.color;
                let key_colors = self.per_key_colors.get(plugin_id);
                for k in &keymap.keys {
                    let led = k.led;
                    let x1 = k.x1 / keymap.ref_width * w;
                    let y1 = k.y1 / keymap.ref_height * h;
                    let kw = (k.x2 - k.x1) / keymap.ref_width * w;
                    let kh = (k.y2 - k.y1) / keymap.ref_height * h;
                    let pid_l = plugin_id.to_string();
                    let pid_r = plugin_id.to_string();
                    let pid_move = plugin_id.to_string();
                    let active_col = key_colors.and_then(|m| m.get(&led).copied());
                    key_overlay = key_overlay.child(
                        div()
                            .id(gpui::SharedString::from(format!("v2-key-hit-{led}")))
                            .absolute()
                            .left(px(x1))
                            .top(px(y1))
                            .w(px(kw))
                            .h(px(kh))
                            .cursor_pointer()
                            .border_1()
                            .border_color(if active_col.is_some() {
                                ca(0xFFFFFF, 40)
                            } else {
                                ca(0xFFFFFF, 0)
                            })
                            .hover(|s| s.border_color(ca(0xFFFFFF, 160)))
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
                                    this.paint_drag = Some((pid_r.clone(), Rgb::new(0, 0, 0)));
                                    this.paint_key(&pid_r, led, Rgb::new(0, 0, 0), cx);
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if let Some((ref dpid, col)) = this.paint_drag.clone() {
                                    if dpid == &pid_move {
                                        this.paint_key(dpid, led, col, cx);
                                    }
                                }
                            })),
                    );
                }
                stage_wrap = stage_wrap.child(key_overlay);
            } else {
                stage_wrap = stage_wrap.child(preview);
            }
        } else {
            stage_wrap = stage_wrap.child(preview);
        }

        // Верхняя полоса вкладок (в едином ритме с доком V2 Home) —
        // освобождает +48px снизу, чтобы все слайдеры, эффекты и свотчи влезали без скролла!
        let top_tabs = div()
            .w_full()
            .px_6()
            .pt_3()
            .pb_0()
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(tab_bar);

        // Нижняя горизонтальная палуба управления (ровные отступы и баланс с клавиатурой)
        let deck = div()
            .w_full()
            .h(px(328.))
            .flex_shrink_0()
            .bg(c(pal.bg_inspector))
            .border_t_1()
            .border_color(c(pal.hairline))
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .id("v2-deck-scroll")
                    .track_scroll(&self.inspector_scroll)
                    .flex_1()
                    .w_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .items_center()
                    .px_6()
                    .py_3p5()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1100.))
                            .relative()
                            .top(px(slide_y))
                            .opacity(ease)
                            .child(body),
                    ),
            );

        let stage_wrap = stage_wrap.relative().when_some(state.last_error.clone(), |el, err| {
            el.child(
                div()
                    .absolute()
                    .bottom_3()
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .px_6()
                    .child(
                        div()
                            .max_w(px(680.))
                            .px_3p5()
                            .py_2()
                            .rounded(px(theme::V2_RADIUS_CONTROL))
                            .bg(c(if pal.is_light { 0xFEF2F2 } else { 0x2A181A }))
                            .border_1()
                            .border_color(ca(0xEF4444, if pal.is_light { 75 } else { 95 }))
                            .shadow(theme::shadow_elevated(pal))
                            .text_xs()
                            .text_color(c(if pal.is_light { 0xDC2626 } else { 0xFCA5A5 }))
                            .child(err),
                    ),
            )
        });

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(top_tabs)
            .child(stage_wrap)
            .child(deck)
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.palette();
        let ease = 1.0 - (1.0 - self.tab_anim).powi(3);
        let slide_y = (1.0 - ease) * 14.0;
        let is_v2 = self.v2_mode && self.v2_flags.controls;
        let card_radius = if is_v2 {
            theme::V2_RADIUS_CARD
        } else {
            theme::RADIUS_CONTROL
        };

        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .px_8()
            .child(
                div()
                    .w(px(400.))
                    .p_7()
                    .relative()
                    .top(px(slide_y))
                    .opacity(ease)
                    .rounded(px(card_radius))
                    .bg(c(pal.bg_inspector))
                    .border_1()
                    .border_color(c(pal.hairline))
                    .when(is_v2, |el| el.shadow(theme::shadow_elevated(pal)))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_6()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2p5()
                            .child(img("kroma.png").size(px(56.)).rounded(px(14.)))
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(c(pal.text_primary))
                                    .child("kroma"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(c(pal.text_muted))
                                    .text_center()
                                    .child(self.lang.t(
                                        "Control lighting and settings for your devices",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(c(pal.text_secondary))
                                            .child(self.lang.t("Language")),
                                    )
                                    .child(
                                        crate::views::ui::segment_group_styled(pal, is_v2)
                                            .child(
                                                crate::views::ui::segment_item_styled(
                                                    "welcome-lang-en",
                                                    "English".into(),
                                                    self.lang == Lang::En,
                                                    true,
                                                    false,
                                                    pal,
                                                    is_v2,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.set_lang(Lang::En, cx);
                                                })),
                                            )
                                            .child(
                                                crate::views::ui::segment_item_styled(
                                                    "welcome-lang-ru",
                                                    "Русский".into(),
                                                    self.lang == Lang::Ru,
                                                    false,
                                                    true,
                                                    pal,
                                                    is_v2,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.set_lang(Lang::Ru, cx);
                                                })),
                                            ),
                                    ),
                            )
                            .child(crate::views::ui::hairline_p(pal))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(c(pal.text_secondary))
                                            .child(self.lang.t("Theme")),
                                    )
                                    .child(
                                        crate::views::ui::segment_group_styled(pal, is_v2)
                                            .child(
                                                crate::views::ui::segment_item_styled(
                                                    "welcome-theme-dark",
                                                    self.lang.t("Dark").to_string(),
                                                    !self.v2_flags.light_theme,
                                                    true,
                                                    false,
                                                    pal,
                                                    is_v2,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.v2_flags.light_theme = false;
                                                    cx.notify();
                                                })),
                                            )
                                            .child(
                                                crate::views::ui::segment_item_styled(
                                                    "welcome-theme-light",
                                                    self.lang.t("Light").to_string(),
                                                    self.v2_flags.light_theme,
                                                    false,
                                                    true,
                                                    pal,
                                                    is_v2,
                                                )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.v2_flags.light_theme = true;
                                                    cx.notify();
                                                })),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("welcome-start-btn")
                            .w_full()
                            .h(px(36.))
                            .rounded(px(if is_v2 {
                                theme::V2_RADIUS_CONTROL
                            } else {
                                theme::RADIUS_CONTROL
                            }))
                            .bg(c(pal.segment_active_bg))
                            .hover(|s| s.opacity(0.9))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(c(pal.segment_active_fg))
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.onboarding_done = true;
                                this.tab_anim = 0.0;
                                this.last_tick = Instant::now();
                                this.save_config();
                                cx.notify();
                            }))
                            .child(self.lang.t("Get started")),
                    ),
            )
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = self.palette();
        let ease = 1.0 - (1.0 - self.tab_anim).powi(3);
        let config_path = config_dir()
            .map(|d| d.join("config.toml").display().to_string())
            .unwrap_or_else(|| "config.toml".into());
        let plugins_path = self.plugins_dir.display().to_string();
        let registry_count = self.registry_entries.len();
        let available_count = self.available_plugins.len();

        let is_v2_ctrl = self.v2_mode && self.v2_flags.controls;
        let segmented_btn = |id: &'static str, label: String, active: bool, is_left: bool| {
            crate::views::ui::segment_item_styled(id, label, active, is_left, !is_left, pal, is_v2_ctrl)
        };

        let lang_toggle = crate::views::ui::segment_group_styled(pal, is_v2_ctrl)
            .child(
                segmented_btn("lang-en", "English".into(), self.lang == Lang::En, true)
                    .on_click(cx.listener(|this, _, _, cx| this.set_lang(Lang::En, cx))),
            )
            .child(
                segmented_btn("lang-ru", "Русский".into(), self.lang == Lang::Ru, false)
                    .on_click(cx.listener(|this, _, _, cx| this.set_lang(Lang::Ru, cx))),
            );

        let autostart_on = self.autostart_enabled;
        let autostart_toggle = crate::views::ui::segment_group_styled(pal, is_v2_ctrl)
            .child(
                segmented_btn(
                    "autostart-off",
                    self.lang.t("Off").to_string(),
                    !autostart_on,
                    true,
                )
                .on_click(cx.listener(|this, _, _, cx| this.set_autostart(false, cx))),
            )
            .child(
                segmented_btn(
                    "autostart-on",
                    self.lang.t("On").to_string(),
                    autostart_on,
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| this.set_autostart(true, cx))),
            );

        let section_label = |text: &'static str| {
            div()
                .text_xs()
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(c(pal.text_muted))
                .child(self.lang.t(text))
        };

        let registry_subtitle = if !crate::registry::REGISTRY_ENABLED {
            self.lang.t("Temporarily disabled").to_string()
        } else if self.registry_refreshing {
            self.lang.t("Updating...").to_string()
        } else if available_count > 0 {
            format!(
                "{} · {} {}",
                registry_count,
                available_count,
                self.lang.t("available")
            )
        } else {
            format!("{} {}", registry_count, self.lang.t("in catalog"))
        };

        let slide_y = (1.0 - ease) * 8.0;
        let plugins_count = self.plugins.len();
        let active_profile = self
            .active_profile_name
            .clone()
            .unwrap_or_else(|| "Default".to_string());

        let sidebar = div()
            .w(px(INSPECTOR_WIDTH))
            .bg(c(pal.bg_inspector))
            .border_r_1()
            .border_color(c(pal.hairline))
            .px(px(INSPECTOR_PAD_X))
            .py_6()
            .flex()
            .flex_col()
            .justify_between()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_5()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                img("kroma.png")
                                    .size(px(34.))
                                    .flex_shrink_0()
                                    .rounded(px(theme::RADIUS_CONTROL)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(c(pal.text_primary))
                                                    .child("kroma"),
                                            )
                                            .child(
                                                div()
                                                    .id("v1-version-badge")
                                                    .px_1p5()
                                                    .py_0p5()
                                                    .rounded(px(theme::RADIUS_SM))
                                                    .bg(c(pal.bg_elevated))
                                                    .border_1()
                                                    .border_color(c(pal.hairline))
                                                    .text_xs()
                                                    .text_color(c(pal.text_secondary))
                                                    .cursor_pointer()
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.tap_version_badge(cx);
                                                    }))
                                                    .child(format!(
                                                        "v{}",
                                                        env!("CARGO_PKG_VERSION")
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(c(pal.text_muted))
                                            .child(self.lang.t("Preferences, plugins and local storage")),
                                    ),
                            ),
                    )
                    .child(crate::views::ui::hairline_p(pal))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(render_row_header_p(
                                self.lang.t("Plugins"),
                                format!("{} {}", plugins_count, self.lang.t("installed")),
                                pal,
                            ))
                            .child(render_row_header_p(
                                self.lang.t("Profile"),
                                active_profile,
                                pal,
                            ))
                            .when(crate::registry::REGISTRY_ENABLED, |el| {
                                el.child(render_row_header_p(
                                    self.lang.t("Plugin registry"),
                                    format!("{} {}", registry_count, self.lang.t("in catalog")),
                                    pal,
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(crate::views::ui::hairline_p(pal))
                    .child(
                        div()
                            .pt_1()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(c(pal.text_muted))
                            .child("Rust · GPUI")
                            .child(
                                div()
                                    .id("settings-open-github")
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .text_color(c(pal.text_secondary))
                                    .hover(move |s| s.text_color(c(pal.text_primary)))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, _| {
                                        this.open_url("https://github.com/mun-chii/kroma");
                                    }))
                                    .child("GitHub")
                                    .child(icon("chevron-right", 11.0, pal.text_muted)),
                            ),
                    ),
            );

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .child(sidebar)
            .child(
                div()
                    .id("settings-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .px_10()
                    .pt(px(theme::PAGE_PAD_TOP))
                    .pb_10()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .w_full()
                            .max_w(px(620.))
                            .relative()
                            .top(px(slide_y))
                            .opacity(ease)
                            .flex()
                            .flex_col()
                            .gap_6()
                            // Общие
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(section_label("General"))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(c(pal.text_primary))
                                                            .child(self.lang.t("Language")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(c(pal.text_muted))
                                                            .child(self.lang.t("Applies immediately")),
                                                    ),
                                            )
                                            .child(lang_toggle),
                                    )
                                    .child(crate::views::ui::hairline_p(pal))
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(c(pal.text_primary))
                                                    .child(self.lang.t("Theme")),
                                            )
                                            .child(
                                                crate::views::ui::segment_group_styled(pal, is_v2_ctrl)
                                                    .child(
                                                        crate::views::ui::segment_item_styled(
                                                            "v1-theme-dark",
                                                            self.lang.t("Dark").to_string(),
                                                            !self.v2_flags.light_theme,
                                                            true,
                                                            false,
                                                            pal,
                                                            is_v2_ctrl,
                                                        )
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.v2_flags.light_theme = false;
                                                            this.save_config();
                                                            cx.notify();
                                                        })),
                                                    )
                                                    .child(
                                                        crate::views::ui::segment_item_styled(
                                                            "v1-theme-light",
                                                            self.lang.t("Light").to_string(),
                                                            self.v2_flags.light_theme,
                                                            false,
                                                            true,
                                                            pal,
                                                            is_v2_ctrl,
                                                        )
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.v2_flags.light_theme = true;
                                                            this.save_config();
                                                            cx.notify();
                                                        })),
                                                    ),
                                            ),
                                    )
                                    .child(crate::views::ui::hairline_p(pal))
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(c(pal.text_primary))
                                                            .child(self.lang.t("Launch at startup")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(c(pal.text_muted))
                                                            .child(self.lang.t(
                                                                "Start kroma in the tray on sign-in",
                                                            )),
                                                    ),
                                            )
                                            .child(autostart_toggle),
                                    )
                                    .child(crate::views::ui::hairline_p(pal))
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(c(pal.text_primary))
                                                            .child(self.lang.t("Close button")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(c(pal.text_muted))
                                                            .child(self.lang.t(
                                                                "Action when clicking the window close button",
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                crate::views::ui::segment_group_styled(pal, is_v2_ctrl)
                                                    .child(
                                                        crate::views::ui::segment_item_styled(
                                                            "close-act-ask",
                                                            self.lang.t("Ask").to_string(),
                                                            self.close_action == CloseAction::Ask,
                                                            true,
                                                            false,
                                                            pal,
                                                            is_v2_ctrl,
                                                        )
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_close_action(
                                                                CloseAction::Ask,
                                                                cx,
                                                            );
                                                        })),
                                                    )
                                                    .child(
                                                        crate::views::ui::segment_item_styled(
                                                            "close-act-min",
                                                            self.lang.t("Tray").to_string(),
                                                            self.close_action
                                                                == CloseAction::Minimize,
                                                            false,
                                                            false,
                                                            pal,
                                                            is_v2_ctrl,
                                                        )
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_close_action(
                                                                CloseAction::Minimize,
                                                                cx,
                                                            );
                                                        })),
                                                    )
                                                    .child(
                                                        crate::views::ui::segment_item_styled(
                                                            "close-act-quit",
                                                            self.lang.t("Quit").to_string(),
                                                            self.close_action == CloseAction::Quit,
                                                            false,
                                                            true,
                                                            pal,
                                                            is_v2_ctrl,
                                                        )
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.set_close_action(
                                                                CloseAction::Quit,
                                                                cx,
                                                            );
                                                        })),
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    // Плагины и данные
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(section_label("Plugins & Storage"))
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(c(pal.text_primary))
                                                            .child(self.lang.t("Plugins folder")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(c(pal.text_muted))
                                                            .overflow_hidden()
                                                            .text_ellipsis()
                                                            .child(plugins_path),
                                                    ),
                                            )
                                            .child(
                                                crate::views::ui::button_styled("settings-open-plugins", pal, is_v2_ctrl)
                                                    .flex_shrink_0()
                                                    .text_color(c(pal.text_primary))
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.open_plugins_folder();
                                                    }))
                                                    .child(self.lang.t("Open folder")),
                                            ),
                                    )
                                    .when(crate::registry::REGISTRY_ENABLED, |el| {
                                        el.child(crate::views::ui::hairline_p(pal)).child(
                                            div()
                                                .py_3()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_4()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .child(
                                                            div()
                                                                .text_sm()
                                                                .text_color(c(pal.text_primary))
                                                                .child(
                                                                    self.lang.t("Plugin registry"),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(c(pal.text_muted))
                                                                .child(registry_subtitle),
                                                        ),
                                                )
                                                .child(
                                                    crate::views::ui::button_styled("settings-refresh-registry", pal, is_v2_ctrl)
                                                        .gap_1p5()
                                                        .flex_shrink_0()
                                                        .text_color(if self.registry_refreshing {
                                                            c(pal.text_muted)
                                                        } else {
                                                            c(pal.text_primary)
                                                        })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.refresh_registry(cx);
                                                        }))
                                                        .child(
                                                            svg()
                                                                .path("icons/refresh-cw.svg")
                                                                .size(px(12.))
                                                                .text_color(
                                                                    if self.registry_refreshing {
                                                                        c(pal.text_muted)
                                                                    } else {
                                                                        c(pal.text_secondary)
                                                                    },
                                                                ),
                                                        )
                                                        .child(self.lang.t("Refresh")),
                                                ),
                                        )
                                    })
                                    .child(crate::views::ui::hairline_p(pal))
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .gap_0p5()
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(c(pal.text_primary))
                                                            .child(self.lang.t("Config file")),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_xs()
                                                            .text_color(c(pal.text_muted))
                                                            .overflow_hidden()
                                                            .text_ellipsis()
                                                            .child(config_path),
                                                    ),
                                            )
                                            .child(
                                                crate::views::ui::button_styled("settings-open-config", pal, is_v2_ctrl)
                                                    .flex_shrink_0()
                                                    .text_color(c(pal.text_primary))
                                                    .on_click(cx.listener(|this, _, _, _| {
                                                        this.open_config_folder();
                                                    }))
                                                    .child(self.lang.t("Open folder")),
                                            ),
                                    )
                                    .child(crate::views::ui::hairline_p(pal))
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(c(pal.text_primary))
                                                    .child(self.lang.t("Reload packs")),
                                            )
                                            .child(
                                                crate::views::ui::button_styled("settings-reload-packs", pal, is_v2_ctrl)
                                                    .flex_shrink_0()
                                                    .text_color(c(pal.text_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.reload_plugins(cx);
                                                    }))
                                                    .child(self.lang.t("Reload")),
                                            ),
                                    )
                                    .child(crate::views::ui::hairline_p(pal))
                                    .child(
                                        div()
                                            .py_3()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_4()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .text_color(c(pal.text_primary))
                                                    .child(self.lang.t("Welcome screen")),
                                            )
                                            .child(
                                                crate::views::ui::button_styled("settings-show-welcome", pal, is_v2_ctrl)
                                                    .flex_shrink_0()
                                                    .text_color(c(pal.text_primary))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.onboarding_done = false;
                                                        this.tab_anim = 0.0;
                                                        this.last_tick = Instant::now();
                                                        cx.notify();
                                                    }))
                                                    .child(self.lang.t("Show")),
                                            ),
                                    ),
                            ),
                    ),
            ),
            )
    }

}

#[cfg(has_v2)]
include!("v2_private.rs");

impl Render for KromaApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.advance_animations() {
            window.request_animation_frame();
        }
        let pal = self.palette();
        let body = if !self.onboarding_done {
            self.render_welcome(cx).into_any_element()
        } else {
            match self.screen.clone() {
                #[cfg(has_v2)]
                Screen::Home if self.v2_mode && self.v2_flags.home => {
                    self.render_home_v2(cx).into_any_element()
                }
                Screen::Home => self.render_home(cx).into_any_element(),
                Screen::Device { plugin_id, tab } if self.v2_mode && self.v2_flags.device => {
                    self.render_device_v2(&plugin_id, tab, cx).into_any_element()
                }
                Screen::Device { plugin_id, tab } => {
                    self.render_device(&plugin_id, tab, cx).into_any_element()
                }
                #[cfg(has_v2)]
                Screen::Settings if self.v2_mode && self.v2_flags.settings => {
                    self.render_settings_v2(cx).into_any_element()
                }
                Screen::Settings => self.render_settings(cx).into_any_element(),
            }
        };

        let close_dialog = self.close_dialog_open.then(|| {
            #[cfg(has_v2)]
            if self.v2_mode && self.v2_flags.popups {
                return self.render_close_dialog_v2(cx);
            }
            let remember = self.close_remember_checked;
            let modal_ease = 1.0 - (1.0 - self.close_dialog_anim).powi(3);
            let backdrop_alpha = (pal.backdrop_alpha as f32 * modal_ease) as u8;
            let modal_y = (1.0 - modal_ease) * 12.0;
            let card_bg = if pal.is_light {
                pal.bg_chrome
            } else {
                pal.bg_inspector
            };
            let shadow_col = if pal.is_light { 0x18181B } else { 0x000000 };
            div()
                .id("close-dialog-backdrop")
                .absolute()
                .inset_0()
                .bg(ca(shadow_col, backdrop_alpha))
                .flex()
                .items_center()
                .justify_center()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.close_dialog_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("close-dialog-card")
                        .relative()
                        .top(px(modal_y))
                        .opacity(modal_ease)
                        .w(px(344.))
                        .p_5()
                        .rounded(px(theme::RADIUS_CARD))
                        .bg(c(card_bg))
                        .border_1()
                        .border_color(c(pal.hairline_strong))
                        .flex()
                        .flex_col()
                        .gap_4()
                        .on_click(|_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_base()
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(c(pal.text_primary))
                                                .child(self.lang.t("Close kroma?")),
                                        )
                                        .child(
                                            div()
                                                .id("close-dialog-dismiss")
                                                .size(px(26.))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .rounded(px(theme::RADIUS_CONTROL))
                                                .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
                                                .cursor_pointer()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.close_dialog_open = false;
                                                    cx.notify();
                                                }))
                                                .child(icon("x", 16.0, pal.text_muted)),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c(pal.text_muted))
                                        .child(self.lang.t(
                                            "Minimize to the tray or quit completely.",
                                        )),
                                ),
                        )
                        .child(
                            div()
                                .id("close-dialog-remember")
                                .flex()
                                .items_center()
                                .gap_2()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.close_remember_checked = !this.close_remember_checked;
                                    cx.notify();
                                }))
                                .child(
                                    div()
                                        .size(px(15.))
                                        .rounded(px(theme::RADIUS_SM))
                                        .bg(if remember {
                                            c(pal.segment_active_bg)
                                        } else {
                                            c(pal.bg_app)
                                        })
                                        .border_1()
                                        .border_color(c(pal.hairline_strong))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(remember, |el| {
                                            el.child(icon("check", 10.0, pal.segment_active_fg))
                                        }),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(c(pal.text_secondary))
                                        .child(self.lang.t("Remember my choice")),
                                ),
                        )
                        .child(
                            div()
                                .pt_1()
                                .flex()
                                .flex_col()
                                .gap_2p5()
                                .child(
                                    div()
                                        .id("close-dialog-minimize")
                                        .w_full()
                                        .h(px(34.))
                                        .rounded(px(theme::RADIUS_CONTROL))
                                        .bg(c(pal.segment_active_bg))
                                        .border_1()
                                        .border_color(c(pal.hairline_strong))
                                        .hover(|s| s.opacity(0.9))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(c(pal.segment_active_fg))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_close(CloseAction::Minimize, cx);
                                        }))
                                        .child(self.lang.t("Minimize to tray")),
                                )
                                .child(
                                    div()
                                        .id("close-dialog-quit")
                                        .w_full()
                                        .h(px(34.))
                                        .rounded(px(theme::RADIUS_CONTROL))
                                        .bg(c(pal.segment_inactive_bg))
                                        .border_1()
                                        .border_color(c(pal.hairline_strong))
                                        .hover(move |s| {
                                            s.bg(ca(0xEF4444, if pal.is_light { 24 } else { 34 }))
                                                .border_color(ca(0xEF4444, 110))
                                                .text_color(c(if pal.is_light {
                                                    0xDC2626
                                                } else {
                                                    0xFCA5A5
                                                }))
                                        })
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(c(pal.text_secondary))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_close(CloseAction::Quit, cx);
                                        }))
                                        .child(self.lang.t("Quit")),
                                ),
                        ),
                )
                .into_any_element()
        });

        div()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if this.close_dialog_open && ev.keystroke.key.as_str() == "escape" {
                    this.close_dialog_open = false;
                    cx.notify();
                    return;
                }
                this.handle_key_down(ev, cx);
            }))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(c(pal.bg_app))
            .text_color(c(pal.text_primary))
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
            .when_some(close_dialog, |el, dlg| el.child(dlg))
    }
}

fn render_window_button(
    btn: crate::window_controls::WinButton,
    pal: theme::Palette,
    cx: &mut Context<KromaApp>,
) -> gpui::AnyElement {
    use crate::window_controls::WinButton;
    match btn {
        WinButton::Min => div()
            .id("win-min")
            .w(px(32.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
            .window_control_area(WindowControlArea::Min)
            .cursor_pointer()
            .on_click(|_, window, _| window.minimize_window())
            .child(div().w(px(10.)).h(px(1.)).bg(c(pal.text_secondary)))
            .into_any_element(),
        WinButton::Max => div()
            .id("win-max")
            .w(px(32.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(c(pal.bg_elevated_hover)))
            .window_control_area(WindowControlArea::Max)
            .cursor_pointer()
            .on_click(|_, window, _| window.zoom_window())
            .child(
                div()
                    .size(px(10.))
                    .border_1()
                    .border_color(c(pal.text_secondary)),
            )
            .into_any_element(),
        WinButton::Close => div()
            .id("win-close")
            .w(px(32.))
            .h(px(32.))
            .flex()
            .items_center()
            .justify_center()
            .text_color(c(pal.text_secondary))
            .hover(|s| s.bg(c(0xC42B1C)).text_color(c(0xFFFFFF)))
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.handle_close_request(cx);
            }))
            .child(icon("x", 18.0, pal.text_secondary))
            .into_any_element(),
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
    crate::resolve_plugins_dir()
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DeviceProfileState {
    color: String,
    brightness: u8,
    speed: u8,
    effect_id: u8,
    colorful: bool,
    dpi: u16,
    polling_rate: u16,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct GlobalProfile {
    name: String,
    #[serde(default)]
    devices: BTreeMap<String, DeviceProfileState>,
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
    close_action: CloseAction,
    #[serde(default)]
    v2_mode: bool,
    #[serde(default)]
    v2: V2Flags,
    #[serde(default)]
    custom_presets: Vec<String>,
    #[serde(default)]
    last_colors: BTreeMap<String, String>,
    #[serde(default)]
    per_key_colors: BTreeMap<String, BTreeMap<String, String>>,
    #[serde(default)]
    per_key_presets: BTreeMap<String, Vec<KeyPresetConfig>>,
    #[serde(default)]
    profiles: Vec<GlobalProfile>,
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
    Vec<GlobalProfile>,
    Lang,
    bool,
    CloseAction,
    bool,
    V2Flags,
);

fn load_app_config() -> LoadedAppConfig {
    let sys_lang = crate::i18n::detect_system_lang();
    let Some(dir) = config_dir() else {
        return (
            Vec::new(),
            HashMap::new(),
            HashMap::new(),
            HashMap::new(),
            Vec::new(),
            sys_lang,
            false,
            CloseAction::Ask,
            true,
            V2Flags::default(),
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
                cfg.profiles,
                cfg.lang.unwrap_or(sys_lang),
                cfg.sync_accent,
                cfg.close_action,
                cfg.v2_mode,
                cfg.v2,
            );
        }
    }

    // Одноразовая миграция со старых .txt-файлов, если они остались
    let mut presets = Vec::new();
    let mut colors = HashMap::new();
    let per_key = HashMap::new();
    let pk_presets = HashMap::new();
    let profiles = Vec::new();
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
        save_app_config(
            &presets,
            &colors,
            &per_key,
            &pk_presets,
            &profiles,
            sys_lang,
            false,
            CloseAction::Ask,
            false,
            V2Flags::default(),
        );
    }
    (
        presets,
        colors,
        per_key,
        pk_presets,
        profiles,
        sys_lang,
        false,
        CloseAction::Ask,
        true,
        V2Flags::default(),
    )
}

fn save_app_config(
    presets: &[Rgb],
    colors: &HashMap<String, Rgb>,
    per_key_colors: &HashMap<String, BTreeMap<u8, Rgb>>,
    per_key_presets: &HashMap<String, Vec<(String, BTreeMap<u8, Rgb>)>>,
    profiles: &[GlobalProfile],
    lang: Lang,
    sync_accent: bool,
    close_action: CloseAction,
    v2_mode: bool,
    v2: V2Flags,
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
        close_action,
        v2_mode,
        v2,
        custom_presets: presets.iter().map(|c| c.to_hex()).collect(),
        last_colors: colors
            .iter()
            .map(|(id, c)| (id.clone(), c.to_hex()))
            .collect(),
        per_key_colors: pk_serialized,
        per_key_presets: pk_presets_serialized,
        profiles: profiles.to_vec(),
    };
    if let Ok(text) = toml::to_string_pretty(&cfg) {
        let _ = std::fs::write(dir.join("config.toml"), text);
    }
}

fn build_music_colors(
    keymap: &crate::plugin::Keymap,
    mode: crate::audio::AudioMode,
    frame: &crate::audio::AudioFrame,
    base_color: Rgb,
    colorful: bool,
    now_hue: f32,
) -> Vec<(u8, Rgb)> {
    let max_row = keymap.keys.iter().map(|k| k.row).max().unwrap_or(5).max(1) as f32;
    let pulse_energy = frame.bass.max(frame.level * 0.9).clamp(0.0, 1.0);
    let mut colors = Vec::with_capacity(keymap.keys.len());

    for k in &keymap.keys {
        let nx = ((k.x1 + k.x2) * 0.5 / keymap.ref_width).clamp(0.0, 1.0);
        let row_from_bottom = (max_row - k.row as f32) / max_row;
        let intensity = match mode {
            crate::audio::AudioMode::Equalizer => {
                let bi = ((nx * crate::audio::NUM_BANDS as f32).floor() as usize)
                    .min(crate::audio::NUM_BANDS - 1);
                let height = (frame.bands[bi] * 1.15).clamp(0.0, 1.0);
                if row_from_bottom <= height {
                    (0.35 + (height - row_from_bottom).clamp(0.0, 0.65)).clamp(0.0, 1.0)
                } else {
                    0.0
                }
            }
            crate::audio::AudioMode::Pulse => (0.05 + pulse_energy * 0.95).clamp(0.0, 1.0),
        };
        if intensity < 0.03 {
            continue;
        }
        let rgb = if colorful {
            let hue = match mode {
                crate::audio::AudioMode::Equalizer => (nx * 300.0 + now_hue).rem_euclid(360.0),
                crate::audio::AudioMode::Pulse => now_hue,
            };
            Rgb::from_hsv(hue, 1.0, intensity)
        } else {
            Rgb::new(
                (base_color.r as f32 * intensity).round() as u8,
                (base_color.g as f32 * intensity).round() as u8,
                (base_color.b as f32 * intensity).round() as u8,
            )
        };
        colors.push((k.led, rgb));
    }
    colors
}

fn load_onboarding_done() -> bool {
    let Some(dir) = config_dir() else {
        return false;
    };
    dir.join("config.toml").exists()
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

fn average_per_key_color(map: Option<&BTreeMap<u8, Rgb>>, fallback: Rgb) -> u32 {
    if let Some(m) = map {
        let mut sr: u64 = 0;
        let mut sg: u64 = 0;
        let mut sb: u64 = 0;
        let mut cnt: u64 = 0;
        for rgb in m.values() {
            if rgb.r > 0 || rgb.g > 0 || rgb.b > 0 {
                sr += rgb.r as u64;
                sg += rgb.g as u64;
                sb += rgb.b as u64;
                cnt += 1;
            }
        }
        if cnt > 0 {
            return Rgb::new((sr / cnt) as u8, (sg / cnt) as u8, (sb / cnt) as u8).to_u32();
        }
    }
    fallback.to_u32()
}

fn render_row_header_p(label: &str, value: String, pal: theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .items_center()
        .child(
            div()
                .text_xs()
                .text_color(c(pal.text_secondary))
                .child(label.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(c(pal.text_primary))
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


fn render_battery_inline_p(
    percent: u8,
    charging: bool,
    pal: theme::Palette,
) -> impl IntoElement {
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
        pal.text_primary
    } else if percent <= 20 {
        theme::STATUS_ERROR
    } else {
        pal.text_secondary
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

#[allow(dead_code)]
fn render_kv_p(key: &str, value: &str, pal: theme::Palette) -> impl IntoElement {
    div()
        .flex()
        .justify_between()
        .items_center()
        .py_1()
        .border_b_1()
        .border_color(c(pal.hairline))
        .child(
            div()
                .text_xs()
                .text_color(c(pal.text_muted))
                .child(key.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(c(pal.text_primary))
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
    let effect_id = plugin
        .manifest
        .effects
        .iter()
        .find(|e| e.id == effect_id)
        .map(|e| e.preview_id())
        .unwrap_or(effect_id);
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

        if let Some(base_img) = glow_cache.get_or_load_base(&plugin.manifest.id, &img_path) {
            stack = stack.child(
                img(base_img)
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(w))
                    .h(px(h)),
            );
        }

        // Всегда используем оригинальную маску aula_f75_glow.png поверх клавиатуры:
        // для анимаций — попиксельно красим только активные клавиши в их собственный цвет!
        if glow_op > 0.001 {
            if let Some(glow_path) = plugin.glow_map_path() {
                if glow_path.exists() {
                    let rendered = if let (Some(key_colors), Some(keymap)) =
                        (per_key_glow_colors.as_ref(), plugin.keymap.as_ref())
                    {
                        // Квантуем обновление мягкой внешней ауры до ~12 fps (сами клавиши
                        // рендерятся плавно в 60 fps); для Custom (21) хешируем цвета всех клавиш,
                        // чтобы превью обновлялось мгновенно и не оставляло старый glow на пустых клавишах
                        let mut bucket = ((phase * 12.0).floor() as u64)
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
