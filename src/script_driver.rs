use crate::driver::{ConnectionMode, DeviceDriver, DeviceState, Rgb};
use hidapi::{HidApi, HidDevice};
use rhai::{AST, Array, Dynamic, Engine, INT, Map, Scope};
use std::collections::HashMap;
use std::ffi::CString;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

#[derive(Clone)]
struct HidEntry {
    path: String,
    vid: u16,
    pid: u16,
    interface: i32,
    usage_page: u16,
    usage: u16,
}

struct HidBridge {
    entries: Vec<HidEntry>,
    handles: HashMap<INT, HidDevice>,
    next_handle: INT,
    io_dead: bool,
}

impl HidBridge {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            handles: HashMap::new(),
            next_handle: 1,
            io_dead: false,
        }
    }

    fn set_entries_from_api(&mut self, api: &HidApi) {
        self.entries.clear();
        for info in api.device_list() {
            let path = info.path().to_string_lossy().into_owned();
            self.entries.push(HidEntry {
                path,
                vid: info.vendor_id(),
                pid: info.product_id(),
                interface: info.interface_number(),
                usage_page: info.usage_page(),
                usage: info.usage(),
            });
        }
    }

    fn close_all(&mut self) {
        self.handles.clear();
    }
}

fn to_byte_vec(arr: &Array) -> Vec<u8> {
    arr.iter()
        .map(|v| v.as_int().unwrap_or(0).clamp(0, 255) as u8)
        .collect()
}

fn from_byte_slice(bytes: &[u8]) -> Array {
    bytes.iter().map(|&b| Dynamic::from_int(b as INT)).collect()
}

fn mode_from_str(s: &str) -> ConnectionMode {
    match s.to_ascii_lowercase().as_str() {
        "usb" | "wired" => ConnectionMode::Usb,
        "2.4g" | "2.4ghz" | "radio24ghz" | "wireless" => ConnectionMode::Radio24Ghz,
        "bt" | "bluetooth" => ConnectionMode::Bluetooth,
        _ => ConnectionMode::Disconnected,
    }
}

/// Драйвер устройства, полностью описанный в `driver.rhai` внутри пакета `.kroma`.
/// Работает кроссплатформенно (Windows / Linux / macOS) через встроенный мост `hidapi`.
struct MusicSpec {
    report_len: usize,
    header: Vec<u8>,
    payload_offset: usize,
    max_leds: usize,
}

fn srgb_to_led_fast(v: u8) -> u8 {
    use std::sync::OnceLock;
    static LUT: OnceLock<[u8; 256]> = OnceLock::new();
    LUT.get_or_init(|| {
        let mut t = [0u8; 256];
        for i in 0..256 {
            t[i] = ((i as f32 / 255.0).powf(2.2) * 255.0)
                .round()
                .clamp(0.0, 255.0) as u8;
        }
        t
    })[v as usize]
}

pub struct ScriptedDriver {
    plugin_id: String,
    vid_pid_pairs: Vec<(u16, u16)>,
    engine: Engine,
    ast: AST,
    scope: Scope<'static>,
    bridge: Arc<Mutex<HidBridge>>,
    connected: bool,
    music_spec: Option<MusicSpec>,
    music_buf: Vec<u8>,
}

