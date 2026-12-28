//! Brings sound and subtitles into the finished file.

use std::cell::RefCell;
use std::io::{self, Write};
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

use flac_tracer::{AudioFormat as FlacFormat, FlacWriter};
use opus_tracer::{
    Application, Bitrate, ChannelLayout, EncoderOptions, MAX_PACKET_BYTES, MultistreamEncoder,
    OpusHead,
};
use tracerforge_media::{
    AudioDecoder, AudioFormat, Codec, Mixer, Resampler, Sound, SoundCodec, Source, Speaker, Stream,
    StreamKind, alac_settings,
};

use crate::parts::Parts;
use crate::track::{Look, Sample, Samples, Store, Track};

const SECOND: i64 = 1_000_000_000;

/// What to turn sound into.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// With so many kilobits per second.
    Opus(u32),
    Flac,
}

/// Describes a track that is copied as it is.
pub fn copied(stream: &Stream) -> Result<Track, String> {
    let name = &stream.codec_name;
    let codec_id = stream.codec_id.as_deref();
    let codec_id = codec_id.ok_or_else(|| format!("{name} cannot be copied"))?;
    let audio = stream.audio.clone();
    let look = match stream.kind {
        StreamKind::Audio => Look::Audio(audio.ok_or("the file does not describe its sound")?),
        StreamKind::Subtitle => Look::Subtitle,
        _ => return Err(format!("{name} cannot be copied")),
    };
    let config = stream.config.as_deref();
    Ok(Track {
        config: match codec_id {
            // This has all that there is to know about the sound.
            "A_MS/ACM" => config.map(<[u8]>::to_vec),
            _ => config.and_then(|config| mkv_config(stream.codec, config)),
        },
        delay: stream.delay,
        pre_roll: stream.pre_roll,
        ..Track::new(codec_id, look)
    })
}

/// Turns the configuration in an MP4 file into the one for MKV files.
fn mkv_config(codec: Codec, config: &[u8]) -> Option<Vec<u8>> {
    match codec {
        Codec::Opus if !config.starts_with(b"OpusHead") => {
            let (fixed, table) = config.split_at_checked(11)?;
            let mut head = b"OpusHead\x01".to_vec();
            head.push(fixed[1]);
            // The numbers have their most significant byte first there.
            for range in [2..4, 4..8, 8..10] {
                head.extend(fixed[range].iter().rev());
            }
            head.push(fixed[10]);
            head.extend(table);
            Some(head)
        }
        Codec::Flac if !config.starts_with(b"fLaC") => Some([b"fLaC", config.get(4..)?].concat()),
        Codec::Sound(SoundCodec::Alac) => alac_settings(config).map(<[u8]>::to_vec),
        Codec::Sound(SoundCodec::Vorbis) => Some(config.to_vec()),
        // Boxes such as `dac3` have no place there.
        Codec::Sound(_) | Codec::Other => None,
        _ => Some(config.to_vec()),
    }
}

/// Reads the packets of a track that is copied. `delay` moves it, in
/// nanoseconds.
pub fn copy(path: &Path, stream: &Stream, parts: Parts, delay: i64) -> Result<Samples, String> {
    let mut source = Source::open(path).map_err(|error| error.to_string())?;
    source.select(&[stream.index]);
    source.seek(0).map_err(|error| error.to_string())?;
    let is_sound = stream.kind == StreamKind::Audio;
    let mut waiting = Vec::new();
    let mut next_time = 0;
    Ok(Box::new(std::iter::from_fn(move || {
        loop {
            if let Some(sample) = waiting.pop() {
                return Some(Ok(sample));
            }
            let packet = match source.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return None,
                Err(error) if error.is_final => return Some(Err(error.to_string())),
                // The damaged part is left out.
                Err(_) => continue,
            };
            let time = packet.time.unwrap_or(next_time);
            let duration = packet.duration.unwrap_or(0);
            next_time = time + duration;
            let sample = |time: i64, duration: i64| Sample {
                time: time + delay,
                duration,
                is_key: true,
                trim_end: packet.trim_end,
                data: packet.data.clone(),
                ..Sample::default()
            };
            if is_sound {
                // What comes in front of the start only prepares the decoder.
                let middle = (time + duration / 2).max(0);
                if let Some(place) = parts.place(middle) {
                    waiting.push(sample(place + time - middle, duration));
                }
            } else if duration == 0 {
                // It lasts until something else comes.
                waiting.extend(parts.place(time).map(|place| sample(place, 0)));
            } else {
                waiting.extend(parts.pieces(time, duration).map(|(t, d)| sample(t, d)));
                waiting.reverse();
            }
        }
    })))
}

