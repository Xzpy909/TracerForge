//! Fits sound to the speakers and to the sample rate of the sound card.

use std::f64::consts::PI;

/// Where a channel belongs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    FrontLeft,
    FrontRight,
    FrontCenter,
    LowFrequency,
    BackLeft,
    BackRight,
    FrontLeftOfCenter,
    FrontRightOfCenter,
    BackCenter,
    SideLeft,
    SideRight,
    TopFrontLeft,
    TopFrontRight,
    Unknown,
}

use Speaker::*;

impl From<aac_tracer::Speaker> for Speaker {
    fn from(speaker: aac_tracer::Speaker) -> Speaker {
        use aac_tracer::Speaker as Aac;
        match speaker {
            Aac::FrontLeft => FrontLeft,
            Aac::FrontRight => FrontRight,
            Aac::FrontCenter => FrontCenter,
            Aac::LowFrequency => LowFrequency,
            Aac::BackLeft => BackLeft,
            Aac::BackRight => BackRight,
            Aac::FrontLeftOfCenter => FrontLeftOfCenter,
            Aac::FrontRightOfCenter => FrontRightOfCenter,
            Aac::BackCenter => BackCenter,
            Aac::SideLeft => SideLeft,
            Aac::SideRight => SideRight,
            Aac::TopFrontLeft => TopFrontLeft,
            Aac::TopFrontRight => TopFrontRight,
            _ => Unknown,
        }
    }
}

impl From<audio_tracer::Speaker> for Speaker {
    fn from(speaker: audio_tracer::Speaker) -> Speaker {
        use audio_tracer::Speaker as Sound;
        match speaker {
            Sound::FrontLeft => FrontLeft,
            Sound::FrontRight => FrontRight,
            Sound::FrontCenter => FrontCenter,
            Sound::LowFrequency => LowFrequency,
            Sound::BackLeft => BackLeft,
            Sound::BackRight => BackRight,
            Sound::FrontLeftOfCenter => FrontLeftOfCenter,
            Sound::FrontRightOfCenter => FrontRightOfCenter,
            Sound::BackCenter => BackCenter,
            Sound::SideLeft => SideLeft,
            Sound::SideRight => SideRight,
            Sound::TopFrontLeft => TopFrontLeft,
            Sound::TopFrontRight => TopFrontRight,
            _ => Unknown,
        }
    }
}

impl Speaker {
    /// The order of channels in WAV files and for the sound card.
    pub fn of_wave(channels: usize) -> Vec<Speaker> {
        match channels {
            1 => vec![FrontCenter],
            2 => vec![FrontLeft, FrontRight],
            3 => vec![FrontLeft, FrontRight, FrontCenter],
            4 => vec![FrontLeft, FrontRight, BackLeft, BackRight],
            5 => vec![FrontLeft, FrontRight, FrontCenter, BackLeft, BackRight],
            6 => vec![
                FrontLeft,
                FrontRight,
                FrontCenter,
                LowFrequency,
                BackLeft,
                BackRight,
            ],
            7 => vec![
                FrontLeft,
                FrontRight,
                FrontCenter,
                LowFrequency,
                BackCenter,
                SideLeft,
                SideRight,
            ],
            8 => {
                let mut speakers = Speaker::of_wave(6);
                speakers.extend([SideLeft, SideRight]);
                speakers
            }
            _ => vec![Unknown; channels],
        }
    }

    /// The order of channels in Opus and Vorbis (RFC 7845, section 5.1.1.2).
    pub fn of_opus(channels: usize) -> Vec<Speaker> {
        match channels {
            1 | 2 => Speaker::of_wave(channels),
            3 => vec![FrontLeft, FrontCenter, FrontRight],
            4 => vec![FrontLeft, FrontRight, BackLeft, BackRight],
            5 => vec![FrontLeft, FrontCenter, FrontRight, BackLeft, BackRight],
            6 => vec![
                FrontLeft,
                FrontCenter,
                FrontRight,
                BackLeft,
                BackRight,
                LowFrequency,
            ],
            7 => vec![
                FrontLeft,
                FrontCenter,
                FrontRight,
                SideLeft,
                SideRight,
                BackCenter,
                LowFrequency,
            ],
            8 => vec![
                FrontLeft,
                FrontCenter,
                FrontRight,
                SideLeft,
                SideRight,
                BackLeft,
                BackRight,
                LowFrequency,
            ],
            _ => vec![Unknown; channels],
        }
    }