// SAFETY: `ScriptedDriver` используется строго в одном фоновом потоке `kroma-hid-worker`,
// а с `rhai` feature `sync` все внутренние структуры `Engine`/`AST`/`Scope` потокобезопасны.
impl ScriptedDriver {
    pub fn load(
        plugin_id: String,
        vid_pid_pairs: Vec<(u16, u16)>,
        script_path: &Path,
    ) -> Result<Self, String> {
        let source = std::fs::read_to_string(script_path)
            .map_err(|e| format!("read {:?}: {e}", script_path))?;

        let bridge = Arc::new(Mutex::new(HidBridge::new()));
        let mut engine = Engine::new();
        // Защитные лимиты, чтобы баг в стороннем пакете не повесил воркер
        engine.set_max_operations(500_000);
        engine.set_max_call_levels(32);
        engine.set_max_expr_depths(128, 128);

        // hid_list(vid, pid) -> Array of #{ path, interface, usage_page, usage }
        {
            let b = Arc::clone(&bridge);
            engine.register_fn("hid_list", move |vid: INT, pid: INT| -> Array {
                let Ok(st) = b.lock() else {
                    return Array::new();
                };
                st.entries
                    .iter()
                    .filter(|e| e.vid == vid as u16 && e.pid == pid as u16)
                    .map(|e| {
                        let mut m = Map::new();
                        m.insert("path".into(), Dynamic::from(e.path.clone()));
                        m.insert("interface".into(), Dynamic::from_int(e.interface as INT));
                        m.insert("usage_page".into(), Dynamic::from_int(e.usage_page as INT));
                        m.insert("usage".into(), Dynamic::from_int(e.usage as INT));
                        Dynamic::from_map(m)
                    })
                    .collect()
            });
        }

        // hid_open(path) -> handle (> 0) or 0 on error
        {
            let b = Arc::clone(&bridge);
            engine.register_fn("hid_open", move |path: &str| -> INT {
                let Ok(cpath) = CString::new(path) else {
                    return 0;
                };
                let Ok(api) = HidApi::new() else {
                    return 0;
                };
                let Ok(dev) = api.open_path(&cpath) else {
                    return 0;
                };
                let Ok(mut st) = b.lock() else {
                    return 0;
                };
                let handle = st.next_handle;
                st.next_handle += 1;
                st.handles.insert(handle, dev);
                crate::dlog!("[pack hid] open handle={handle} path={path}");
                handle
            });
        }

        // hid_close(handle)
        {
            let b = Arc::clone(&bridge);
            engine.register_fn("hid_close", move |handle: INT| {
                if let Ok(mut st) = b.lock() {
                    st.handles.remove(&handle);
                }
            });
        }

        // hid_write(handle, bytes_array) -> bool
        {
            let b = Arc::clone(&bridge);
            engine.register_fn("hid_write", move |handle: INT, data: Array| -> bool {
                let Ok(st) = b.lock() else {
                    return false;
                };
                let Some(dev) = st.handles.get(&handle) else {
                    crate::dlog!("[pack hid] send_feature: unknown handle={handle}");
                    return false;
                };
                let bytes = to_byte_vec(&data);
                dev.write(&bytes).is_ok()
            });
        }

        // hid_read_timeout(handle, len, timeout_ms) -> byte array (empty on timeout/error)
        {
            let b = Arc::clone(&bridge);
            engine.register_fn(
                "hid_read_timeout",
                move |handle: INT, len: INT, timeout_ms: INT| -> Array {
                    let Ok(st) = b.lock() else {
                        return Array::new();
                    };
                    let Some(dev) = st.handles.get(&handle) else {
                        crate::dlog!("[pack hid] get_feature: unknown handle={handle}");
                        return Array::new();
                    };
                    let cap = len.clamp(1, 2048) as usize;
                    let mut buf = vec![0u8; cap];
                    match dev.read_timeout(&mut buf, timeout_ms.max(0) as i32) {
                        Ok(n) if n > 0 => from_byte_slice(&buf[..n]),
                        _ => Array::new(),
                    }
                },
            );
        }

        // hid_drain(handle, buf_len) -> clears stale packets in queue
        {
            let b = Arc::clone(&bridge);
            engine.register_fn("hid_drain", move |handle: INT, buf_len: INT| {
                let Ok(st) = b.lock() else {
                    return;
                };
                let Some(dev) = st.handles.get(&handle) else {
                    return;
                };
                let cap = buf_len.clamp(8, 256) as usize;
                let mut buf = vec![0u8; cap];
                for _ in 0..24 {
                    match dev.read_timeout(&mut buf, 0) {
                        Ok(n) if n > 0 => continue,
                        _ => break,
                    }
                }
            });
        }

        // hid_send_feature(handle, bytes_array) -> bool
        {
            let b = Arc::clone(&bridge);
            engine.register_fn("hid_send_feature", move |handle: INT, data: Array| -> bool {
                let Ok(st) = b.lock() else {
                    return false;
                };
                let Some(dev) = st.handles.get(&handle) else {
                    crate::dlog!("[pack hid] send_feature: unknown handle={handle}");
                    return false;
                };
                let bytes = to_byte_vec(&data);
                match dev.send_feature_report(&bytes) {
                    Ok(()) => true,
                    Err(e) => {
                        let msg = e.to_string();
                        crate::dlog!("[pack hid] send_feature(handle={handle}, len={}) err: {msg}", bytes.len());
                        if msg.contains("0x0000048F") || msg.to_ascii_lowercase().contains("not connected") {
                            drop(st);
                            if let Ok(mut g) = b.lock() {
                                g.io_dead = true;
                            }
                        }
                        false
                    }
                }
            });
        }

        // hid_get_feature(handle, report_id, len) -> byte array (empty on error)
        {
            let b = Arc::clone(&bridge);
            engine.register_fn(
                "hid_get_feature",
                move |handle: INT, report_id: INT, len: INT| -> Array {
                    let Ok(st) = b.lock() else {
                        return Array::new();
                    };
                    let Some(dev) = st.handles.get(&handle) else {
                        crate::dlog!("[pack hid] get_feature: unknown handle={handle}");
                        return Array::new();
                    };
                    let cap = len.clamp(2, 2048) as usize;
                    let mut buf = vec![0u8; cap];
                    buf[0] = report_id.clamp(0, 255) as u8;
                    match dev.get_feature_report(&mut buf) {
                        Ok(_) => from_byte_slice(&buf),
                        Err(e) => {
                            crate::dlog!("[pack hid] get_feature(handle={handle}, id=0x{report_id:02X}, len={cap}) err: {e}");
                            Array::new()
                        }
                    }
                },
            );
        }

        // sleep_ms(ms)
        engine.register_fn("sleep_ms", |ms: INT| {
            if ms > 0 {
                thread::sleep(Duration::from_millis(ms.min(5000) as u64));
            }
        });

        // log(msg) — работает только в debug-сборке
        engine.register_fn("log", move |msg: &str| {
            crate::dlog!("[pack] {msg}");
        });

        // bytes_new(len) -> array of zeros
        engine.register_fn("bytes_new", |len: INT| -> Array {
            let n = len.clamp(0, 4096) as usize;
            vec![Dynamic::from_int(0); n]
        });

        // srgb_to_led(ch) -> gamma 2.2 corrected 0..255
        engine.register_fn("srgb_to_led", |v: INT| -> INT {
            let lin = (v.clamp(0, 255) as f32 / 255.0).powf(2.2);
            (lin * 255.0).round().clamp(0.0, 255.0) as INT
        });

        // Постоянное хранилище состояния скрипта (Rhai functions не захватывают top-level let).
        let kv: Arc<Mutex<HashMap<String, Dynamic>>> = Arc::new(Mutex::new(HashMap::new()));
        {
            let kv = Arc::clone(&kv);
            engine.register_fn("state_get", move |k: &str| -> Dynamic {
                kv.lock()
                    .ok()
                    .and_then(|m| m.get(k).cloned())
                    .unwrap_or(Dynamic::UNIT)
            });
        }
        {
            let kv = Arc::clone(&kv);
            engine.register_fn("state_set", move |k: &str, v: Dynamic| {
                if let Ok(mut m) = kv.lock() {
                    m.insert(k.to_string(), v);
                }
            });
        }

        let ast = engine
            .compile(&source)
            .map_err(|e| format!("compile {:?}: {e}", script_path))?;

        let mut scope = Scope::new();
        // Выполняем top-level инициализацию переменных состояния скрипта
        engine
            .run_ast_with_scope(&mut scope, &ast)
            .map_err(|e| format!("init {:?}: {e}", script_path))?;

        let mut drv = Self {
            plugin_id,
            vid_pid_pairs,
            engine,
            ast,
            scope,
            bridge,
            connected: false,
            music_spec: None,
            music_buf: Vec::new(),
        };
        if let Ok(Some(val)) = drv.call_opt("music_spec", ()) {
            if let Some(m) = val.try_cast::<Map>() {
                let report_len = m
                    .get("report_len")
                    .and_then(|v| v.as_int().ok())
                    .unwrap_or(0)
                    .clamp(0, 2048) as usize;
                let payload_offset = m
                    .get("payload_offset")
                    .and_then(|v| v.as_int().ok())
                    .unwrap_or(0)
                    .max(0) as usize;
                let max_leds = m
                    .get("max_leds")
                    .and_then(|v| v.as_int().ok())
                    .unwrap_or(126)
                    .clamp(0, 512) as usize;
                let header = m
                    .get("header")
                    .and_then(|v| v.clone().try_cast::<Array>())
                    .map(|arr| to_byte_vec(&arr))
                    .unwrap_or_default();
                if report_len > 0 && payload_offset + max_leds * 3 <= report_len {
                    drv.music_buf = vec![0u8; report_len];
                    drv.music_spec = Some(MusicSpec {
                        report_len,
                        header,
                        payload_offset,
                        max_leds,
                    });
                }
            }
        }
        Ok(drv)
    }