/// The nearest sample to a time. Times are rounded down to whole nanoseconds, so
/// cutting off the rest would often give the one before.
fn in_samples(time: i64, rate: i64) -> i64 {
    let second = i128::from(SECOND);
    (i128::from(time) * i128::from(rate) + second / 2).div_euclid(second) as i64
}

/// Decodes a track and encodes it again. The result waits in a file.
pub fn convert(
    path: &Path,
    stream: &Stream,
    target: Target,
    parts: &Parts,
    delay: i64,
    store: &Path,
    is_cancelled: &AtomicBool,
) -> Result<(Track, Store), String> {
    let store = Store::create(store).map_err(|error| error.to_string())?;
    let mut source = Source::open(path).map_err(|error| error.to_string())?;
    source.select(&[stream.index]);
    source.seek(0).map_err(|error| error.to_string())?;
    let mut decoder = AudioDecoder::new(stream).map_err(|trouble| trouble.what)?;
    let mut encoder: Option<(Encoder, Line)> = None;
    let mut store = Some(store);
    // Where the next sound is expected, in samples.
    let mut position: Option<i64> = None;
    // Where the sound starts, if it comes out of the decoder later.
    let mut first_time: Option<i64> = None;
    let mut is_over = false;
    while !is_over {
        if is_cancelled.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let packet = match source.next_packet() {
            Ok(Some(packet)) => Some(packet),
            Ok(None) => None,
            Err(error) if error.is_final => return Err(error.to_string()),
            Err(_) => continue,
        };
        is_over = packet.is_none();
        let sound = match &packet {
            // Silence stands in for what is damaged.
            Some(packet) => decoder.decode(&packet.data).ok(),
            None => decoder.finish(),
        };
        let time = packet.as_ref().and_then(|packet| packet.time);
        if decoder.slack() > 0 && first_time.is_none() {
            first_time = time;
        }
        let Some(sound) = sound.filter(|sound| !sound.is_empty()) else {
            continue;
        };
        let rate = i64::from(sound.sample_rate);
        if encoder.is_none() {
            let store = store.take().expect("there is only one first sound");
            let line = Line::new(parts, delay, rate);
            encoder = Some((Encoder::new(target, stream, &sound, store)?, line));
        }
        let (encoder, line) = encoder.as_mut().expect("there is one now");
        if sound.sample_rate != encoder.rate {
            return Err("the sound changes its sample rate inside the track".into());
        }
        encoder.fit(&sound.speakers)?;
        let in_samples = |time: i64| in_samples(time, rate);
        let stated = time.map(in_samples);
        // Times in files are rounded, so only a real gap counts.
        let tolerance = in_samples(decoder.slack()).max(rate / 20);
        let start = match (position, stated) {
            (Some(position), Some(stated)) if (position - stated).abs() > tolerance => stated,
            (Some(position), _) => position,
            (None, stated) => first_time.map(in_samples).or(stated).unwrap_or(0),
        };
        let length = sound.len() as i64;
        position = Some(start + length);
        let end = start + length;
        let shown = match &packet {
            Some(packet) => {
                in_samples(packet.shown.start).max(start)
                    ..in_samples(packet.shown.end).min(end - in_samples(packet.trim_end))
            }
            None => start.max(0)..end,
        };
        let channels = sound.speakers.len();
        line.pieces(shown, |silence, range| {
            encoder.silence(silence)?;
            let range = (range.start - start) as usize..(range.end - start) as usize;
            encoder.write(&sound.samples[range.start * channels..range.end * channels])
        })?;
    }
    let (encoder, _) = encoder.ok_or("no sound could be decoded")?;
    encoder.finish()
}

/// Puts the parts of the sound that stay one after another.
struct Line {
    /// Start, end and place of each part, in samples.
    parts: Vec<[i64; 3]>,
    /// How much was written.
    written: i64,
}

impl Line {
    fn new(parts: &Parts, delay: i64, rate: i64) -> Line {
        let samples = |time: i64| in_samples(time, rate);
        let parts = parts.iter().map(|part| {
            let start = samples(part.start);
            // The length decides, so that all of them fit together.
            let place = samples(part.place + delay);
            [start, start + samples(part.end - part.start), place]
        });
        Line {
            parts: parts.collect(),
            written: 0,
        }
    }

