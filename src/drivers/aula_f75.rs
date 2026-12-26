use crate::driver::{ConnectionMode, DeviceDriver, DeviceState, Rgb};
use hidapi::{HidApi, HidDevice};
use std::thread;
use std::time::Duration;

pub const VENDOR_ID: u16 = 0x258A;
pub const PRODUCT_ID: u16 = 0x010C;
const REPORT_LENGTH: usize = 520;

/// Драйвер AULA F75 (Sinowealth 258A:010C).
///
/// Подтверждённая карта блока профиля (0x06 0x84 / 0x06 0x04, байты 0..136):
/// - cfg[17]: флаг Self-define (0x00 / 0x01)
/// - cfg[18]: активный режим подсветки (0=OFF, 1..18=LedOpt1..18, 21=Self-define)
/// - cfg[66 + (id - 1) * 2]     = brightness (0..9) для эффекта `id` (1..=18)
/// - cfg[66 + (id - 1) * 2 + 1] = (speed << 4) | color_mode (speed 0..4, 0x07=colorful, 0x00=single)
pub struct AulaF75Driver {
    device: Option<HidDevice>,
    last_profile: Option<[u8; REPORT_LENGTH]>,
}

impl AulaF75Driver {
    pub fn new() -> Self {
        Self {
            device: None,
            last_profile: None,
        }
    }

    /// Смещение 2-байтного блока `[brightness, (speed<<4)|color_mode]` для эффекта `1..=18`.
    fn effect_offset(effect_id: u8) -> Option<usize> {
        if (1..=18).contains(&effect_id) {
            Some(66 + ((effect_id as usize) - 1) * 2)
        } else {
            None
        }
    }

    fn send_feature_retry(dev: &HidDevice, buf: &[u8; REPORT_LENGTH], label: &str) -> Result<(), String> {
        // Как в OemDrv.exe (0x48B4B0): до 3 попыток с паузой 70 мс
        let mut last_err = None;
        for attempt in 0..3 {
            match dev.send_feature_report(buf) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last_err = Some(format!("{label}: {e}"));
                    if attempt < 2 {
                        thread::sleep(Duration::from_millis(70));
                    }
                }
            }
        }
        Err(last_err.unwrap_or_else(|| label.to_string()))
    }

    fn read_profile(&self) -> Result<[u8; REPORT_LENGTH], String> {
        let dev = self
            .device
            .as_ref()
            .ok_or_else(|| "AULA F75 не подключена".to_string())?;

        let mut cmd = [0u8; REPORT_LENGTH];
        cmd[0] = 0x06;
        cmd[1] = 0x84;
        cmd[4] = 0x01;
        cmd[6] = 0x80;

        Self::send_feature_retry(dev, &cmd, "Ошибка отправки read_profile")?;
        thread::sleep(Duration::from_millis(50));

        let mut resp = [0u8; REPORT_LENGTH];
        resp[0] = 0x06;
        dev.get_feature_report(&mut resp)
            .map_err(|e| format!("Ошибка чтения read_profile: {e}"))?;

        if resp[1] != 0x84 {
            return Err(format!("Неожиданный ответ профиля (resp[1]=0x{:02X})", resp[1]));
        }

        Ok(resp)
    }

    fn send_profile(&mut self, cfg: &[u8; REPORT_LENGTH]) -> Result<(), String> {
        let mut cmd = [0u8; REPORT_LENGTH];
        cmd[..136].copy_from_slice(&cfg[..136]);
        cmd[0] = 0x06;
        cmd[1] = 0x04;
        cmd[136] = 0x5A;
        cmd[137] = 0xA5;

        let dev = self.ensure_device()?;
        Self::send_feature_retry(dev, &cmd, "Ошибка записи профиля")?;
        thread::sleep(Duration::from_millis(50));

        // Обновляем снимок для diff-логгера
        let mut snapshot = *cfg;
        snapshot[1] = 0x84;
        self.last_profile = Some(snapshot);
        Ok(())
    }

    fn ensure_device(&self) -> Result<&HidDevice, String> {
        self.device
            .as_ref()
            .ok_or_else(|| "AULA F75 не подключена".to_string())
    }
}