    fn call_opt(
        &mut self,
        fn_name: &str,
        args: impl rhai::FuncArgs,
    ) -> Result<Option<Dynamic>, String> {
        let has_fn = self
            .ast
            .iter_functions()
            .any(|f| f.name == fn_name);
        if !has_fn {
            return Ok(None);
        }
        self.engine
            .call_fn_with_options::<Dynamic>(
                rhai::CallFnOptions::new().eval_ast(false),
                &mut self.scope,
                &self.ast,
                fn_name,
                args,
            )
            .map(Some)
            .map_err(|e| format!("[{}] {fn_name}: {e}", self.plugin_id))
    }
}

impl DeviceDriver for ScriptedDriver {
    fn plugin_id(&self) -> &str {
        &self.plugin_id
    }

    fn matches_vid_pid(&self, vid: u16, pid: u16) -> bool {
        self.vid_pid_pairs.iter().any(|&(v, p)| v == vid && p == pid)
    }

    fn is_connected(&self) -> bool {
        if !self.connected {
            return false;
        }
        !self.bridge.lock().map(|st| st.io_dead).unwrap_or(false)
    }

    fn connect(&mut self, api: &HidApi) -> Result<(), String> {
        {
            let mut st = self
                .bridge
                .lock()
                .map_err(|_| "bridge lock failed".to_string())?;
            st.close_all();
            st.io_dead = false;
            st.set_entries_from_api(api);
        }
        self.connected = false;
        let res = self.call_opt("connect", ())?;
        match res {
            Some(v) => {
                if let Some(ok) = v.try_cast::<bool>() {
                    self.connected = ok;
                    if ok {
                        Ok(())
                    } else {
                        Err(format!("{} не найдено", self.plugin_id))
                    }
                } else {
                    self.connected = true;
                    Ok(())
                }
            }
            None => Err(format!("{}: функция connect() не найдена", self.plugin_id)),
        }
    }

