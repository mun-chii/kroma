use crate::driver::{ConnectionMode, DeviceDriver, DeviceState, Rgb};
use hidapi::{HidApi, HidDevice};

pub const VENDOR_ID: u16 = 0x046D;
pub const PRODUCT_IDS: &[u16] = &[0xC084, 0xC092, 0xC09D];

// HID++ 2.0 report IDs
const HIDPP_SHORT_REPORT_ID: u8 = 0x10;
const HIDPP_LONG_REPORT_ID: u8 = 0x11;
const HIDPP_SHORT_LEN: usize = 7;
const HIDPP_LONG_LEN: usize = 20;
const DEVICE_INDEX_WIRED: u8 = 0xFF;
const SOFTWARE_ID: u8 = 0x0A;

// HID++ 2.0 Feature IDs
const FEAT_ADJUSTABLE_DPI: u16 = 0x2201;
const FEAT_REPORT_RATE: u16 = 0x8060;
const FEAT_COLOR_LED_EFFECTS: u16 = 0x8070;
const FEAT_RGB_EFFECTS: u16 = 0x8071;

/// Кроссплатформенный драйвер Logitech G102 / G203 (Prodigy & Lightsync) на HID++ 2.0.
/// Работает напрямую через hidapi на Windows и Linux (hidraw) — G HUB не нужен.
pub struct LogitechG102Driver {
    device: Option<HidDevice>,
    idx_dpi: Option<u8>,
    idx_report_rate: Option<u8>,
    idx_8070: Option<u8>,
    idx_8071: Option<u8>,
    current_color: Rgb,
    current_brightness: u8,
    current_effect: u8,
    current_speed: u8,
}

impl LogitechG102Driver {
    pub fn new() -> Self {
        Self {
            device: None,
            idx_dpi: None,
            idx_report_rate: None,
            idx_8070: None,
            idx_8071: None,
            current_color: Rgb::new(0xFF, 0x3B, 0x9A),
            current_brightness: 100,
            current_effect: 1,
            current_speed: 2,
        }
    }

    fn drain_input(dev: &HidDevice) {
        let mut dump = [0u8; HIDPP_LONG_LEN];
        let _ = dev.set_blocking_mode(false);
        for _ in 0..16 {
            match dev.read(&mut dump) {
                Ok(n) if n > 0 => continue,
                _ => break,
            }
        }
        let _ = dev.set_blocking_mode(true);
    }

    fn hidpp_request_raw(
        dev: &HidDevice,
        report_id: u8,
        feature_idx: u8,
        func: u8,
        params: &[u8],
    ) -> Result<[u8; HIDPP_LONG_LEN], String> {
        let len = if report_id == HIDPP_SHORT_REPORT_ID {
            HIDPP_SHORT_LEN
        } else {
            HIDPP_LONG_LEN
        };
        let mut req = [0u8; HIDPP_LONG_LEN];
        req[0] = report_id;
        req[1] = DEVICE_INDEX_WIRED;
        req[2] = feature_idx;
        req[3] = ((func & 0x0F) << 4) | (SOFTWARE_ID & 0x0F);

        let copy_len = params.len().min(len - 4);
        req[4..4 + copy_len].copy_from_slice(&params[..copy_len]);

        // Сбрасываем старые входящие пакеты и делаем 1 повтор при ERROR_IO_PENDING (0x3E5) на Windows
        Self::drain_input(dev);
        let mut last_write_err = None;
        for attempt in 0..2 {
            match dev.write(&req[..len]) {
                Ok(_) => {
                    last_write_err = None;
                    break;
                }
                Err(e) => {
                    let msg = format!("HID++ write error: {e}");
                    if attempt == 0 && msg.contains("0x000003E5") {
                        std::thread::sleep(std::time::Duration::from_millis(40));
                        Self::drain_input(dev);
                        last_write_err = Some(msg);
                        continue;
                    }
                    return Err(msg);
                }
            }
        }
        if let Some(err) = last_write_err {
            return Err(err);
        }

        let mut resp = [0u8; HIDPP_LONG_LEN];
        for _ in 0..10 {
            match dev.read_timeout(&mut resp, 120) {
                Ok(n) if n >= 7 => {
                    if resp[2] == feature_idx && resp[3] == req[3] {
                        return Ok(resp);
                    }
                    // HID++ 2.0 error report (0xFF)
                    if resp[2] == 0xFF && resp[3] == feature_idx && resp[4] == req[3] {
                        return Err(format!(
                            "HID++ error 0x{:02X} (feat 0x{:02X}, func 0x{:X})",
                            resp[5], feature_idx, func
                        ));
                    }
                }
                Ok(_) => {}
                Err(e) => return Err(format!("HID++ read error: {e}")),
            }
        }

        Err("Таймаут ответа от Logitech G102".into())
    }

