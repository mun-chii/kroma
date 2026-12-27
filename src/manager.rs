use crate::driver::{DeviceCommand, DeviceDriver, DeviceState};
use hidapi::HidApi;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;

use std::time::{Duration, Instant};

pub type SharedDeviceStates = Arc<Mutex<HashMap<String, DeviceState>>>;

pub struct DeviceManager {
    tx: mpsc::Sender<DeviceCommand>,
    pub states: SharedDeviceStates,
    version: Arc<AtomicU64>,
}

impl DeviceManager {
    pub fn sender(&self) -> mpsc::Sender<DeviceCommand> {
        self.tx.clone()
    }

    pub fn start(plugins: &[crate::plugin::LoadedPlugin]) -> Self {
        let mut initial = HashMap::new();
        let mut pack_specs: Vec<(String, Vec<(u16, u16)>, std::path::PathBuf)> = Vec::new();
        for p in plugins {
            let id = p.manifest.id.clone();
            initial.insert(id.clone(), DeviceState::default());
            let script = p.dir.join("driver.rhai");
            if script.is_file() {
                let mut pairs = Vec::new();
                for &pid in &p.manifest.product_ids {
                    pairs.push((p.manifest.vendor_id, pid));
                }
                if let Some(wvid) = p.manifest.wireless_vendor_id {
                    for &wpid in &p.manifest.wireless_product_ids {
                        pairs.push((wvid, wpid));
                    }
                }
                pack_specs.push((id, pairs, script));
            }
        }
        let states: SharedDeviceStates = Arc::new(Mutex::new(initial));
        let worker_states = Arc::clone(&states);
        let version = Arc::new(AtomicU64::new(0));
        let worker_version = Arc::clone(&version);
        let (tx, rx) = mpsc::channel::<DeviceCommand>();

        thread::Builder::new()
            .name("kroma-hid-worker".into())
            .spawn(move || {
                // Все драйверы загружаются исключительно из внешних .kroma-паков (driver.rhai).
                let mut drivers: Vec<Box<dyn DeviceDriver>> = Vec::new();
                for (id, pairs, script_path) in pack_specs {
                    match crate::script_driver::ScriptedDriver::load(
                        id.clone(),
                        pairs,
                        &script_path,
                    ) {
                        Ok(drv) => {
                            crate::dlog!("[pack] загружен драйвер {id} из {:?}", script_path);
                            drivers.push(Box::new(drv));
                        }
                        Err(err) => {
                            crate::dlog!("[pack] ошибка загрузки {id}: {err}");
                        }
                    }
                }
                let mut api = HidApi::new().ok();

                refresh_all(&mut api, &mut drivers, &worker_states, &worker_version);
                let mut last_hotplug_scan = Instant::now();
                let mut last_write = Instant::now() - Duration::from_secs(1);

                loop {
                    match rx.recv_timeout(Duration::from_millis(450)) {
                        Ok(first_cmd) => {
                            // Схлопываем накопившиеся однотипные команды: отправляем только последнее состояние,
                            // чтобы при быстрой раскраске или перетаскивании ползунков не было очереди и лагов.
                            let mut batch = vec![first_cmd];
                            while let Ok(next_cmd) = rx.try_recv() {
                                let key_next = command_coalesce_key(&next_cmd);
                                if let Some(pos) = batch
                                    .iter()
                                    .position(|c| command_coalesce_key(c) == key_next)
                                {
                                    batch[pos] = next_cmd;
                                } else {
                                    batch.push(next_cmd);
                                }
                            }
                            last_write = Instant::now();
                            for cmd in batch {
                                match cmd {
                                    DeviceCommand::RefreshAll => {
                                        refresh_all(
                                            &mut api,
                                            &mut drivers,
                                            &worker_states,
                                            &worker_version,
                                        );
                                    }
                                    DeviceCommand::SetBrightness { plugin_id, level } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_brightness(level);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetColor { plugin_id, color } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_color(color);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetEffect {
                                        plugin_id,
                                        effect_id,
                                    } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_effect(effect_id);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                            worker_version.fetch_add(1, Ordering::Relaxed);
                                        }
                                    }
                                    DeviceCommand::SetSpeed { plugin_id, speed } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_speed(speed);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetColorful { plugin_id, enabled } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_colorful(enabled);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetMusicColors { plugin_id, colors } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let _ = driver.set_music_colors(&colors);
                                        }
                                    }
                                    DeviceCommand::SetKeyColors { plugin_id, colors } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_key_colors(&colors);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetDpi { plugin_id, dpi } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_dpi(dpi);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetPollingRate { plugin_id, rate } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_polling_rate(rate);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::SetSleep {
                                        plugin_id,
                                        hw_value,
                                    } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.set_sleep(hw_value);
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                        }
                                    }
                                    DeviceCommand::ResetDevice { plugin_id } => {
                                        if let Some(driver) = drivers
                                            .iter_mut()
                                            .find(|d| d.plugin_id() == plugin_id)
                                        {
                                            let res = driver.reset_device();
                                            let ok = res.is_ok();
                                            update_state(&worker_states, &plugin_id, |s| {
                                                match res {
                                                    Ok(()) => s.last_error = None,
                                                    Err(err) => s.last_error = Some(err),
                                                }
                                            });
                                            if ok {
                                                update_state(&worker_states, &plugin_id, |s| {
                                                    let _ = driver.read_state(s);
                                                });
                                                worker_version.fetch_add(1, Ordering::Relaxed);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // Не читаем профиль сразу после записи, чтобы poll_sync не мешал быстрой работе
                            if last_write.elapsed() >= Duration::from_millis(600) {
                                for driver in drivers.iter_mut() {
                                    let pid = driver.plugin_id();
                                    let changed = if let Ok(mut map) = worker_states.lock() {
                                        if let Some(st) = map.get_mut(pid) {
                                            driver.poll_sync(st)
                                        } else {
                                            false
                                        }
                                    } else {
                                        false
                                    };
                                    if changed {
                                        worker_version.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }
                    // Hotplug запускается независимо от потока команд (даже при активной анимации/слайдерах)
                    if last_hotplug_scan.elapsed() >= Duration::from_secs(2) {
                        last_hotplug_scan = Instant::now();
                        scan_hotplug(
                            &mut api,
                            &mut drivers,
                            &worker_states,
                            &worker_version,
                        );
                    }
                }
            })
            .expect("Не удалось запустить поток HID-воркера");

        Self {
            tx,
            states,
            version,
        }
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Relaxed)
    }

    pub fn send(&self, cmd: DeviceCommand) {
        self.apply_optimistic(&cmd);
        let _ = self.tx.send(cmd);
    }

    pub fn apply_optimistic(&self, cmd: &DeviceCommand) {
        // Оптимистично обновляем состояние сразу, чтобы UI и превью реагировали мгновенно,
        // не дожидаясь завершения HID-операции в фоновом потоке.
        match cmd {
            DeviceCommand::SetBrightness { plugin_id, level } => {
                update_state(&self.states, plugin_id, |s| s.brightness = *level);
            }
            DeviceCommand::SetColor { plugin_id, color } => {
                update_state(&self.states, plugin_id, |s| s.color = *color);
            }
            DeviceCommand::SetEffect {
                plugin_id,
                effect_id,
            } => {
                update_state(&self.states, plugin_id, |s| s.effect_id = *effect_id);
            }
            DeviceCommand::SetSpeed { plugin_id, speed } => {
                update_state(&self.states, plugin_id, |s| s.speed = *speed);
            }
            DeviceCommand::SetColorful { plugin_id, enabled } => {
                update_state(&self.states, plugin_id, |s| s.colorful = *enabled);
            }
            DeviceCommand::SetDpi { plugin_id, dpi } => {
                update_state(&self.states, plugin_id, |s| s.dpi = *dpi);
            }
            DeviceCommand::SetPollingRate { plugin_id, rate } => {
                update_state(&self.states, plugin_id, |s| s.polling_rate = *rate);
            }
            DeviceCommand::SetSleep {
                plugin_id,
                hw_value,
            } => {
                update_state(&self.states, plugin_id, |s| s.sleep_hw = Some(*hw_value));
            }
            DeviceCommand::ResetDevice { .. } => {}
            DeviceCommand::SetKeyColors { .. } => {}
            DeviceCommand::SetMusicColors { .. } => {}
            DeviceCommand::RefreshAll => {}
        }
    }

    pub fn state_of(&self, plugin_id: &str) -> DeviceState {
        self.states
            .lock()
            .ok()
            .and_then(|map| map.get(plugin_id).cloned())
            .unwrap_or_default()
    }
}

fn command_coalesce_key(cmd: &DeviceCommand) -> (u8, &str) {
    match cmd {
        DeviceCommand::RefreshAll => (0, ""),
        DeviceCommand::SetBrightness { plugin_id, .. } => (1, plugin_id),
        DeviceCommand::SetColor { plugin_id, .. } => (2, plugin_id),
        DeviceCommand::SetEffect { plugin_id, .. } => (3, plugin_id),
        DeviceCommand::SetSpeed { plugin_id, .. } => (4, plugin_id),
        DeviceCommand::SetColorful { plugin_id, .. } => (5, plugin_id),
        DeviceCommand::SetKeyColors { plugin_id, .. } => (6, plugin_id),
        DeviceCommand::SetMusicColors { plugin_id, .. } => (11, plugin_id),
        DeviceCommand::SetDpi { plugin_id, .. } => (7, plugin_id),
        DeviceCommand::SetPollingRate { plugin_id, .. } => (8, plugin_id),
        DeviceCommand::SetSleep { plugin_id, .. } => (9, plugin_id),
        DeviceCommand::ResetDevice { plugin_id } => (10, plugin_id),
    }
}

fn update_state(states: &SharedDeviceStates, plugin_id: &str, f: impl FnOnce(&mut DeviceState)) {
    if let Ok(mut map) = states.lock() {
        let entry = map.entry(plugin_id.to_string()).or_default();
        f(entry);
    }
}

fn refresh_all(
    api: &mut Option<HidApi>,
    drivers: &mut [Box<dyn DeviceDriver>],
    states: &SharedDeviceStates,
    version: &Arc<AtomicU64>,
) {
    if let Some(hid) = api.as_mut() {
        let _ = hid.refresh_devices();
    } else {
        *api = HidApi::new().ok();
    }

    let Some(hid) = api.as_ref() else {
        return;
    };

    for driver in drivers.iter_mut() {
        let id = driver.plugin_id().to_string();
        driver.disconnect();
        match driver.connect(hid) {
            Ok(()) => {
                update_state(states, &id, |s| {
                    s.connected = true;
                    s.last_error = None;
                    if let Err(err) = driver.read_state(s) {
                        crate::dlog!("[driver] {id} read_state failed: {err}");
                        s.last_error = Some(err);
                    }
                });
            }
            Err(_) => {
                update_state(states, &id, |s| {
                    s.connected = false;
                    s.connection_mode = crate::driver::ConnectionMode::Disconnected;
                    s.battery_percent = None;
                    s.battery_charging = false;
                });
            }
        }
    }
    version.fetch_add(1, Ordering::Relaxed);
}

/// Кроссплатформенный hotplug (Windows + Linux): каждые 2с проверяет появление/пропадание
/// устройств по VID/PID и не трогает уже подключённые девайсы.
fn scan_hotplug(
    api: &mut Option<HidApi>,
    drivers: &mut [Box<dyn DeviceDriver>],
    states: &SharedDeviceStates,
    version: &Arc<AtomicU64>,
) {
    if let Some(hid) = api.as_mut() {
        let _ = hid.refresh_devices();
    } else {
        *api = HidApi::new().ok();
    }
    let Some(hid) = api.as_ref() else {
        return;
    };

    let present: Vec<(u16, u16)> = hid
        .device_list()
        .map(|d| (d.vendor_id(), d.product_id()))
        .collect();

    let mut changed = false;
    for driver in drivers.iter_mut() {
        let id = driver.plugin_id().to_string();
        let is_present = present
            .iter()
            .any(|&(vid, pid)| driver.matches_vid_pid(vid, pid));
        let was_connected = driver.is_connected();

        if was_connected && !is_present {
            driver.disconnect();
            update_state(states, &id, |s| {
                s.connected = false;
                s.connection_mode = crate::driver::ConnectionMode::Disconnected;
                s.battery_percent = None;
                s.battery_charging = false;
                s.last_error = None;
            });
            changed = true;
            crate::dlog!("[hotplug] {id} отключено");
        } else if !was_connected && is_present {
            if driver.connect(hid).is_ok() {
                update_state(states, &id, |s| {
                    s.connected = true;
                    s.last_error = None;
                    if let Err(err) = driver.read_state(s) {
                        crate::dlog!("[driver] {id} read_state failed: {err}");
                        s.last_error = Some(err);
                    }
                });
                changed = true;
                crate::dlog!("[hotplug] {id} подключено");
            }
        }
    }

    if changed {
        version.fetch_add(1, Ordering::Relaxed);
    }
}
