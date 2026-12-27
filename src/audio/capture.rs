use crate::error::{Result, WhisperTalkError};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, StreamConfig};
use parking_lot::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::sleep;

/// Longest wait at stop for audio the device has captured but not delivered.
const TAIL_TIMEOUT: Duration = Duration::from_millis(300);

pub struct AudioCapture {
    is_recording: Arc<AtomicBool>,
    audio_buffer: Arc<Mutex<Vec<f32>>>,
    audio_level: Arc<AtomicU32>,
    stream_error: Arc<Mutex<Option<String>>>,
    device_id: Arc<Mutex<Option<u32>>>,
    device_name: Arc<Mutex<Option<String>>>,
    device_vendor_id: Arc<Mutex<Option<String>>>,
    device_model_id: Arc<Mutex<Option<String>>>,
    #[allow(dead_code)]
    sample_rate: u32,
    target_sample_rate: u32,
    target_channels: u16,
    zero_volume_threshold: f32,
    stream: Arc<Mutex<Option<cpal::Stream>>>,
    recovery_in_progress: Arc<AtomicBool>,
    abort_recovery: Arc<AtomicBool>,
    is_recovering: Arc<AtomicBool>,
}

impl AudioCapture {
    pub fn new(config: &crate::types::AudioConfig) -> Result<Self> {
        let _host = cpal::default_host();

        Ok(Self {
            is_recording: Arc::new(AtomicBool::new(false)),
            audio_buffer: Arc::new(Mutex::new(Vec::new())),
            audio_level: Arc::new(AtomicU32::new(0)),
            stream_error: Arc::new(Mutex::new(None)),
            device_id: Arc::new(Mutex::new(config.device_id)),
            device_name: Arc::new(Mutex::new(config.device_name.clone())),
            device_vendor_id: Arc::new(Mutex::new(config.device_vendor_id.clone())),
            device_model_id: Arc::new(Mutex::new(config.device_model_id.clone())),
            sample_rate: 16000,
            target_sample_rate: 16000,
            target_channels: 1,
            zero_volume_threshold: config.zero_volume_threshold,
            stream: Arc::new(Mutex::new(None)),
            recovery_in_progress: Arc::new(AtomicBool::new(false)),
            abort_recovery: Arc::new(AtomicBool::new(false)),
            is_recovering: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn enumerate_devices(&self) -> Result<Vec<DeviceInfo>> {
        let host = cpal::default_host();

        let mut devices = Vec::new();
        let devices_iter = host
            .input_devices()
            .map_err(|e| WhisperTalkError::Audio(format!("Failed to enumerate devices: {}", e)))?;

        for (index, device) in devices_iter.enumerate() {
            if let Ok(name) = device.description() {
                if let Ok(default_config) = device.default_input_config() {
                    let default_sr: u32 = default_config.sample_rate();
                    devices.push(DeviceInfo {
                        name: name.name().to_string(),
                        id: Some(index as u32),
                        default_sample_rate: default_sr,
                        max_channels: default_config.channels(),
                    });
                }
            }
        }
        Ok(devices)
    }

    pub fn take_stream_error(&self) -> Option<String> {
        self.stream_error.lock().take()
    }

    pub fn get_audio_level(&self) -> f32 {
        let level = self.audio_level.load(Ordering::Relaxed);
        f32::from_bits(level)
    }

    pub fn is_recording(&self) -> bool {
        self.is_recording.load(Ordering::Relaxed)
    }

    pub fn start_recording(&mut self) -> Result<()> {
        if self.is_recording.load(Ordering::Relaxed) {
            return Ok(());
        }
        *self.audio_buffer.lock() = Vec::new();
        self.audio_level.store(0u32, Ordering::Relaxed);

        // Set before the stream starts so its first period is not dropped.
        self.is_recording.store(true, Ordering::Relaxed);
        if let Err(e) = self.initialize_stream() {
            self.is_recording.store(false, Ordering::Relaxed);
            return Err(e);
        }

        Ok(())
    }

    /// Opens and closes the input once and reports whether audio arrived. A
    /// device not opened since the audio server started loses the first
    /// ~220 ms of the next recording.
    pub fn warm_up(&mut self) -> Result<bool> {
        if self.is_recording() {
            return Ok(true);
        }
        self.start_recording()?;
        Ok(!self.stop_recording()?.is_empty())
    }

    pub fn stop_recording(&mut self) -> Result<Vec<f32>> {
        // Audio reaches the buffer a period or two after it is captured.
        // Keep the stream open until two more periods arrive so the end of
        // the last word before the stop request is not cut off.
        let deadline = Instant::now() + TAIL_TIMEOUT;
        let mut len = self.audio_buffer.lock().len();
        let mut periods = 0;
        while periods < 2 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
            let grown = self.audio_buffer.lock().len();
            if grown != len {
                len = grown;
                periods += 1;
            }
        }

        self.is_recording.store(false, Ordering::Relaxed);

        self.terminate_stream();

        let mut audio_data = std::mem::take(&mut *self.audio_buffer.lock());

        // Resample if necessary
        if self.sample_rate != self.target_sample_rate {
            println!(
                "Resampling from {}Hz to {}Hz",
                self.sample_rate, self.target_sample_rate
            );
            audio_data = self.resample_audio(&audio_data)?;
        }

        Ok(audio_data)
    }

    fn resample_audio(&self, input: &[f32]) -> Result<Vec<f32>> {
        crate::audio::resample::resample_to_16khz(input, self.sample_rate, 1)
            .map_err(|e| WhisperTalkError::Audio(format!("Failed to resample audio: {}", e)))
    }

    fn find_device(&self) -> Result<cpal::Device> {
        let host = cpal::default_host();
        let devices: Vec<_> = host
            .input_devices()
            .map_err(|e| WhisperTalkError::Audio(format!("Failed to enumerate devices: {}", e)))?
            .collect();

        let vendor_id = self.device_vendor_id.lock().clone();
        let model_id = self.device_model_id.lock().clone();
        let name = self.device_name.lock().clone();
        let id = *self.device_id.lock();

        if let (Some(vid), Some(mid)) = (&vendor_id, &model_id) {
            for device in &devices {
                if let Ok(device_name) = device.description() {
                    let device_str = device_name.name();
                    if device_str.contains(vid) && device_str.contains(mid) {
                        return Ok(device.clone());
                    }
                }
            }
        }

        if let Some(device_name) = &name {
            for device in &devices {
                if let Ok(dname) = device.description() {
                    if dname.name() == *device_name {
                        return Ok(device.clone());
                    }
                }
            }
        }

        if let Some(id) = id {
            if let Some(device) = devices.get(id as usize) {
                return Ok(device.clone());
            }
        }

        host.default_input_device()
            .ok_or_else(|| WhisperTalkError::Audio("No default input device found".to_string()))
    }

    fn initialize_stream(&mut self) -> Result<()> {
        let device = self.find_device()?;

        let device_name = device
            .description()
            .map(|d| d.name().to_string())
            .unwrap_or_else(|_| "Unknown".to_string());
        println!("Using audio device: {}", device_name);

        let supported_config = device.default_input_config().map_err(|e| {
            WhisperTalkError::Audio(format!("Failed to get default input config: {}", e))
        })?;
        let sample_format = supported_config.sample_format();
        let config: StreamConfig = supported_config.into();
        let input_sample_rate: u32 = config.sample_rate;
        let input_channels = config.channels;

        self.sample_rate = input_sample_rate; // Store actual sample rate

        let stream = match sample_format {
            SampleFormat::F32 => self.build_stream::<f32>(&device, &config, input_channels)?,
            SampleFormat::I16 => self.build_stream::<i16>(&device, &config, input_channels)?,
            SampleFormat::U16 => self.build_stream::<u16>(&device, &config, input_channels)?,
            SampleFormat::I8 => self.build_stream::<i8>(&device, &config, input_channels)?,
            SampleFormat::U8 => self.build_stream::<u8>(&device, &config, input_channels)?,
            SampleFormat::I32 => self.build_stream::<i32>(&device, &config, input_channels)?,
            SampleFormat::I64 => self.build_stream::<i64>(&device, &config, input_channels)?,
            SampleFormat::U32 => self.build_stream::<u32>(&device, &config, input_channels)?,
            SampleFormat::U64 => self.build_stream::<u64>(&device, &config, input_channels)?,
            SampleFormat::F64 => self.build_stream::<f64>(&device, &config, input_channels)?,
            _ => {
                return Err(WhisperTalkError::Audio(format!(
                    "Unsupported sample format: {:?}",
                    sample_format
                )))
            }
        };

        *self.stream.lock() = Some(stream);
        Ok(())
    }

    fn build_stream<T>(
        &mut self,
        device: &cpal::Device,
        config: &StreamConfig,
        input_channels: u16,
    ) -> Result<cpal::Stream>
    where
        T: cpal::Sample + cpal::SizedSample + Send + Sync + 'static,
        f32: cpal::FromSample<T>,
    {
        let config_clone = *config;
        let is_recording_clone = self.is_recording.clone();
        let audio_buffer_clone = self.audio_buffer.clone();
        let audio_level_clone = self.audio_level.clone();
        let stream_error = self.stream_error.clone();
        let _target_sample_rate = self.target_sample_rate;
        let target_channels = self.target_channels;
        let input_channels = input_channels as usize;
        let target_channels = target_channels as usize;
        let _zero_volume_threshold = self.zero_volume_threshold;

        let stream = device.build_input_stream(
            config_clone,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                if !is_recording_clone.load(Ordering::Relaxed) {
                    return;
                }

                let mut samples: Vec<f32> = data.iter().map(|&s| f32::from_sample(s)).collect();

                let rms = calculate_rms(&samples);
                audio_level_clone.store(rms.to_bits(), Ordering::Relaxed);

                if input_channels > 1 && target_channels == 1 {
                    samples = stereo_to_mono(&samples, input_channels);
                }

                // Removed realtime resampling
                // if let Some(resampler) = resampler_clone.lock().as_mut() { ... }

                audio_buffer_clone.lock().extend_from_slice(&samples);
            },
            move |err| {
                let message = format!("Audio stream error: {err}");
                eprintln!("{message}");
                *stream_error.lock() = Some(message);
            },
            None,
        )?;

        stream.play()?;

        Ok(stream)
    }

    fn terminate_stream(&self) {
        if let Some(stream) = self.stream.lock().take() {
            let _ = stream.pause();
        }
    }

    pub fn recover_stream(&mut self) -> Result<()> {
        // Try to atomically set recovery_in_progress from false to true
        // If it's already true, recovery is in progress
        if self
            .recovery_in_progress
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return Err(WhisperTalkError::Audio(
                "Recovery already in progress".to_string(),
            ));
        }

        self.is_recovering.store(true, Ordering::Relaxed);

        let result = self.do_recover_stream();

        self.is_recovering.store(false, Ordering::Relaxed);
        self.abort_recovery.store(false, Ordering::Relaxed);
        self.recovery_in_progress.store(false, Ordering::SeqCst);

        result
    }