    fn hidpp_request(
        &self,
        feature_idx: u8,
        func: u8,
        params: &[u8],
    ) -> Result<[u8; HIDPP_LONG_LEN], String> {
        let dev = self
            .device
            .as_ref()
            .ok_or_else(|| "Logitech G102 не подключена".to_string())?;
        Self::hidpp_request_raw(dev, HIDPP_LONG_REPORT_ID, feature_idx, func, params)
    }

    fn get_feature_index(dev: &HidDevice, feature_id: u16) -> Option<u8> {
        let hi = (feature_id >> 8) as u8;
        let lo = (feature_id & 0xFF) as u8;
        let resp =
            Self::hidpp_request_raw(dev, HIDPP_LONG_REPORT_ID, 0x00, 0x00, &[hi, lo])
                .or_else(|_| {
                    Self::hidpp_request_raw(dev, HIDPP_SHORT_REPORT_ID, 0x00, 0x00, &[hi, lo])
                })
                .ok()?;
        let idx = resp[4];
        if idx != 0 { Some(idx) } else { None }
    }

    fn discover_features(&mut self) {
        let Some(dev) = self.device.as_ref() else {
            return;
        };
        self.idx_dpi = Self::get_feature_index(dev, FEAT_ADJUSTABLE_DPI);
        self.idx_report_rate = Self::get_feature_index(dev, FEAT_REPORT_RATE);
        self.idx_8070 = Self::get_feature_index(dev, FEAT_COLOR_LED_EFFECTS);
        self.idx_8071 = Self::get_feature_index(dev, FEAT_RGB_EFFECTS);
        eprintln!(
            "[G102] features: dpi={:?}, rate={:?}, 0x8070={:?}, 0x8071={:?}",
            self.idx_dpi, self.idx_report_rate, self.idx_8070, self.idx_8071
        );

        // Забираем программный контроль RGB один раз при подключении (0x8071 func 5: [0x01, 0x03, 0x05])
        if let Some(feat_idx) = self.idx_8071 {
            let res = Self::hidpp_request_raw(
                dev,
                HIDPP_SHORT_REPORT_ID,
                feat_idx,
                0x05,
                &[0x01, 0x03, 0x05],
            )
            .or_else(|_| {
                Self::hidpp_request_raw(
                    dev,
                    HIDPP_LONG_REPORT_ID,
                    feat_idx,
                    0x05,
                    &[0x01, 0x03, 0x05],
                )
            });
            eprintln!("[G102] claim 0x8071 sw control: {:?}", res.is_ok());
        }
    }

    fn probe_hidpp_device(dev: &HidDevice) -> bool {
        // IRoot::getProtocolVersion (feature 0x00, func 0x01)
        Self::hidpp_request_raw(dev, HIDPP_LONG_REPORT_ID, 0x00, 0x01, &[0, 0, 0x42])
            .or_else(|_| {
                Self::hidpp_request_raw(dev, HIDPP_SHORT_REPORT_ID, 0x00, 0x01, &[0, 0, 0x42])
            })
            .is_ok()
    }