    fn disconnect(&mut self) {
        let _ = self.call_opt("disconnect", ());
        if let Ok(mut st) = self.bridge.lock() {
            st.close_all();
        }
        self.connected = false;
    }

    fn read_state(&mut self, state: &mut DeviceState) -> Result<(), String> {
        let Some(val) = self.call_opt("read_state", ())? else {
            state.connected = self.connected;
            return Ok(());
        };
        let Some(map) = val.try_cast::<Map>() else {
            return Err(format!("{}: read_state() должен вернуть map", self.plugin_id));
        };
        state.connected = self.connected;
        if let Some(m) = map.get("mode").and_then(|v| v.clone().try_cast::<String>()) {
            state.connection_mode = mode_from_str(&m);
        }
        if let Some(b) = map.get("brightness").and_then(|v| v.as_int().ok()) {
            state.brightness = b.clamp(0, 255) as u8;
        }
        if let Some(s) = map.get("speed").and_then(|v| v.as_int().ok()) {
            state.speed = s.clamp(0, 255) as u8;
        }
        if let Some(e) = map.get("effect_id").and_then(|v| v.as_int().ok()) {
            state.effect_id = e.clamp(0, 255) as u8;
        }
        if let Some(c) = map.get("colorful").and_then(|v| v.as_bool().ok()) {
            state.colorful = c;
        }
        if let Some(d) = map.get("dpi").and_then(|v| v.as_int().ok()) {
            state.dpi = d.clamp(0, 65535) as u16;
        }
        if let Some(r) = map.get("polling_rate").and_then(|v| v.as_int().ok()) {
            state.polling_rate = r.clamp(0, 65535) as u16;
        }
        if let Some(sl) = map.get("sleep_hw").and_then(|v| v.as_int().ok()) {
            state.sleep_hw = Some(sl.clamp(0, 255) as u8);
        }
        if let Some(bp) = map.get("battery_percent").and_then(|v| v.as_int().ok()) {
            state.battery_percent = Some(bp.clamp(0, 100) as u8);
        }
        state.last_error = None;
        Ok(())
    }

