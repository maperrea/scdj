//! Volume and mute, shared between the application and the audio callback.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

#[derive(Debug)]
struct State {
    /// The slider position (0.0..=1.0) as `f32` bits.
    level: AtomicU32,
    muted: AtomicBool,
}

/// The playback volume: a slider level plus a mute flag. Clones share the state, so the
/// application keeps one handle and every playback applies changes immediately (the audio
/// callback reads it on each buffer).
#[derive(Debug, Clone)]
pub struct Volume(Arc<State>);

impl Default for Volume {
    fn default() -> Self {
        Self(Arc::new(State {
            level: AtomicU32::new(1.0f32.to_bits()),
            muted: AtomicBool::new(false),
        }))
    }
}

impl Volume {
    /// Sets the slider level, clamped to 0.0..=1.0 (NaN counts as 0).
    pub fn set_level(&self, level: f32) {
        let level = if level.is_nan() {
            0.0
        } else {
            level.clamp(0.0, 1.0)
        };
        self.0.level.store(level.to_bits(), Ordering::Relaxed);
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.0.level.load(Ordering::Relaxed))
    }

    pub fn set_muted(&self, muted: bool) {
        self.0.muted.store(muted, Ordering::Relaxed);
    }

    pub fn is_muted(&self) -> bool {
        self.0.muted.load(Ordering::Relaxed)
    }

    /// The factor the samples are multiplied by: 0 when muted, else the level squared
    /// (loudness is perceived roughly logarithmically, so a linear factor would make the
    /// upper half of a slider seem to do nothing).
    pub fn gain(&self) -> f32 {
        if self.is_muted() {
            0.0
        } else {
            let level = self.level();
            level * level
        }
    }
}

/// Scales `samples` by `gain` (skipped at unity, the common case).
pub(crate) fn apply_gain(samples: &mut [f32], gain: f32) {
    if gain != 1.0 {
        for sample in samples {
            *sample *= gain;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_full_and_unmuted() {
        let volume = Volume::default();
        assert_eq!(volume.level(), 1.0);
        assert!(!volume.is_muted());
        assert_eq!(volume.gain(), 1.0);
    }

    #[test]
    fn gain_follows_a_squared_curve() {
        let volume = Volume::default();
        volume.set_level(0.5);
        assert_eq!(volume.gain(), 0.25);
        volume.set_level(0.0);
        assert_eq!(volume.gain(), 0.0);
    }

    #[test]
    fn level_is_clamped() {
        let volume = Volume::default();
        volume.set_level(3.0);
        assert_eq!(volume.level(), 1.0);
        volume.set_level(-1.0);
        assert_eq!(volume.level(), 0.0);
        volume.set_level(f32::NAN);
        assert_eq!(volume.level(), 0.0);
    }

    #[test]
    fn mute_silences_and_keeps_the_level() {
        let volume = Volume::default();
        volume.set_level(0.8);
        volume.set_muted(true);
        assert_eq!(volume.gain(), 0.0);
        volume.set_muted(false);
        assert_eq!(volume.level(), 0.8);
        assert!(volume.gain() > 0.0);
    }

    #[test]
    fn clones_share_state() {
        let volume = Volume::default();
        let other = volume.clone();
        other.set_level(0.5);
        other.set_muted(true);
        assert_eq!(volume.level(), 0.5);
        assert!(volume.is_muted());
    }

    #[test]
    fn apply_gain_scales_samples() {
        let mut samples = [0.5, -1.0, 0.25];
        apply_gain(&mut samples, 0.5);
        assert_eq!(samples, [0.25, -0.5, 0.125]);
        apply_gain(&mut samples, 0.0);
        assert_eq!(samples, [0.0, 0.0, 0.0]);
    }
}