    fn apply_rgb(&self) -> Result<(), String> {
        let brightness = self.current_brightness.min(100);
        let scale = (brightness as f32) / 100.0;
        let r = (self.current_color.r as f32 * scale).round() as u8;
        let g = (self.current_color.g as f32 * scale).round() as u8;
        let b = (self.current_color.b as f32 * scale).round() as u8;
        // HID++ период эффекта в миллисекундах (меньше = быстрее)
        let period_ms: u16 = match self.current_speed.min(4) {
            0 => 6000,
            1 => 4000,
            2 => 2500,
            3 => 1500,
            _ => 800,
        };
        let p_hi = (period_ms >> 8) as u8;
        let p_lo = (period_ms & 0xFF) as u8;

        // 1) Пробуем 0x8070 (ColorLEDEffects — Prodigy / часть ревизий Lightsync)
        if let Some(feat_idx) = self.idx_8070 {
            let mut any_ok = false;
            let mut last_err = None;
            for zone in [0x00u8, 0x01u8] {
                let params: [u8; 8] = match self.current_effect {
                    0 => [zone, 0x00, 0, 0, 0, 0, 0, 0x02],
                    2 => [zone, 0x02, r, g, b, p_hi, p_lo, 0x02], // breathing
                    3 => [zone, 0x03, 0, 0, 0, p_hi, p_lo, brightness.max(1)], // color cycle
                    _ => [zone, 0x01, r, g, b, 0x02, 0, 0], // static
                };
                match self.hidpp_request(feat_idx, 0x03, &params) {
                    Ok(_) => any_ok = true,
                    Err(e) => last_err = Some(e),
                }
            }
            if any_ok {
                return Ok(());
            }
            if let Some(err) = last_err {
                eprintln!("[G102] 0x8070 failed: {err}");
            }
        }

        // 2) Пробуем 0x8071 (RGBEffects — G102/G203 Lightsync, PID 0xC092)
        if let Some(feat_idx) = self.idx_8071 {
            let mut params = [0u8; 16];
            params[0] = 0x00; // zone / cluster 0
            match self.current_effect {
                0 => {
                    params[1] = 0x00; // off
                }
                2 => {
                    params[1] = 0x03; // breathing
                    params[2] = r;
                    params[3] = g;
                    params[4] = b;
                    params[5] = p_hi;
                    params[6] = p_lo;
                    params[7] = 0x01; // waveform
                    params[8] = brightness;
                }
                3 => {
                    params[1] = 0x02; // color cycle
                    params[6] = p_hi;
                    params[7] = p_lo;
                    params[8] = brightness;
                }
                _ => {
                    params[1] = 0x01; // fixed / static color
                    params[2] = r;
                    params[3] = g;
                    params[4] = b;
                    params[5] = 0x02;
                }
            }
            params[12] = 0x01; // byte 16 всего репорта = apply/persist flag

            match self.hidpp_request(feat_idx, 0x01, &params) {
                Ok(resp) => {
                    eprintln!(
                        "[G102] 0x8071 setEffect={} ok: {:02X?}",
                        self.current_effect,
                        &resp[..10]
                    );
                    return Ok(());
                }
                Err(err) => {
                    eprintln!("[G102] 0x8071 func 0x01 failed: {err}");
                    return Err(err);
                }
            }
        }

        Err("Не найдена фича RGB (0x8070 / 0x8071) на этой G102".into())
    }
}