    fn poll_sync(&mut self, state: &mut DeviceState) -> bool {
        if !self.connected {
            return false;
        }
        let Ok(Some(val)) = self.call_opt("poll_sync", ()) else {
            return false;
        };
        let Some(map) = val.try_cast::<Map>() else {
            return false;
        };
        let mut changed = false;
        if let Some(e) = map.get("effect_id").and_then(|v| v.as_int().ok()) {
            let e = e.clamp(0, 255) as u8;
            if state.effect_id != e {
                state.effect_id = e;
                changed = true;
            }
        }
        if let Some(b) = map.get("brightness").and_then(|v| v.as_int().ok()) {
            let b = b.clamp(0, 255) as u8;
            if state.brightness != b {
                state.brightness = b;
                changed = true;
            }
        }
        if let Some(s) = map.get("speed").and_then(|v| v.as_int().ok()) {
            let s = s.clamp(0, 255) as u8;
            if state.speed != s {
                state.speed = s;
                changed = true;
            }
        }
        if let Some(c) = map.get("colorful").and_then(|v| v.as_bool().ok()) {
            if state.colorful != c {
                state.colorful = c;
                changed = true;
            }
        }
        if let Some(sl) = map.get("sleep_hw").and_then(|v| v.as_int().ok()) {
            let sl = sl.clamp(0, 255) as u8;
            if state.sleep_hw != Some(sl) {
                state.sleep_hw = Some(sl);
                changed = true;
            }
        }
        changed
    }

    fn set_brightness(&mut self, level: u8) -> Result<(), String> {
        let _ = self.call_opt("set_brightness", (level as INT,))?;
        Ok(())
    }

    fn set_color(&mut self, color: Rgb) -> Result<(), String> {
        let _ = self.call_opt(
            "set_color",
            (color.r as INT, color.g as INT, color.b as INT),
        )?;
        Ok(())
    }

    fn set_effect(&mut self, effect_id: u8) -> Result<(), String> {
        let _ = self.call_opt("set_effect", (effect_id as INT,))?;
        Ok(())
    }