    /// Calls something for each piece of a range that stays, with the silence
    /// that belongs in front of it.
    fn pieces(
        &mut self,
        range: std::ops::Range<i64>,
        mut write: impl FnMut(i64, std::ops::Range<i64>) -> Result<(), String>,
    ) -> Result<(), String> {
        for &[start, end, place] in &self.parts {
            let (from, to) = (range.start.max(start), range.end.min(end));
            // Whatever would come before the last sound is left out.
            let from = from.max(self.written - place + start);
            if from >= to {
                continue;
            }
            let silence = place + from - start - self.written;
            write(silence, from..to)?;
            self.written += silence + to - from;
        }
        Ok(())
    }
}

struct Encoder {
    /// The sample rate of the input.
    rate: u32,
    /// The speakers of the output. Empty, if nobody knows them.
    layout: Vec<Speaker>,
    /// The speakers of the input at the moment.
    input: Vec<Speaker>,
    /// Which channel of the input comes next in the output. Silence takes the
    /// place of those that are missing.
    order: Vec<Option<usize>>,
    /// Makes the channels fit if there are others than at the start.
    mixer: Option<Mixer>,
    resampler: Resampler,
    kind: Kind,
    store: Store,
    track: Track,
    /// The number of samples that came in.
    received: i64,
    /// The number of samples that went into packets.
    encoded: i64,
}

enum Kind {
    Opus {
        encoder: Box<MultistreamEncoder>,
        waiting: Vec<f32>,
    },
    Flac {
        /// Gone after the end.
        writer: Option<Box<FlacWriter<Frames>>>,
        frames: Frames,
        bits: u32,
    },
}

/// Collects FLAC frames. The writer gives each of them in one piece.
#[derive(Clone, Default)]
struct Frames(Rc<RefCell<Vec<Vec<u8>>>>);

impl Write for Frames {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().push(data.to_vec());
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

const OPUS_RATE: u32 = 48000;
/// 20 ms.
const OPUS_FRAME: usize = 960;
const FLAC_BLOCK: i64 = 4096;

/// Finds the place of each speaker of a layout among some others, all of which
/// have to be in the layout.
fn arrange(from: &[Speaker], layout: &[Speaker]) -> Option<Vec<Option<usize>>> {
    use Speaker::{BackLeft, BackRight, SideLeft, SideRight};
    let has = |speaker| from.contains(&speaker);
    // With only one pair of speakers behind the listener, its name does not
    // matter.
    let other_name = |speaker| match speaker {
        SideLeft if !has(BackLeft) => BackLeft,
        SideRight if !has(BackRight) => BackRight,
        BackLeft if !has(SideLeft) => SideLeft,
        BackRight if !has(SideRight) => SideRight,
        speaker => speaker,
    };
    let renamed: Vec<Speaker> = from.iter().map(|&speaker| other_name(speaker)).collect();
    [from, &renamed].into_iter().find_map(|from| {
        let place = |speaker| from.iter().position(|known| known == speaker);
        let order: Vec<_> = layout.iter().map(place).collect();
        (order.iter().flatten().count() == from.len()).then_some(order)
    })
}

impl Encoder {
    fn new(
        target: Target,
        stream: &Stream,
        sound: &Sound,
        store: Store,
    ) -> Result<Encoder, String> {
        let known = sound.speakers.len();
        if known > 8 {
            return Err(format!("sound with {known} channels can only be copied"));
        }
        let (rate, of): (_, fn(usize) -> Vec<Speaker>) = match target {
            Target::Opus(_) => (OPUS_RATE, Speaker::of_opus),
            Target::Flac => (sound.sample_rate, Speaker::of_wave),
        };
        // The files know one layout for each number of channels, so rare ones
        // become part of a larger one.
        let found = (known..=8).find_map(|channels| {
            let layout = of(channels);
            Some((arrange(&sound.speakers, &layout)?, layout))
        });
        // Nobody knows where these belong, so they keep their order.
        let (order, layout) = found.unwrap_or_else(|| ((0..known).map(Some).collect(), Vec::new()));
        let channels = order.len();
        let bits = stream.audio.as_ref().and_then(|audio| audio.bits);
        let bits = bits
            .filter(|bits| matches!(bits, 16 | 20 | 24))
            .unwrap_or(24);
        let look = |bits| {
            Look::Audio(AudioFormat {
                sample_rate: rate,
                channels: channels as u32,
                bits,
            })
        };
        let (kind, track) = match target {
            Target::Opus(kilobits) => {
                let mut options = EncoderOptions::default();
                options.bitrate = Bitrate::Bits(kilobits * 1000);
                let layout = ChannelLayout::Surround;
                let encoder =
                    MultistreamEncoder::new(rate, channels, layout, Application::Audio, options);
                let encoder = encoder.map_err(|error| error.to_string())?;
                let pre_skip = encoder.lookahead() as u16;
                let family = if channels > 2 { 1 } else { 0 };
                let mut head = OpusHead::new(family, encoder.mapping().clone(), pre_skip);
                head.input_sample_rate = sound.sample_rate;
                let track = Track {
                    config: Some(head.to_bytes()),
                    delay: i64::from(pre_skip) * SECOND / i64::from(rate),
                    pre_roll: 80_000_000,
                    ..Track::new("A_OPUS", look(None))
                };
                let kind = Kind::Opus {
                    encoder: Box::new(encoder),
                    waiting: Vec::new(),
                };
                (kind, track)
            }
            Target::Flac => {
                let format = FlacFormat {
                    sample_rate: rate,
                    channels: channels as u32,
                    bits_per_sample: bits,
                };
                let frames = Frames::default();
                let writer = FlacWriter::new(frames.clone(), format, Default::default(), &[]);
                let writer = writer.map_err(|error| error.to_string())?;
                let track = Track {
                    config: Some(frames.0.take().concat()),
                    ..Track::new("A_FLAC", look(Some(bits)))
                };
                let kind = Kind::Flac {
                    writer: Some(Box::new(writer)),
                    frames,
                    bits,
                };
                (kind, track)
            }
        };
        Ok(Encoder {
            rate: sound.sample_rate,
            layout,
            input: sound.speakers.clone(),
            order,
            mixer: None,
            resampler: Resampler::new(sound.sample_rate, rate, channels),
            kind,
            store,
            track,
            received: 0,
            encoded: 0,
        })
    }