    fn do_recover_stream(&mut self) -> Result<()> {
        let was_recording = self.is_recording.load(Ordering::Relaxed);
        if !was_recording {
            return Ok(());
        }

        self.terminate_stream();

        let timeouts = [10, 50, 100, 500, 1000, 2000];

        for (attempt, &timeout) in timeouts.iter().enumerate() {
            if self.abort_recovery.load(Ordering::Relaxed) {
                return Err(WhisperTalkError::Audio("Recovery aborted".to_string()));
            }

            eprintln!(
                "Recovery attempt {} of {} (timeout: {}ms)",
                attempt + 1,
                timeouts.len(),
                timeout
            );

            std::thread::sleep(Duration::from_millis(timeout));

            if let Ok(()) = self.initialize_stream() {
                eprintln!("Stream recovered successfully on attempt {}", attempt + 1);
                return Ok(());
            }
        }

        Err(WhisperTalkError::Audio(
            "Failed to recover audio stream".to_string(),
        ))
    }

    #[allow(dead_code)]
    pub async fn background_recover_stream(&mut self) -> Result<()> {
        let was_recording = self.is_recording.load(Ordering::Relaxed);
        if !was_recording {
            return Ok(());
        }

        let recovery_interval_ms = 2000;
        let max_retries = 6;

        for attempt in 0..max_retries {
            if self.abort_recovery.load(Ordering::Relaxed) {
                return Err(WhisperTalkError::Audio("Recovery aborted".to_string()));
            }

            sleep(Duration::from_millis(recovery_interval_ms)).await;

            if let Ok(()) = self.recover_stream() {
                eprintln!("Background recovery succeeded on attempt {}", attempt + 1);
                return Ok(());
            }

            eprintln!("Background recovery attempt {} failed", attempt + 1);
        }

        Err(WhisperTalkError::Audio(format!(
            "Background recovery failed after {} attempts",
            max_retries
        )))
    }