impl DeviceDriver for LogitechG102Driver {
    fn plugin_id(&self) -> &'static str {
        "logitech-g102"
    }

    fn matches_vid_pid(&self, vid: u16, pid: u16) -> bool {
        vid == VENDOR_ID && PRODUCT_IDS.contains(&pid)
    }

    fn is_connected(&self) -> bool {
        self.device.is_some()
    }

    fn connect(&mut self, api: &HidApi) -> Result<(), String> {
        self.device = None;
        self.idx_dpi = None;
        self.idx_report_rate = None;
        self.idx_8070 = None;
        self.idx_8071 = None;

        // Кроссплатформенный отбор:
        // на Windows HID++ обычно usage_page == 0xFF00 (usage 0x0002),
        // на Linux (hidraw) usage_page часто 0x0000, зато interface_number == 1.
        let mut candidates = Vec::new();
        for info in api.device_list() {
            if info.vendor_id() != VENDOR_ID || !PRODUCT_IDS.contains(&info.product_id()) {
                continue;
            }
            let priority = if info.usage_page() == 0xFF00 && info.usage() == 0x0002 {
                0
            } else if info.usage_page() == 0xFF00 {
                1
            } else if info.interface_number() == 1 {
                2
            } else {
                3
            };
            candidates.push((priority, info));
        }
        candidates.sort_by_key(|(p, _)| *p);

        for (priority, info) in candidates {
            if priority == 3 {
                continue;
            }
            if let Ok(dev) = info.open_device(api) {
                if Self::probe_hidpp_device(&dev) {
                    eprintln!(
                        "[G102] connected PID=0x{:04X} iface={} usage_page=0x{:04X} usage=0x{:04X}",
                        info.product_id(),
                        info.interface_number(),
                        info.usage_page(),
                        info.usage()
                    );
                    self.device = Some(dev);
                    self.discover_features();
                    return Ok(());
                }
            }
        }

        Err("Logitech G102 (HID++ 2.0 интерфейс) не найдена".into())
    }

    fn disconnect(&mut self) {
        self.device = None;
    }

    fn read_state(&mut self, state: &mut DeviceState) -> Result<(), String> {
        state.connected = self.is_connected();
        state.connection_mode = if state.connected {
            ConnectionMode::Usb
        } else {
            ConnectionMode::Disconnected
        };
        if state.connected {
            if let Some(feat_idx) = self.idx_dpi {
                match self.hidpp_request(feat_idx, 0x02, &[0x00]) {
                    Ok(resp) => {
                        let dpi = u16::from_be_bytes([resp[5], resp[6]]);
                        eprintln!("[G102] read DPI={dpi} raw={:02X?}", &resp[..9]);
                        if (200..=8000).contains(&dpi) {
                            state.dpi = dpi;
                        }
                    }
                    Err(err) => eprintln!("[G102] read DPI failed: {err}"),
                }
            }
            if let Some(feat_idx) = self.idx_report_rate {
                match self.hidpp_request(feat_idx, 0x01, &[]) {
                    Ok(resp) => {
                        let ms = resp[4];
                        eprintln!("[G102] read rate ms={ms} raw={:02X?}", &resp[..8]);
                        if matches!(ms, 1 | 2 | 4 | 8) {
                            state.polling_rate = 1000 / ms as u16;
                        }
                    }
                    Err(err) => eprintln!("[G102] read rate failed: {err}"),
                }
            }
        }
        self.current_color = state.color;
        self.current_brightness = state.brightness.min(100);
        self.current_effect = state.effect_id;
        self.current_speed = state.speed.min(4);
        state.last_error = None;
        Ok(())
    }

    fn set_brightness(&mut self, level: u8) -> Result<(), String> {
        self.current_brightness = level.min(100);
        if self.device.is_none() {
            return Ok(());
        }
        self.apply_rgb()
    }

    fn set_color(&mut self, color: Rgb) -> Result<(), String> {
        self.current_color = color;
        if self.device.is_none() {
            return Ok(());
        }
        self.apply_rgb()
    }

    fn set_effect(&mut self, effect_id: u8) -> Result<(), String> {
        self.current_effect = effect_id;
        if self.device.is_none() {
            return Ok(());
        }
        self.apply_rgb()
    }

    fn set_speed(&mut self, speed: u8) -> Result<(), String> {
        self.current_speed = speed.min(4);
        if self.device.is_none() {
            return Ok(());
        }
        self.apply_rgb()
    }

    fn set_dpi(&mut self, dpi: u16) -> Result<(), String> {
        if self.device.is_none() {
            return Ok(());
        }
        let Some(feat_idx) = self.idx_dpi else {
            return Err("Фича DPI (0x2201) не найдена на этой G102".into());
        };
        let dpi = dpi.clamp(200, 8000);
        let hi = (dpi >> 8) as u8;
        let lo = (dpi & 0xFF) as u8;
        let resp = self.hidpp_request(feat_idx, 0x03, &[0x00, hi, lo])?;
        eprintln!("[G102] set DPI={dpi} ok: {:02X?}", &resp[..8]);
        Ok(())
    }

    fn set_polling_rate(&mut self, rate: u16) -> Result<(), String> {
        if self.device.is_none() {
            return Ok(());
        }
        let Some(feat_idx) = self.idx_report_rate else {
            return Err("Фича Report Rate (0x8060) не найдена на этой G102".into());
        };
        let ms = match rate {
            125 => 8,
            250 => 4,
            500 => 2,
            _ => 1,
        };
        let resp = self.hidpp_request(feat_idx, 0x02, &[ms])?;
        eprintln!("[G102] set rate={rate}Hz (ms={ms}) ok: {:02X?}", &resp[..8]);
        Ok(())
    }
}