    /// Prepares for the channels of the next sound. Television changes them
    /// between programs.
    fn fit(&mut self, speakers: &[Speaker]) -> Result<(), String> {
        if self.input == speakers {
            return Ok(());
        }
        let wave = Speaker::of_wave(self.layout.len());
        let (order, mixer) = match arrange(speakers, &self.layout) {
            Some(order) => (Some(order), None),
            None => (
                arrange(&wave, &self.layout).filter(|_| !self.layout.is_empty()),
                Some(Mixer::new(speakers, self.layout.len().max(1))),
            ),
        };
        self.order = order.ok_or("the sound changes its channels inside the track")?;
        self.mixer = mixer;
        self.input = speakers.to_vec();
        Ok(())
    }

    fn silence(&mut self, mut length: i64) -> Result<(), String> {
        let channels = self.input.len();
        while length > 0 {
            let now = length.min(i64::from(self.rate));
            self.write(&vec![0.0; now as usize * channels])?;
            length -= now;
        }
        Ok(())
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        let mixed = self.mixer.as_ref().map(|mixer| mixer.mix(samples));
        let channels = match mixed {
            Some(_) => self.layout.len(),
            None => self.input.len(),
        };
        let frames = mixed.as_deref().unwrap_or(samples).chunks_exact(channels);
        self.received += frames.len() as i64;
        let place = |frame: &[f32], channel: Option<usize>| channel.map_or(0.0, |c| frame[c]);
        let sorted = frames.flat_map(|frame| self.order.iter().map(move |&c| place(frame, c)));
        let sorted: Vec<f32> = sorted.collect();
        let samples = self.resampler.process(&sorted);
        match &mut self.kind {
            Kind::Opus { waiting, .. } => {
                waiting.extend(samples);
                self.encode_opus(0)
            }
            Kind::Flac { writer, bits, .. } => {
                let limit = (1i64 << (*bits - 1)) as f64;
                let whole = |&sample: &f32| {
                    (f64::from(sample) * limit)
                        .round()
                        .clamp(-limit, limit - 1.0) as i32
                };
                let samples: Vec<i32> = samples.iter().map(whole).collect();
                let writer = writer.as_mut().expect("nothing is written after the end");
                writer
                    .write_interleaved(&samples)
                    .map_err(|error| error.to_string())?;
                self.store_flac()
            }
        }
    }

