use hidapi::HidApi;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    pub fn to_u32(self) -> u32 {
        ((self.r as u32) << 16) | ((self.g as u32) << 8) | (self.b as u32)
    }

    pub fn to_hsv(self) -> (f32, f32, f32) {
        let r = self.r as f32 / 255.0;
        let g = self.g as f32 / 255.0;
        let b = self.b as f32 / 255.0;

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let delta = max - min;

        let h = if delta <= 1e-6 {
            0.0
        } else if (max - r).abs() <= 1e-6 {
            60.0 * (((g - b) / delta).rem_euclid(6.0))
        } else if (max - g).abs() <= 1e-6 {
            60.0 * (((b - r) / delta) + 2.0)
        } else {
            60.0 * (((r - g) / delta) + 4.0)
        };

        let s = if max <= 1e-6 { 0.0 } else { delta / max };
        (h, s, max)
    }

    pub fn from_hsv(h: f32, s: f32, v: f32) -> Self {
        let h = h.rem_euclid(360.0);
        let s = s.clamp(0.0, 1.0);
        let v = v.clamp(0.0, 1.0);

        let c = v * s;
        let x = c * (1.0 - (((h / 60.0) % 2.0) - 1.0).abs());
        let m = v - c;

        let (r1, g1, b1) = match h {
            h if h < 60.0 => (c, x, 0.0),
            h if h < 120.0 => (x, c, 0.0),
            h if h < 180.0 => (0.0, c, x),
            h if h < 240.0 => (0.0, x, c),
            h if h < 300.0 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };

        Self {
            r: ((r1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            g: ((g1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
            b: ((b1 + m) * 255.0).round().clamp(0.0, 255.0) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConnectionMode {
    #[default]
    Disconnected,
    Usb,
    #[allow(dead_code)]
    Radio24Ghz,
    #[allow(dead_code)]
    Bluetooth,
}

impl ConnectionMode {
    pub fn label(self) -> &'static str {
        match self {
            ConnectionMode::Disconnected => "Офлайн",
            ConnectionMode::Usb => "USB",
            ConnectionMode::Radio24Ghz => "2.4 GHz",
            ConnectionMode::Bluetooth => "Bluetooth",
        }
    }

    #[allow(dead_code)]
    pub fn icon_name(self) -> &'static str {
        match self {
            ConnectionMode::Disconnected => "usb",
            ConnectionMode::Usb => "usb",
            ConnectionMode::Radio24Ghz => "radio",
            ConnectionMode::Bluetooth => "bluetooth",
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeviceState {
    pub connected: bool,
    pub connection_mode: ConnectionMode,
    pub battery_percent: Option<u8>,
    pub battery_charging: bool,
    pub brightness: u8,
    pub speed: u8,
    pub effect_id: u8,
    pub colorful: bool,
    pub color: Rgb,
    pub dpi: u16,
    pub polling_rate: u16,
    pub sleep_hw: Option<u8>,
    pub last_error: Option<String>,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self {
            connected: false,
            connection_mode: ConnectionMode::Disconnected,
            battery_percent: None,
            battery_charging: false,
            brightness: 9,
            speed: 3,
            effect_id: 1, // Fixed_on
            colorful: false,
            color: Rgb::new(0x00, 0xB8, 0xFF),
            dpi: 800,
            polling_rate: 1000,
            sleep_hw: None,
            last_error: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum DeviceCommand {
    SetBrightness { plugin_id: String, level: u8 },
    SetColor { plugin_id: String, color: Rgb },
    SetEffect { plugin_id: String, effect_id: u8 },
    SetSpeed { plugin_id: String, speed: u8 },
    SetColorful { plugin_id: String, enabled: bool },
    SetKeyColors { plugin_id: String, colors: Vec<(u8, Rgb)> },
    SetMusicColors { plugin_id: String, colors: Vec<(u8, Rgb)> },
    SetDpi { plugin_id: String, dpi: u16 },
    SetPollingRate { plugin_id: String, rate: u16 },
    SetSleep { plugin_id: String, hw_value: u8 },
    ResetDevice { plugin_id: String },
    RefreshAll,
}

pub trait DeviceDriver: Send {
    fn plugin_id(&self) -> &str;
    fn matches_vid_pid(&self, vid: u16, pid: u16) -> bool;
    fn is_connected(&self) -> bool;
    fn connect(&mut self, api: &HidApi) -> Result<(), String>;
    fn disconnect(&mut self);
    fn read_state(&mut self, state: &mut DeviceState) -> Result<(), String>;
    fn set_brightness(&mut self, level: u8) -> Result<(), String>;
    fn set_color(&mut self, color: Rgb) -> Result<(), String>;
    fn set_effect(&mut self, _effect_id: u8) -> Result<(), String> {
        Err("Эффекты не поддерживаются этим устройством".into())
    }
    fn set_speed(&mut self, _speed: u8) -> Result<(), String> {
        Err("Скорость эффектов не поддерживается этим устройством".into())
    }
    fn set_colorful(&mut self, _enabled: bool) -> Result<(), String> {
        Err("Режим Rainbow/Colorful не поддерживается этим устройством".into())
    }
    fn set_key_colors(&mut self, _colors: &[(u8, Rgb)]) -> Result<(), String> {
        Err("По-клавишная подсветка не поддерживается этим устройством".into())
    }
    fn set_music_colors(&mut self, _colors: &[(u8, Rgb)]) -> Result<(), String> {
        Ok(())
    }
    fn set_dpi(&mut self, _dpi: u16) -> Result<(), String> {
        Err("DPI не поддерживается этим устройством".into())
    }
    fn set_polling_rate(&mut self, _rate: u16) -> Result<(), String> {
        Err("Частота опроса не поддерживается этим устройством".into())
    }
    fn set_sleep(&mut self, _hw_value: u8) -> Result<(), String> {
        Err("Таймер сна не поддерживается этим устройством".into())
    }
    fn reset_device(&mut self) -> Result<(), String> {
        Err("Сброс не поддерживается этим устройством".into())
    }
    /// Периодическая синхронизация состояния при изменении настроек прямо на устройстве
    fn poll_sync(&mut self, _state: &mut DeviceState) -> bool {
        false
    }
}