    #[allow(dead_code)]
    pub fn abort_recovery(&self) {
        self.abort_recovery.store(true, Ordering::Relaxed);
    }

    #[allow(dead_code)]
    pub fn is_recovering(&self) -> bool {
        self.is_recovering.load(Ordering::Relaxed)
    }

    pub fn detect_zero_volume(&self, audio: &[f32]) -> bool {
        audio
            .iter()
            .all(|&sample| sample.abs() < self.zero_volume_threshold)
    }
}

/// Peak and RMS level in dBFS, floored at -120.
pub fn levels_dbfs(audio: &[f32]) -> (f32, f32) {
    let peak = audio.iter().fold(0.0f32, |peak, s| peak.max(s.abs()));
    let dbfs = |level: f32| 20.0 * level.max(1e-6).log10();
    (dbfs(peak), dbfs(calculate_rms(audio)))
}

fn calculate_rms(audio: &[f32]) -> f32 {
    if audio.is_empty() {
        return 0.0;
    }
    let sum: f32 = audio.iter().map(|&x| x * x).sum();
    (sum / audio.len() as f32).sqrt()
}

fn stereo_to_mono(stereo: &[f32], channels: usize) -> Vec<f32> {
    let mut mono = Vec::with_capacity(stereo.len() / channels);
    for chunk in stereo.chunks(channels) {
        // Use the first channel (usually left/mono) instead of averaging
        // This matches the Python implementation and avoids mixing in noise from empty channels
        if let Some(&sample) = chunk.first() {
            mono.push(sample);
        }
    }
    mono
}