    fn encode_opus(&mut self, trim: i64) -> Result<(), String> {
        let Kind::Opus {
            encoder, waiting, ..
        } = &mut self.kind
        else {
            return Ok(());
        };
        let size = OPUS_FRAME * self.order.len();
        let mut packet = vec![0; MAX_PACKET_BYTES * self.order.len()];
        let count = waiting.len() / size;
        for (number, frame) in waiting.chunks_exact(size).enumerate() {
            let used = encoder
                .encode(frame, &mut packet)
                .map_err(|error| error.to_string())?;
            let is_last = number + 1 == count;
            let sample = Sample {
                time: self.encoded * SECOND / i64::from(OPUS_RATE) - self.track.delay,
                duration: OPUS_FRAME as i64 * SECOND / i64::from(OPUS_RATE),
                is_key: true,
                trim_end: if is_last {
                    trim * SECOND / i64::from(OPUS_RATE)
                } else {
                    0
                },
                data: packet[..used].to_vec(),
                ..Sample::default()
            };
            self.store
                .write(&sample)
                .map_err(|error| error.to_string())?;
            self.encoded += OPUS_FRAME as i64;
        }
        waiting.drain(..count * size);
        Ok(())
    }

    fn store_flac(&mut self) -> Result<(), String> {
        let Kind::Flac { frames, .. } = &mut self.kind else {
            return Ok(());
        };
        let rate = i64::from(self.rate);
        for data in frames.0.take() {
            let start = self.encoded;
            // Only the last one can be shorter.
            let end = (start + FLAC_BLOCK).min(self.received);
            let time = start * SECOND / rate;
            let sample = Sample {
                time,
                duration: end * SECOND / rate - time,
                is_key: true,
                data,
                ..Sample::default()
            };
            self.store
                .write(&sample)
                .map_err(|error| error.to_string())?;
            self.encoded = end;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<(Track, Store), String> {
        let channels = self.order.len();
        if let Kind::Flac { writer, .. } = &mut self.kind {
            let writer = writer.take().expect("nothing is written after the end");
            writer
                .finish_without_seeking()
                .map_err(|error| error.to_string())?;
            self.store_flac()?;
            return Ok((self.track, self.store));
        }
        let rate = i64::from(self.rate);
        let expected = (self.received * i64::from(OPUS_RATE) + rate - 1) / rate;
        if self.rate != OPUS_RATE {
            // The resampler keeps the last ones until it knows what follows.
            let tail = 27 * self.rate.div_ceil(OPUS_RATE) as usize;
            self.write(&vec![0.0; tail * self.input.len()])?;
        }
        if let Kind::Opus { encoder, waiting } = &mut self.kind {
            let needed = expected + encoder.lookahead() as i64 - self.encoded;
            let needed = needed.max(0) as usize;
            let padded = needed.next_multiple_of(OPUS_FRAME);
            waiting.resize(padded * channels, 0.0);
            self.encode_opus((padded - needed) as i64)?;
        }
        Ok((self.track, self.store))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arranges_speakers() {
        use Speaker::*;
        // As AC-3 has them, for Opus.
        let from = [
            FrontLeft,
            FrontCenter,
            FrontRight,
            SideLeft,
            SideRight,
            LowFrequency,
        ];
        let order = [0, 1, 2, 3, 4, 5].map(Some);
        assert_eq!(arrange(&from, &Speaker::of_opus(6)).unwrap(), order);
        let order = [0, 2, 1, 5, 3, 4].map(Some);
        assert_eq!(arrange(&from, &Speaker::of_wave(6)).unwrap(), order);
        let from = [FrontLeft, FrontRight, LowFrequency];
        assert_eq!(arrange(&from, &Speaker::of_wave(3)), None);
        let order = [Some(0), Some(1), None, Some(2), None, None];
        assert_eq!(arrange(&from, &Speaker::of_wave(6)).unwrap(), order);
        assert_eq!(arrange(&[Unknown], &Speaker::of_wave(1)), None);
    }

    #[test]
    fn finds_samples() {
        for sample in (0..500_000).step_by(1024) {
            assert_eq!(in_samples(sample * SECOND / 48000, 48000), sample);
        }
        assert_eq!(in_samples(-7_000_000, 48000), -336);
    }

    #[test]
    fn puts_parts_together() {
        let mut line = Line {
            parts: vec![[100, 200, 0], [500, 600, 100]],
            written: 0,
        };
        let mut found = Vec::new();
        for start in (0..700).step_by(150) {
            line.pieces(start..start + 150, |silence, range| {
                found.push((silence, range));
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(found, [(0, 100..150), (0, 150..200), (0, 500..600)]);
        // A gap in the sound becomes silence, and an overlap is left out.
        let mut line = Line {
            parts: vec![[0, 1000, 0]],
            written: 0,
        };
        let mut found = Vec::new();
        for range in [10..20, 15..30, 40..50] {
            line.pieces(range, |silence, range| {
                found.push((silence, range));
                Ok(())
            })
            .unwrap();
        }
        assert_eq!(found, [(10, 10..20), (0, 20..30), (10, 40..50)]);
    }
}
