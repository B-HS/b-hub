use std::f64::consts::PI;

use crate::javascript::number::round;

const SAMPLE_RATE: u32 = 44_100;
const BYTES_PER_SAMPLE: u16 = 2;
const PCM: u16 = 1;
const CHANNELS: u16 = 1;
const HEADER_LENGTH: u32 = 44;
const LOUDNESS: f64 = 0.6;
/// The last samples get quieter, so that the sound ends without a pop.
const FADE_SAMPLES: u32 = 32;

/// A short tone that dies away.
pub struct Click {
    pub frequency_hz: f64,
    pub duration_ms: u32,
    pub decay_ms: u32,
}

pub const HIT: Click = Click {
    frequency_hz: 2000.0,
    duration_ms: 30,
    decay_ms: 8,
};
pub const COUNT: Click = Click {
    frequency_hz: 1000.0,
    duration_ms: 60,
    decay_ms: 20,
};

impl Click {
    /// Writes the sound as a WAVE file.
    pub fn to_wav(&self) -> Vec<u8> {
        let sample_count = SAMPLE_RATE * self.duration_ms / 1000;
        let data_length = sample_count * u32::from(BYTES_PER_SAMPLE);
        let mut bytes = Vec::with_capacity((HEADER_LENGTH + data_length) as usize);
        bytes.extend(b"RIFF");
        bytes.extend((HEADER_LENGTH - 8 + data_length).to_le_bytes());
        bytes.extend(b"WAVEfmt ");
        bytes.extend(16_u32.to_le_bytes());
        bytes.extend(PCM.to_le_bytes());
        bytes.extend(CHANNELS.to_le_bytes());
        bytes.extend(SAMPLE_RATE.to_le_bytes());
        bytes.extend((SAMPLE_RATE * u32::from(CHANNELS * BYTES_PER_SAMPLE)).to_le_bytes());
        bytes.extend((CHANNELS * BYTES_PER_SAMPLE).to_le_bytes());
        bytes.extend((BYTES_PER_SAMPLE * 8).to_le_bytes());
        bytes.extend(b"data");
        bytes.extend(data_length.to_le_bytes());
        bytes.extend((0..sample_count).flat_map(|index| (round(self.sample(index, sample_count)) as i16).to_le_bytes()));
        bytes
    }

    fn sample(&self, index: u32, sample_count: u32) -> f64 {
        let rate = f64::from(SAMPLE_RATE);
        let decay_samples = (rate * f64::from(self.decay_ms)) / 1000.0;
        let left = sample_count - 1 - index;
        let fade = if left >= FADE_SAMPLES {
            1.0
        } else {
            f64::from(left) / f64::from(FADE_SAMPLES - 1)
        };
        let at = f64::from(index);
        let wave = ((2.0 * PI * self.frequency_hz * at) / rate).sin() * (-at / decay_samples).exp();
        LOUDNESS * f64::from(i16::MAX) * wave * fade
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sine of another machine may differ in the last digit, which must not change a byte.
    #[test]
    fn has_no_sample_that_could_round_either_way() {
        for click in [HIT, COUNT] {
            let sample_count = SAMPLE_RATE * click.duration_ms / 1000;
            for index in 0..sample_count {
                let sample = click.sample(index, sample_count);
                assert!((sample - sample.floor() - 0.5).abs() > 1e-6, "{index}: {sample}");
            }
        }
    }
}