impl DeviceDriver for AulaF75Driver {
    fn plugin_id(&self) -> &'static str {
        "aula-f75"
    }

    fn matches_vid_pid(&self, vid: u16, pid: u16) -> bool {
        vid == VENDOR_ID && pid == PRODUCT_ID
    }

    fn is_connected(&self) -> bool {
        self.device.is_some()
    }

    fn connect(&mut self, api: &HidApi) -> Result<(), String> {
        self.device = None;

        let mut fallback = None;
        for info in api.device_list() {
            if info.vendor_id() != VENDOR_ID || info.product_id() != PRODUCT_ID {
                continue;
            }
            if let Ok(dev) = info.open_device(api) {
                let mut probe = [0u8; REPORT_LENGTH];
                probe[0] = 0x06;
                if dev.get_feature_report(&mut probe).is_ok() {
                    self.device = Some(dev);
                    return Ok(());
                }
                if info.usage_page() >= 0xFF00 && fallback.is_none() {
                    fallback = Some(dev);
                }
            }
        }

        if let Some(dev) = fallback {
            self.device = Some(dev);
            return Ok(());
        }

        Err("Интерфейс AULA F75 (Feature Report 520 байт) не найден".into())
    }

    fn disconnect(&mut self) {
        self.device = None;
        self.last_profile = None;
    }

    fn poll_sync(&mut self, state: &mut DeviceState) -> bool {
        if self.device.is_none() {
            return false;
        }
        let Ok(curr) = self.read_profile() else {
            return false;
        };
        let mut changed_ui = false;
        if let Some(prev) = self.last_profile {
            let diffs: Vec<String> = (0..136)
                .filter(|&i| prev[i] != curr[i])
                .map(|i| format!("[{i}]=0x{:02X}->0x{:02X}", prev[i], curr[i]))
                .collect();
            if !diffs.is_empty() {
                eprintln!("[AULA F75 diff] {}", diffs.join("  "));

                let effect_id = curr[18];
                if state.effect_id != effect_id {
                    state.effect_id = effect_id;
                    changed_ui = true;
                }
                if let Some(base) = Self::effect_offset(effect_id) {
                    let brightness = curr[base].min(9);
                    let speed = ((curr[base + 1] >> 4) & 0x0F).min(4);
                    let colorful = (curr[base + 1] & 0x0F) != 0;
                    if state.brightness != brightness {
                        state.brightness = brightness;
                        changed_ui = true;
                    }
                    if state.speed != speed {
                        state.speed = speed;
                        changed_ui = true;
                    }
                    if state.colorful != colorful {
                        state.colorful = colorful;
                        changed_ui = true;
                    }
                }
                let sleep_hw = curr[32];
                if state.sleep_hw != Some(sleep_hw) {
                    state.sleep_hw = Some(sleep_hw);
                    changed_ui = true;
                }
            }
        }
        self.last_profile = Some(curr);
        changed_ui
    }

    fn read_state(&mut self, state: &mut DeviceState) -> Result<(), String> {
        let profile = self.read_profile()?;
        self.last_profile = Some(profile);

        let effect_id = profile[18];
        state.effect_id = effect_id;
        if let Some(base) = Self::effect_offset(effect_id) {
            state.brightness = profile[base].min(9);
            state.speed = ((profile[base + 1] >> 4) & 0x0F).min(4);
            state.colorful = (profile[base + 1] & 0x0F) != 0;
        }
        state.connected = true;
        state.connection_mode = ConnectionMode::Usb;
        state.sleep_hw = Some(profile[32]);
        state.last_error = None;
        eprintln!(
            "[AULA F75] effect={} bright={} speed={} colorful={} sleep_hw={}",
            state.effect_id, state.brightness, state.speed, state.colorful, profile[32]
        );
        Ok(())
    }

    fn set_brightness(&mut self, level: u8) -> Result<(), String> {
        let level = level.min(9);
        let mut cfg = self.read_profile()?;
        // Применяем единую яркость сразу ко всем эффектам (1..=18), чтобы настройки были связаны
        for id in 1u8..=18 {
            if let Some(base) = Self::effect_offset(id) {
                cfg[base] = level;
            }
        }
        self.send_profile(&cfg)
    }

    fn set_effect(&mut self, effect_id: u8) -> Result<(), String> {
        let mut cfg = self.read_profile()?;
        cfg[17] = if effect_id == 21 { 0x01 } else { 0x00 };
        cfg[18] = effect_id;
        self.send_profile(&cfg)
    }

    fn set_speed(&mut self, speed: u8) -> Result<(), String> {
        let speed = speed.min(4);
        let mut cfg = self.read_profile()?;
        // Применяем единую скорость сразу ко всем эффектам (1..=18)
        for id in 1u8..=18 {
            if let Some(base) = Self::effect_offset(id) {
                cfg[base + 1] = (cfg[base + 1] & 0x0F) | (speed << 4);
            }
        }
        self.send_profile(&cfg)
    }

    fn set_colorful(&mut self, enabled: bool) -> Result<(), String> {
        let mut cfg = self.read_profile()?;
        let mode_bits = if enabled { 0x07 } else { 0x00 };
        // Применяем Colorful сразу ко всем эффектам (1..=18), кроме чисто радужных (3, 15, 16, 17)
        for id in 1u8..=18 {
            if matches!(id, 3 | 15 | 16 | 17) {
                continue;
            }
            if let Some(base) = Self::effect_offset(id) {
                cfg[base + 1] = (cfg[base + 1] & 0xF0) | mode_bits;
            }
        }
        self.send_profile(&cfg)
    }

    fn set_color(&mut self, color: Rgb) -> Result<(), String> {
        let mut cmd = [0u8; REPORT_LENGTH];
        cmd[0] = 0x06;
        cmd[1] = 0x0A;
        cmd[4] = 0x01;
        cmd[7] = 0x02;

        for i in (29..29 + 270).step_by(3) {
            cmd[i] = color.r;
            cmd[i + 1] = color.g;
            cmd[i + 2] = color.b;
        }

        cmd[514] = 0x5A;
        cmd[515] = 0xA5;

        let dev = self.ensure_device()?;
        dev.send_feature_report(&cmd)
            .map_err(|e| format!("Ошибка установки цвета: {e}"))?;
        thread::sleep(Duration::from_millis(50));
        Ok(())
    }

    fn set_key_colors(&mut self, colors: &[(u8, Rgb)]) -> Result<(), String> {
        // SetGame (0x06) на AULA F75 использует ПЛАНАРНЫЙ RGB с шагом PLANE = 126 (21×6):
        // R: cmd[8 + led]
        // G: cmd[8 + 126 + led]  (подтверждено: cmd[134]=Esc(0), cmd[146]=F1(12))
        // B: cmd[8 + 252 + led]
        const PLANE: usize = 126;
        let mut cmd = [0u8; REPORT_LENGTH];
        cmd[0] = 0x06;
        cmd[1] = 0x06;
        cmd[4] = 0x01;
        cmd[7] = 0x02;

        let mut lit = 0usize;
        for &(led, color) in colors {
            let idx = led as usize;
            if idx < PLANE {
                cmd[8 + idx] = color.r;
                cmd[8 + PLANE + idx] = color.g;
                cmd[8 + PLANE * 2 + idx] = color.b;
                if color.r > 0 || color.g > 0 || color.b > 0 {
                    lit += 1;
                }
            }
        }

        cmd[514] = 0x5A;
        cmd[515] = 0xA5;

        let dev = self.ensure_device()?;
        Self::send_feature_retry(dev, &cmd, "Ошибка записи по-клавишного цвета")?;
        thread::sleep(Duration::from_millis(50));
        eprintln!("[AULA F75] SetGame(0x06) planar отправлен ({lit} активных клавиш)");
        Ok(())
    }

    fn set_sleep(&mut self, hw_value: u8) -> Result<(), String> {
        let mut cfg = self.read_profile()?;
        cfg[32] = hw_value;
        self.send_profile(&cfg)?;
        eprintln!("[AULA F75] SleepTime hw={hw_value} ({}s)", hw_value as u16 * 30);
        Ok(())
    }

    fn reset_device(&mut self) -> Result<(), String> {
        // Из дизассемблера OemDrv.exe (ResetDevice @ 0x48C320):
        // cmd[0] = 0x06, cmd[1] = 0x11, cmd[4] = 0x01, cmd[6] = 0x01 (len = 1), cmd[7] = 0x00
        let mut cmd = [0u8; REPORT_LENGTH];
        cmd[0] = 0x06;
        cmd[1] = 0x11;
        cmd[4] = 0x01;
        cmd[6] = 0x01;
        let dev = self.ensure_device()?;
        Self::send_feature_retry(dev, &cmd, "Ошибка сброса устройства")?;
        thread::sleep(Duration::from_millis(250));
        self.last_profile = None;
        Ok(())
    }
}