    /// Which other speakers can stand in, with how much of the sound each gets.
    fn substitutes(self) -> &'static [&'static [(Speaker, f32)]] {
        const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;
        match self {
            FrontLeft | FrontRight => &[&[(FrontCenter, HALF)]],
            FrontCenter => &[&[(FrontLeft, HALF), (FrontRight, HALF)]],
            // Small speakers cannot play it, and it would only distort the rest.
            LowFrequency => &[],
            BackLeft => &[
                &[(SideLeft, 1.0)],
                &[(FrontLeft, HALF)],
                &[(FrontCenter, 0.5)],
            ],
            BackRight => &[
                &[(SideRight, 1.0)],
                &[(FrontRight, HALF)],
                &[(FrontCenter, 0.5)],
            ],
            SideLeft => &[
                &[(BackLeft, 1.0)],
                &[(FrontLeft, HALF)],
                &[(FrontCenter, 0.5)],
            ],
            SideRight => &[
                &[(BackRight, 1.0)],
                &[(FrontRight, HALF)],
                &[(FrontCenter, 0.5)],
            ],
            BackCenter => &[
                &[(BackLeft, HALF), (BackRight, HALF)],
                &[(SideLeft, HALF), (SideRight, HALF)],
                &[(FrontLeft, 0.5), (FrontRight, 0.5)],
                &[(FrontCenter, 0.5)],
            ],
            FrontLeftOfCenter | TopFrontLeft => &[&[(FrontLeft, HALF)], &[(FrontCenter, 0.5)]],
            FrontRightOfCenter | TopFrontRight => &[&[(FrontRight, HALF)], &[(FrontCenter, 0.5)]],
            Unknown => &[],
        }
    }
}

/// Mixes the channels of a stream for the speakers that exist.
pub struct Mixer {
    from: Vec<Speaker>,
    /// For each output channel, how much it gets of each input channel.
    gains: Vec<Vec<f32>>,
}

impl Mixer {
    /// `outputs` is the number of channels of the sound card.
    pub fn new(from: &[Speaker], outputs: usize) -> Mixer {
        let to = Speaker::of_wave(outputs);
        let mut gains = vec![vec![0.0; from.len()]; outputs];
        let place = |speaker: Speaker| to.iter().position(|&other| other == speaker);
        for (input, &speaker) in from.iter().enumerate() {
            if speaker == Unknown {
                gains[input % outputs][input] = 1.0;
                continue;
            }
            if let Some(output) = place(speaker) {
                gains[output][input] = 1.0;
                continue;
            }
            let all_exist =
                |group: &&&[(Speaker, f32)]| group.iter().all(|&(s, _)| place(s).is_some());
            match speaker.substitutes().iter().find(all_exist) {
                Some(group) => {
                    for &(other, gain) in *group {
                        if let Some(output) = place(other) {
                            gains[output][input] = gain;
                        }
                    }
                }
                None if speaker != LowFrequency => gains[input % outputs][input] = 0.5,
                None => {}
            }
        }
        // Loud parts of several channels together must not go over the limit.
        let sums = gains.iter().map(|row| row.iter().sum::<f32>());
        let largest = sums.fold(1.0, f32::max);
        gains.iter_mut().flatten().for_each(|gain| *gain /= largest);
        Mixer {
            from: from.to_vec(),
            gains,
        }
    }

    /// Whether it is for these channels.
    pub fn is_for(&self, from: &[Speaker]) -> bool {
        self.from == from
    }

    pub fn mix(&self, samples: &[f32]) -> Vec<f32> {
        let mut mixed = Vec::with_capacity(samples.len() / self.from.len() * self.gains.len());
        for frame in samples.chunks_exact(self.from.len()) {
            mixed.extend(self.gains.iter().map(|gains| {
                gains
                    .iter()
                    .zip(frame)
                    .map(|(gain, sample)| gain * sample)
                    .sum::<f32>()
            }));
        }
        mixed
    }
}

/// Changes the sample rate, with a windowed sinc filter.
pub struct Resampler {
    from: u32,
    to: u32,
    channels: usize,
    /// Input that is still needed, with `half` samples before the position.
    input: Vec<f32>,
    /// How many input samples the filter reaches to each side.
    half: usize,
    /// The filter for `PHASES + 1` places between two samples.
    kernel: Vec<f32>,
    /// Where the next output sample lies behind the position, in units of an
    /// input sample divided by `to`.
    offset: u64,
}

const PHASES: usize = 256;

