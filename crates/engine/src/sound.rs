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
    AudioDecoder, AudioFormat, Codec, Resampler, Sound, Source, Speaker, Stream, StreamKind,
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
    Ok(Track {
        config: stream
            .config
            .as_deref()
            .and_then(|config| mkv_config(stream.codec, config)),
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
        // Boxes such as `dac3` have no place there.
        Codec::Other => None,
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
            } else {
                waiting.extend(parts.pieces(time, duration).map(|(t, d)| sample(t, d)));
                waiting.reverse();
            }
        }
    })))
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
    loop {
        if is_cancelled.load(Ordering::Relaxed) {
            return Err("cancelled".into());
        }
        let packet = match source.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(error) if error.is_final => return Err(error.to_string()),
            Err(_) => continue,
        };
        // Silence stands in for what is damaged.
        let Ok(sound) = decoder.decode(&packet.data) else {
            continue;
        };
        if sound.is_empty() {
            continue;
        }
        let rate = i64::from(sound.sample_rate);
        if encoder.is_none() {
            let store = store.take().expect("there is only one first sound");
            let line = Line::new(parts, delay, rate);
            encoder = Some((Encoder::new(target, stream, &sound, store)?, line));
        }
        let (encoder, line) = encoder.as_mut().expect("there is one now");
        if sound.sample_rate != encoder.rate || sound.speakers.len() != encoder.order.len() {
            return Err("the sound changes its format inside the track".into());
        }
        let in_samples =
            |time: i64| (i128::from(time) * i128::from(rate) / i128::from(SECOND)) as i64;
        let stated = packet.time.map(in_samples);
        // Times in files are rounded, so only a real gap counts.
        let start = match (position, stated) {
            (Some(position), Some(stated)) if (position - stated).abs() > rate / 20 => stated,
            (Some(position), _) => position,
            (None, stated) => stated.unwrap_or(0),
        };
        let length = sound.len() as i64;
        position = Some(start + length);
        let shown = in_samples(packet.shown.start).max(start)
            ..in_samples(packet.shown.end).min(start + length - in_samples(packet.trim_end));
        let channels = encoder.order.len();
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
        let samples = |time: i64| (i128::from(time) * i128::from(rate) / i128::from(SECOND)) as i64;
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
    /// Which channel of the input comes next in the output.
    order: Vec<usize>,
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
        writer: Option<FlacWriter<Frames>>,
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

impl Encoder {
    fn new(
        target: Target,
        stream: &Stream,
        sound: &Sound,
        store: Store,
    ) -> Result<Encoder, String> {
        let channels = sound.speakers.len();
        if channels > 8 {
            return Err(format!("sound with {channels} channels can only be copied"));
        }
        let (rate, speakers) = match target {
            Target::Opus(_) => (OPUS_RATE, Speaker::of_opus(channels)),
            Target::Flac => (sound.sample_rate, Speaker::of_wave(channels)),
        };
        let place = |speaker| sound.speakers.iter().position(|&known| known == speaker);
        let order: Option<Vec<usize>> = speakers.into_iter().map(place).collect();
        // Rare layouts keep their order.
        let order = order.filter(|_| !sound.speakers.contains(&Speaker::Unknown));
        let order = order.unwrap_or_else(|| (0..channels).collect());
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
                let options = EncoderOptions {
                    bitrate: Bitrate::Bits(kilobits * 1000),
                    ..EncoderOptions::default()
                };
                let layout = ChannelLayout::Surround;
                let encoder =
                    MultistreamEncoder::new(rate, channels, layout, Application::Audio, options);
                let encoder = encoder.map_err(|error| error.to_string())?;
                let pre_skip = encoder.lookahead() as u16;
                let head = OpusHead {
                    pre_skip,
                    input_sample_rate: sound.sample_rate,
                    output_gain: 0,
                    mapping_family: if channels > 2 { 1 } else { 0 },
                    mapping: encoder.mapping().clone(),
                };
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
                    writer: Some(writer),
                    frames,
                    bits,
                };
                (kind, track)
            }
        };
        Ok(Encoder {
            rate: sound.sample_rate,
            order,
            resampler: Resampler::new(sound.sample_rate, rate, channels),
            kind,
            store,
            track,
            received: 0,
            encoded: 0,
        })
    }

    fn silence(&mut self, mut length: i64) -> Result<(), String> {
        let channels = self.order.len();
        while length > 0 {
            let now = length.min(i64::from(self.rate));
            self.write(&vec![0.0; now as usize * channels])?;
            length -= now;
        }
        Ok(())
    }

    fn write(&mut self, samples: &[f32]) -> Result<(), String> {
        let frames = samples.chunks_exact(self.order.len());
        self.received += frames.len() as i64;
        let sorted = frames.flat_map(|frame| self.order.iter().map(|&channel| frame[channel]));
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
            self.write(&vec![0.0; tail * channels])?;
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