    fn set_speed(&mut self, speed: u8) -> Result<(), String> {
        let _ = self.call_opt("set_speed", (speed as INT,))?;
        Ok(())
    }

    fn set_colorful(&mut self, enabled: bool) -> Result<(), String> {
        let _ = self.call_opt("set_colorful", (enabled,))?;
        Ok(())
    }

    fn set_key_colors(&mut self, colors: &[(u8, Rgb)]) -> Result<(), String> {
        let arr: Array = colors
            .iter()
            .map(|&(led, col)| {
                let mut m = Map::new();
                m.insert("led".into(), Dynamic::from_int(led as INT));
                m.insert("r".into(), Dynamic::from_int(col.r as INT));
                m.insert("g".into(), Dynamic::from_int(col.g as INT));
                m.insert("b".into(), Dynamic::from_int(col.b as INT));
                Dynamic::from_map(m)
            })
            .collect();
        let _ = self.call_opt("set_key_colors", (arr,))?;
        Ok(())
    }

    fn set_music_colors(&mut self, colors: &[(u8, Rgb)]) -> Result<(), String> {
        // Быстрый zero-allocation путь в Rust по спецификации из пака (`music_spec()`):
        // без запуска Rhai VM, без создания Map-ов, с предрасчитанной gamma-таблицей.
        if let Some(spec) = self.music_spec.as_ref() {
            if self.music_buf.len() != spec.report_len {
                self.music_buf.resize(spec.report_len, 0);
            }
            self.music_buf.fill(0);
            let hlen = spec.header.len().min(spec.report_len);
            self.music_buf[..hlen].copy_from_slice(&spec.header[..hlen]);
            for &(led, col) in colors {
                let idx = led as usize;
                if idx < spec.max_leds {
                    let base = spec.payload_offset + idx * 3;
                    self.music_buf[base] = srgb_to_led_fast(col.r);
                    self.music_buf[base + 1] = srgb_to_led_fast(col.g);
                    self.music_buf[base + 2] = srgb_to_led_fast(col.b);
                }
            }
            let handle = self
                .scope
                .get_value::<INT>("__kroma_music_unused")
                .unwrap_or(0);
            let _ = handle;
            if let Ok(mut st) = self.bridge.lock() {
                if st.io_dead {
                    return Ok(());
                }
                if let Some(dev) = st.handles.values().next() {
                    if let Err(e) = dev.send_feature_report(&self.music_buf) {
                        let msg = e.to_string();
                        crate::dlog!("[pack hid] fast music_report err: {msg}");
                        if msg.contains("0x0000048F") || msg.to_ascii_lowercase().contains("not connected") {
                            st.io_dead = true;
                        }
                    }
                }
            }
            return Ok(());
        }

        let arr: Array = colors
            .iter()
            .map(|&(led, col)| {
                let mut m = Map::new();
                m.insert("led".into(), Dynamic::from_int(led as INT));
                m.insert("r".into(), Dynamic::from_int(col.r as INT));
                m.insert("g".into(), Dynamic::from_int(col.g as INT));
                m.insert("b".into(), Dynamic::from_int(col.b as INT));
                Dynamic::from_map(m)
            })
            .collect();
        let _ = self.call_opt("set_music_colors", (arr,))?;
        Ok(())
    }

    fn set_dpi(&mut self, dpi: u16) -> Result<(), String> {
        let _ = self.call_opt("set_dpi", (dpi as INT,))?;
        Ok(())
    }

    fn set_polling_rate(&mut self, rate: u16) -> Result<(), String> {
        let _ = self.call_opt("set_polling_rate", (rate as INT,))?;
        Ok(())
    }

    fn set_sleep(&mut self, hw_value: u8) -> Result<(), String> {
        let _ = self.call_opt("set_sleep", (hw_value as INT,))?;
        Ok(())
    }

    fn reset_device(&mut self) -> Result<(), String> {
        let _ = self.call_opt("reset_device", ())?;
        Ok(())
    }
}