impl Resampler {
    pub fn new(from: u32, to: u32, channels: usize) -> Resampler {
        // Leaves out what the lower one of the two rates cannot hold.
        let cutoff = 0.95 * (f64::from(to) / f64::from(from)).min(1.0);
        let half = (24.0 / cutoff).ceil() as usize;
        let mut kernel = Vec::with_capacity((PHASES + 1) * 2 * half);
        for phase in 0..=PHASES {
            let start = kernel.len();
            for tap in 0..2 * half {
                let x = tap as f64 - (half - 1) as f64 - phase as f64 / PHASES as f64;
                let sinc = if x == 0.0 {
                    1.0
                } else {
                    (PI * x * cutoff).sin() / (PI * x * cutoff)
                };
                let place = PI * x / half as f64;
                let window = if x.abs() < half as f64 {
                    0.42 + 0.5 * place.cos() + 0.08 * (2.0 * place).cos()
                } else {
                    0.0
                };
                kernel.push((sinc * window) as f32);
            }
            let sum: f32 = kernel[start..].iter().sum();
            kernel[start..].iter_mut().for_each(|tap| *tap /= sum);
        }
        let mut resampler = Resampler {
            from,
            to,
            channels,
            input: Vec::new(),
            half,
            kernel,
            offset: 0,
        };
        resampler.reset();
        resampler
    }

    /// Whether it is for this input.
    pub fn is_for(&self, from: u32) -> bool {
        self.from == from
    }

    /// Forgets the input, for sound that does not follow it.
    pub fn reset(&mut self) {
        self.input = vec![0.0; (self.half - 1) * self.channels];
        self.offset = 0;
    }

    /// Takes the next samples and gives those that can be made from them. The
    /// first sample that comes out after a reset is from the same time as the
    /// first one that went in.
    pub fn process(&mut self, samples: &[f32]) -> Vec<f32> {
        if self.from == self.to {
            return samples.to_vec();
        }
        self.input.extend_from_slice(samples);
        let (channels, taps, to) = (self.channels, 2 * self.half, u64::from(self.to));
        let mut output = Vec::new();
        let mut start = 0;
        while start + taps <= self.input.len() / channels {
            let place = self.offset as f64 / to as f64 * PHASES as f64;
            let (phase, part) = (place as usize, place.fract() as f32);
            let (near, far) = self.kernel[phase * taps..][..2 * taps].split_at(taps);
            let input = &self.input[start * channels..][..taps * channels];
            for channel in 0..channels {
                let samples = input[channel..].iter().step_by(channels);
                let taps = near
                    .iter()
                    .zip(far)
                    .map(|(near, far)| near + (far - near) * part);
                output.push(samples.zip(taps).map(|(sample, tap)| sample * tap).sum());
            }
            self.offset += u64::from(self.from);
            start += (self.offset / to) as usize;
            self.offset %= to;
        }
        // A large step can go past what is there.
        let used = start.min(self.input.len() / channels);
        self.input.drain(..used * channels);
        self.offset += (start - used) as u64 * to;
        output
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_surround_down() {
        let mixer = Mixer::new(&Speaker::of_opus(6), 2);
        let silent_bass = mixer.mix(&[0.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
        assert_eq!(silent_bass, [0.0, 0.0]);
        let left = mixer.mix(&[1.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
        assert!(left[0] > 0.4 && left[1] == 0.0);
        let all = mixer.mix(&[1.0; 6]);
        assert!(all.iter().all(|&sample| (sample - 1.0).abs() < 1e-6));
    }

    #[test]
    fn keeps_what_fits() {
        let mixer = Mixer::new(&Speaker::of_wave(6), 6);
        let samples = [1.0, 0.5, 0.25, -0.5, -1.0, 0.125];
        assert_eq!(mixer.mix(&samples), samples);
        assert_eq!(
            Mixer::new(&[FrontCenter], 2).mix(&[1.0])[0],
            std::f32::consts::FRAC_1_SQRT_2
        );
        assert_eq!(
            Mixer::new(&[SideLeft, SideRight], 6).mix(&[1.0, 0.5])[4..],
            [1.0, 0.5]
        );
    }

    #[test]
    fn resamples_a_tone() {
        for (from, to) in [
            (44100, 48000),
            (48000, 44100),
            (96000, 48000),
            (8000, 48000),
        ] {
            let tone = |rate: u32, index: usize| {
                (2.0 * PI * 1000.0 * index as f64 / f64::from(rate)).sin() as f32
            };
            let input: Vec<f32> = (0..from as usize / 5)
                .map(|index| tone(from, index))
                .collect();
            let mut resampler = Resampler::new(from, to, 1);
            // The size of the pieces must not matter.
            let output: Vec<f32> = input
                .chunks(777)
                .flat_map(|piece| resampler.process(piece))
                .collect();
            assert!(output.len() > to as usize / 5 - 400, "{from} to {to}");
            for (index, &sample) in output.iter().enumerate().skip(400) {
                assert!(
                    (sample - tone(to, index)).abs() < 2e-3,
                    "{from} to {to} at {index}"
                );
            }
        }
    }
}
