//! Hardware-independent capture buffer and warmup/recording state machine.

/// Capture lifecycle used by the daemon and unit tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CapturePhase {
    Idle,
    Recording,
    WarmingUp,
}

/// In-memory sample buffer with the same start/stop/warmup rules as
/// [`super::capture::AudioCapture`], without opening an input device.
#[derive(Debug, Clone)]
pub struct CaptureSession {
    phase: CapturePhase,
    samples: Vec<f32>,
}

impl Default for CaptureSession {
    fn default() -> Self {
        Self::new()
    }
}

impl CaptureSession {
    pub fn new() -> Self {
        Self {
            phase: CapturePhase::Idle,
            samples: Vec::new(),
        }
    }

    pub fn phase(&self) -> CapturePhase {
        self.phase
    }

    pub fn is_recording(&self) -> bool {
        self.phase == CapturePhase::Recording
    }

    pub fn is_warming_up(&self) -> bool {
        self.phase == CapturePhase::WarmingUp
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    /// Begin a user recording. A second start while already recording is a no-op.
    /// Warmup is cancelled so a hotkey press is never dropped.
    pub fn start_recording(&mut self) {
        if self.phase == CapturePhase::Recording {
            return;
        }
        self.samples.clear();
        self.phase = CapturePhase::Recording;
    }

    /// Start a warmup capture. Returns false when a real recording is already
    /// in progress so the live buffer is left untouched.
    pub fn start_warmup(&mut self) -> bool {
        if self.phase == CapturePhase::Recording {
            return false;
        }
        self.samples.clear();
        self.phase = CapturePhase::WarmingUp;
        true
    }

    pub fn push_samples(&mut self, samples: &[f32]) {
        if self.phase != CapturePhase::Idle {
            self.samples.extend_from_slice(samples);
        }
    }

    /// Stop recording or warmup and take the captured samples.
    pub fn stop(&mut self) -> Vec<f32> {
        self.phase = CapturePhase::Idle;
        std::mem::take(&mut self.samples)
    }

    /// Warmup succeeds when any samples arrived.
    pub fn finish_warmup(&mut self) -> bool {
        if self.phase != CapturePhase::WarmingUp {
            return self.phase == CapturePhase::Recording;
        }
        let captured = self.stop();
        !captured.is_empty()
    }
}
