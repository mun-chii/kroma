use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use std::f32::consts::TAU;
use std::sync::{Arc, Mutex};

pub const NUM_BANDS: usize = 16;
const WINDOW_SIZE: usize = 512;

/// Частоты 16 полос (логарифмически от баса 60 Гц до высоких 8 кГц).
const BAND_FREQS: [f32; NUM_BANDS] = [
    60.0, 85.0, 120.0, 170.0, 240.0, 340.0, 480.0, 680.0, 960.0, 1350.0, 1900.0, 2700.0, 3800.0,
    5200.0, 6600.0, 8200.0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioMode {
    Equalizer,
    Pulse,
}

#[derive(Debug, Clone, Copy)]
pub struct AudioFrame {
    pub level: f32,
    pub bass: f32,
    pub bands: [f32; NUM_BANDS],
}

impl Default for AudioFrame {
    fn default() -> Self {
        Self {
            level: 0.0,
            bass: 0.0,
            bands: [0.0; NUM_BANDS],
        }
    }
}

struct AnalyzerState {
    ring: [f32; WINDOW_SIZE],
    pos: usize,
    sample_rate: f32,
    peak: f32,
    frame: AudioFrame,
    samples_since_eval: usize,
}

impl AnalyzerState {
    fn new(sample_rate: f32) -> Self {
        Self {
            ring: [0.0; WINDOW_SIZE],
            pos: 0,
            sample_rate: sample_rate.max(8000.0),
            peak: 0.08,
            frame: AudioFrame::default(),
            samples_since_eval: 0,
        }
    }

    fn push_sample(&mut self, mono: f32) {
        self.ring[self.pos] = mono;
        self.pos = (self.pos + 1) % WINDOW_SIZE;
        self.samples_since_eval = self.samples_since_eval.saturating_add(1);
    }

    fn compute(&mut self) {
        // RMS громкости по текущему окну
        let mut sum_sq = 0.0_f32;
        for &s in &self.ring {
            sum_sq += s * s;
        }
        let rms = (sum_sq / WINDOW_SIZE as f32).sqrt();

        // Плавная авто-регулировка усиления (AGC), чтобы и тихое, и громкое аудио смотрелось живо
        self.peak = (self.peak * 0.992).max(rms).max(0.03);
        let raw_level = (rms / self.peak).clamp(0.0, 1.0);
        let smooth_lvl = if raw_level > self.frame.level {
            self.frame.level * 0.35 + raw_level * 0.65
        } else {
            self.frame.level * 0.82 + raw_level * 0.18
        };
        self.frame.level = smooth_lvl;

        // 16 полос через алгоритм Гёрцеля с окном Ханна
        let mut raw_bands = [0.0_f32; NUM_BANDS];
        for (bi, &freq) in BAND_FREQS.iter().enumerate() {
            let k = (WINDOW_SIZE as f32 * freq / self.sample_rate).round();
            let omega = TAU * k / WINDOW_SIZE as f32;
            let coeff = 2.0 * omega.cos();
            let mut s1 = 0.0_f32;
            let mut s2 = 0.0_f32;
            for i in 0..WINDOW_SIZE {
                let idx = (self.pos + i) % WINDOW_SIZE;
                let win = 0.5 * (1.0 - (TAU * i as f32 / (WINDOW_SIZE - 1) as f32).cos());
                let x = self.ring[idx] * win;
                let s0 = x + coeff * s1 - s2;
                s2 = s1;
                s1 = s0;
            }
            let mag = (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0).sqrt() / (WINDOW_SIZE as f32 * 0.25);
            // Лёгкая компенсация высоких частот, чтобы правая часть клавиатуры тоже оживала
            let tilt = 1.0 + (bi as f32 / NUM_BANDS as f32) * 1.4;
            raw_bands[bi] = (mag * tilt / self.peak).clamp(0.0, 1.0);
        }

        for i in 0..NUM_BANDS {
            let prev = self.frame.bands[i];
            let next = raw_bands[i];
            self.frame.bands[i] = if next > prev {
                prev * 0.30 + next * 0.70
            } else {
                prev * 0.78 + next * 0.22
            };
        }

        let bass_raw = (self.frame.bands[0] + self.frame.bands[1] + self.frame.bands[2]) / 3.0;
        self.frame.bass = if bass_raw > self.frame.bass {
            self.frame.bass * 0.25 + bass_raw * 0.75
        } else {
            self.frame.bass * 0.80 + bass_raw * 0.20
        };
    }
}

/// Лёгкий потокобезопасный читатель спектра для фонового потока и превью UI.
#[derive(Clone)]
pub struct AudioReader {
    state: Arc<Mutex<AnalyzerState>>,
}

impl AudioReader {
    pub fn snapshot(&self) -> AudioFrame {
        self.state
            .lock()
            .map(|mut g| {
                if g.samples_since_eval > 0 {
                    g.samples_since_eval = 0;
                    g.compute();
                }
                g.frame
            })
            .unwrap_or_default()
    }
}

/// Захватывает системный аудиопоток (на Windows через WASAPI Loopback) и отдаёт спектр.
pub struct AudioVisualizer {
    _stream: Stream,
    state: Arc<Mutex<AnalyzerState>>,
}

impl AudioVisualizer {
    pub fn start() -> Result<Self, String> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| "Аудиовыход не найден".to_string())?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("Не удалось получить формат аудио: {e}"))?;
        let sample_rate = supported.sample_rate() as f32;
        let channels = supported.channels() as usize;
        let fmt = supported.sample_format();
        let config: StreamConfig = supported.into();

        let state = Arc::new(Mutex::new(AnalyzerState::new(sample_rate)));
        let st_cb = Arc::clone(&state);

        let err_fn = |err| {
            crate::dlog!("[audio] ошибка потока: {err}");
        };

        let stream = match fmt {
            SampleFormat::F32 => {
                let st = st_cb;
                device.build_input_stream(
                    config,
                    move |data: &[f32], _| {
                        if let Ok(mut g) = st.try_lock() {
                            for frame in data.chunks(channels.max(1)) {
                                let sum: f32 = frame.iter().copied().sum();
                                g.push_sample(sum / frame.len().max(1) as f32);
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::I16 => {
                let st = st_cb;
                device.build_input_stream(
                    config,
                    move |data: &[i16], _| {
                        if let Ok(mut g) = st.try_lock() {
                            for frame in data.chunks(channels.max(1)) {
                                let sum: f32 = frame.iter().map(|&v| v as f32 / 32768.0).sum();
                                g.push_sample(sum / frame.len().max(1) as f32);
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::U16 => {
                let st = st_cb;
                device.build_input_stream(
                    config,
                    move |data: &[u16], _| {
                        if let Ok(mut g) = st.try_lock() {
                            for frame in data.chunks(channels.max(1)) {
                                let sum: f32 =
                                    frame.iter().map(|&v| (v as f32 - 32768.0) / 32768.0).sum();
                                g.push_sample(sum / frame.len().max(1) as f32);
                            }
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => return Err(format!("Неподдерживаемый формат аудио: {other:?}")),
        }
        .map_err(|e| format!("Не удалось открыть аудиопоток: {e}"))?;

        stream
            .play()
            .map_err(|e| format!("Не удалось запустить захват аудио: {e}"))?;

        crate::dlog!("[audio] loopback запущен ({sample_rate:.0} Hz, {channels} ch)");
        Ok(Self {
            _stream: stream,
            state,
        })
    }

    pub fn reader(&self) -> AudioReader {
        AudioReader {
            state: Arc::clone(&self.state),
        }
    }

    pub fn snapshot(&self) -> AudioFrame {
        self.state
            .lock()
            .map(|mut g| {
                if g.samples_since_eval > 0 {
                    g.samples_since_eval = 0;
                    g.compute();
                }
                g.frame
            })
            .unwrap_or_default()
    }
}