#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub name: String,
    pub id: Option<u32>,
    pub default_sample_rate: u32,
    #[allow(dead_code)]
    pub max_channels: u16,
}

impl Drop for AudioCapture {
    fn drop(&mut self) {
        self.is_recording.store(false, Ordering::Relaxed);
        self.abort_recovery.store(true, Ordering::Relaxed);
        self.terminate_stream();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stop_keeps_audio_delivered_just_after_the_stop_request() {
        let mut capture = AudioCapture::new(&crate::types::AudioConfig::default()).unwrap();
        capture.is_recording.store(true, Ordering::Relaxed);
        let buffer = capture.audio_buffer.clone();
        // Stands in for the device handing over its last two periods late.
        let device = std::thread::spawn(move || {
            for _ in 0..2 {
                std::thread::sleep(Duration::from_millis(20));
                buffer.lock().extend_from_slice(&[0.5; 160]);
            }
        });

        let audio = capture.stop_recording().unwrap();
        device.join().unwrap();

        assert_eq!(audio.len(), 320);
    }

    #[test]
    fn levels_are_reported_in_dbfs() {
        let (peak, rms) = levels_dbfs(&[0.5, -0.5]);
        assert!((peak + 6.02).abs() < 0.01 && (rms + 6.02).abs() < 0.01);
        assert_eq!(levels_dbfs(&[]), (-120.0, -120.0));
    }

    #[test]
    fn warm_up_leaves_a_recording_in_progress_alone() {
        let mut capture = AudioCapture::new(&crate::types::AudioConfig::default()).unwrap();
        capture.is_recording.store(true, Ordering::Relaxed);
        capture.audio_buffer.lock().extend_from_slice(&[0.5; 160]);

        assert!(capture.warm_up().unwrap());

        assert!(capture.is_recording());
        assert_eq!(capture.audio_buffer.lock().len(), 160);
    }
}
