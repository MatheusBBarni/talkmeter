//! The recorded speech.

use std::fmt;
use std::time::Duration;

/// Samples per second of every [`AudioClip`].
pub const SAMPLE_RATE: u32 = 16_000;

/// A finished recording: 16-bit samples, 16 kHz, mono.
///
/// It lives in memory only, and its `Debug` shows nothing but the length.
#[derive(Clone, PartialEq, Eq)]
pub struct AudioClip {
    samples: Vec<i16>,
}

impl AudioClip {
    pub fn new(samples: Vec<i16>) -> Self {
        Self { samples }
    }

    pub fn duration(&self) -> Duration {
        let samples = u32::try_from(self.samples.len()).unwrap_or(u32::MAX);
        Duration::from_secs(1) * samples / SAMPLE_RATE
    }

    /// The samples as little-endian bytes.
    pub fn to_pcm(&self) -> Vec<u8> {
        self.samples.iter().flat_map(|s| s.to_le_bytes()).collect()
    }
}

impl fmt::Debug for AudioClip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AudioClip({:?})", self.duration())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_comes_from_the_number_of_samples() {
        assert_eq!(AudioClip::new(vec![]).duration(), Duration::ZERO);
        assert_eq!(
            AudioClip::new(vec![0; 24_000]).duration(),
            Duration::from_millis(1_500)
        );
        let limit = AudioClip::new(vec![0; 16_000 * 600]);
        assert_eq!(limit.duration(), Duration::from_secs(600));
    }

    #[test]
    fn samples_are_little_endian() {
        let clip = AudioClip::new(vec![1, -2]);
        assert_eq!(clip.to_pcm(), [0x01, 0x00, 0xFE, 0xFF]);
    }

    #[test]
    fn debug_does_not_show_the_speech() {
        let clip = AudioClip::new(vec![12_345; 16_000]);
        assert_eq!(format!("{clip:?}"), "AudioClip(1s)");
    }
}
