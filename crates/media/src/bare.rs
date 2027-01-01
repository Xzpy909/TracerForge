//! Reads files with nothing but sound in them: AAC, AC-3, E-AC-3, DTS, TrueHD,
//! MP1 to MP3, FLAC and WAV. What comes out looks as if it were from a
//! container.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;

use aac_tracer::AdtsReader;
use audio_tracer::{ac3::Ac3Reader, dts::DtsReader, truehd::TrueHdReader};

use crate::other::config_of_aac;
use crate::source::{SourceError, sound_of};
use crate::{ALWAYS, AudioDecoder, AudioFormat, Codec, Packet, SoundCodec, Stream, StreamKind};

/// How much to read at once.
const WINDOW: usize = 4 << 20;
/// Without a packet in so many bytes, they are given up.
const LARGEST_WINDOW: usize = 64 << 20;
/// What is this near to the end of a window waits for the next one, because it
/// may go on there.
const MARGIN: usize = 256 << 10;
/// How many packets to try until one tells what the sound is like.
const TRIES: usize = 16;

pub(crate) struct BareFile {
    file: File,
    stream: Stream,
    shape: Shape,
    /// Samples per second, and how many a packet has, if all have the same.
    rate: u32,
    length: i64,
    /// Samples at the start that are not meant to be heard.
    lead: i64,
    /// Where the samples to be heard end, if the file tells.
    sound_end: Option<i64>,
    /// Where the sound is in the file.
    place: Range<u64>,
    /// How far the file was read.
    position: u64,
    window: Vec<u8>,
    /// How much of the window is done once nothing is ready.
    used: usize,
    ready: VecDeque<Range<usize>>,
    /// The number of samples before the next packet.
    samples: i64,
}

/// How to find the packets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Aac,
    Ac3,
    Dts,
    TrueHd,
    Mpeg(Mpeg),
    Flac,
    /// With so many bytes for a sample of all channels, and for a packet.
    Pcm(usize, usize),
}

impl BareFile {
    /// Gives the file back if it is something else.
    pub fn open(mut file: File) -> Result<Result<BareFile, File>, SourceError> {
        let mut place = 0..file.seek(SeekFrom::End(0))?;
        // Tags for music are in front of the sound or after it.
        while let Some(size) = tag_size(&read_at(&mut file, place.start, 10)?) {
            place.start += size;
        }
        if place.end >= place.start + 128 && read_at(&mut file, place.end - 128, 3)? == b"TAG" {
            place.end -= 128;
        }
        let start = read_at(&mut file, place.start, WINDOW)?;
        let sound = |codec, name, id| {
            let stream = Stream::new(0, StreamKind::Audio, codec, name);
            Stream {
                codec_id: Some(id)
                    .filter(|id: &&str| !id.is_empty())
                    .map(str::to_owned),
                ..stream
            }
        };
        let (shape, stream) = match &start[..] {
            [b'f', b'L', b'a', b'C', ..] => return open_flac(file, place, &start).map(Ok),
            [
                b'R',
                b'I',
                b'F',
                b'F',
                _,
                _,
                _,
                _,
                b'W',
                b'A',
                b'V',
                b'E',
                ..,
            ]
            | [b'R', b'F', b'6', b'4', ..]
            | [b'B', b'W', b'6', b'4', ..]
            | [b'r', b'i', b'f', b'f', ..] => return open_wav(file, place).map(Ok),
            [0x0b, 0x77, _, _, _, version, ..] => {
                let (name, id) = match version >> 3 {
                    11.. => ("E-AC-3", "A_EAC3"),
                    _ => ("AC-3", "A_AC3"),
                };
                (Shape::Ac3, sound(Codec::Sound(SoundCodec::Ac3), name, id))
            }
            [b'D', b'T', b'S', b'H', b'D', b'H', b'D', b'R', ..] => {
                place = dts_in_chunks(&mut file, &place)?;
                (
                    Shape::Dts,
                    sound(Codec::Sound(SoundCodec::Dts), "DTS", "A_DTS"),
                )
            }
            [0x7f, 0xfe, 0x80, 0x01, ..] | [0x64, 0x58, 0x20, 0x25, ..] => (
                Shape::Dts,
                sound(Codec::Sound(SoundCodec::Dts), "DTS", "A_DTS"),
            ),
            // In the order of bytes or the bits of audio CDs, which cannot be copied.
            [0xfe, 0x7f, 0x01, 0x80, ..]
            | [0x1f, 0xff, 0xe8, 0x00, ..]
            | [0xff, 0x1f, 0x00, 0xe8, ..] => {
                (Shape::Dts, sound(Codec::Sound(SoundCodec::Dts), "DTS", ""))
            }
            [_, _, _, _, 0xf8, 0x72, 0x6f, kind @ (0xba | 0xbb), ..] => {
                let (name, id) = match kind {
                    0xba => ("TrueHD", "A_TRUEHD"),
                    _ => ("MLP", "A_MLP"),
                };
                let codec = Codec::Sound(SoundCodec::TrueHd);
                (Shape::TrueHd, sound(codec, name, id))
            }
            [0xff, second, ..] if second & 0xf6 == 0xf0 => {
                let stream = sound(Codec::Aac, "AAC", "A_AAC");
                let config = config_of_aac(&start);
                (Shape::Aac, Stream { config, ..stream })
            }
            [0xff, ..] => match Mpeg::read(&start) {
                Some((mpeg, _)) => {
                    let (codec, name, id) = match mpeg.layer {
                        1 => (SoundCodec::Mp1, "MP1", "A_MPEG/L1"),
                        2 => (SoundCodec::Mp2, "MP2", "A_MPEG/L2"),
                        _ => (SoundCodec::Mp3, "MP3", "A_MPEG/L3"),
                    };
                    (Shape::Mpeg(mpeg), sound(Codec::Sound(codec), name, id))
                }
                None => return Ok(Err(file)),
            },
            _ => return Ok(Err(file)),
        };
        // A few bytes can look like a start by chance, but not two packets in a row.
        let is_all = place.end - place.start <= start.len() as u64;
        let (packets, _) = shape.split(&start, is_all);
        let is_sure = match &packets[..] {
            [] => false,
            [only] => is_all && only.start < 16 && only.end == start.len(),
            [first, second, ..] => first.start < 16 && second.start < first.end + 16,
        };
        if !is_sure {
            return Ok(Err(file));
        }
        let mut file = BareFile::new(file, stream, shape, place);
        match shape {
            Shape::Mpeg(mpeg) => {
                let notes = Notes::read(&mpeg, &start[packets[0].clone()]);
                file.set_sound(mpeg.rate, mpeg.channels, None);
                file.length = mpeg.samples;
                if let Some(notes) = notes {
                    // This packet has no sound.
                    file.place.start += packets[0].end as u64;
                    file.lead = notes.lead;
                    file.sound_end = notes.sound_end(mpeg.samples);
                }
                file.stream.delay = file.time_of(file.lead);
            }
            _ => file.ask_decoder(&start, &packets)?,
        }
        file.restart();
        Ok(Ok(file))
    }

    fn new(file: File, stream: Stream, shape: Shape, place: Range<u64>) -> BareFile {
        BareFile {
            file,
            stream,
            shape,
            rate: 0,
            length: 0,
            lead: 0,
            sound_end: None,
            position: place.start,
            place,
            window: Vec::new(),
            used: 0,
            ready: VecDeque::new(),
            samples: 0,
        }
    }

    fn set_sound(&mut self, rate: u32, channels: u32, bits: Option<u32>) {
        self.rate = rate;
        self.stream.audio = Some(AudioFormat {
            sample_rate: rate,
            channels,
            bits,
        });
    }

    /// Only the decoder knows all kinds of channels and lengths.
    fn ask_decoder(&mut self, data: &[u8], packets: &[Range<usize>]) -> Result<(), SourceError> {
        let failed = |what: String| SourceError {
            tracer: self.stream.codec.tracer(),
            what,
            is_final: true,
        };
        let decoder = AudioDecoder::new(&self.stream);
        let mut decoder = decoder.map_err(|trouble| failed(trouble.what))?;
        let mut trouble = "there is no sound in it".to_owned();
        for packet in packets.iter().take(TRIES) {
            match decoder.decode(&data[packet.clone()]) {
                Ok(sound) if !sound.is_empty() => {
                    self.length = sound.len() as i64;
                    self.set_sound(sound.sample_rate, sound.speakers.len() as u32, None);
                    return Ok(());
                }
                Ok(_) => {}
                Err(error) => trouble = error.what,
            }
        }
        Err(failed(format!("{}: {trouble}", self.stream.codec_name)))
    }

    pub fn stream(&self) -> &Stream {
        &self.stream
    }

    /// Goes back to the start.
    fn restart(&mut self) {
        self.position = self.place.start;
        self.window.clear();
        self.used = 0;
        self.ready.clear();
        self.samples = 0;
    }

    pub fn seek(&mut self, time: i64) -> Result<(), SourceError> {
        self.restart();
        if time <= 0 {
            return Ok(());
        }
        loop {
            if self.ready.is_empty() && !self.fill()? {
                break;
            }
            let Some(next) = self.ready.front() else {
                break;
            };
            let end = self.samples + self.count(&self.window[next.clone()]);
            if self.time_of(end - self.lead) > time {
                break;
            }
            self.samples = end;
            self.ready.pop_front();
        }
        Ok(())
    }

    fn time_of(&self, samples: i64) -> i64 {
        (i128::from(samples) * 1_000_000_000).div_euclid(i128::from(self.rate.max(1))) as i64
    }

    /// How many samples a packet has.
    fn count(&self, packet: &[u8]) -> i64 {
        match self.shape {
            Shape::Pcm(size, _) => (packet.len() / size) as i64,
            Shape::Flac => flac_header(packet).unwrap_or(self.length),
            _ => self.length,
        }
    }

    pub fn next_packet(&mut self) -> Result<Option<Packet>, SourceError> {
        if self.ready.is_empty() && !self.fill()? {
            return Ok(None);
        }
        let Some(range) = self.ready.pop_front() else {
            return Ok(None);
        };
        let data = self.window[range].to_vec();
        let start = self.samples;
        self.samples += self.count(&data);
        let time = self.time_of(start - self.lead);
        let end = self.time_of(self.samples - self.lead);
        let sound_end = self
            .sound_end
            .map_or(end, |end| self.time_of(end - self.lead));
        Ok(Some(Packet {
            stream: 0,
            time: Some(time),
            duration: Some(end - time),
            is_key: true,
            shown: ALWAYS,
            trim_end: (end - sound_end).clamp(0, end - time),
            addition: None,
            data,
        }))
    }

    /// Finds more packets. There are none at the end.
    fn fill(&mut self) -> io::Result<bool> {
        let mut size = WINDOW;
        loop {
            self.window.drain(..self.used);
            self.used = 0;
            let missing = size.saturating_sub(self.window.len()) as u64;
            let missing = missing.min(self.place.end.saturating_sub(self.position));
            self.file.seek(SeekFrom::Start(self.position))?;
            let read = (&self.file).take(missing).read_to_end(&mut self.window)?;
            self.position += read as u64;
            // The file may have become shorter.
            let is_last = self.position >= self.place.end || (read as u64) < missing;
            let (packets, next) = self.shape.split(&self.window, is_last);
            self.ready = packets.into();
            self.used = if is_last { self.window.len() } else { next };
            if is_last || !self.ready.is_empty() {
                return Ok(!self.ready.is_empty());
            }
            if next > 0 {
                continue;
            }
            if size < LARGEST_WINDOW {
                size *= 2;
            } else {
                self.used = self.window.len() - MARGIN;
                size = WINDOW;
            }
        }
    }
}

impl Shape {
    /// Finds the packets in a piece of the sound, and where the next piece has to
    /// start.
    fn split(self, data: &[u8], is_last: bool) -> (Vec<Range<usize>>, usize) {
        let limit = match is_last {
            true => data.len(),
            false => data.len().saturating_sub(MARGIN),
        };
        match self {
            Shape::Aac => {
                let packets = AdtsReader::new(data).flatten().map(|packet| packet.data);
                ranges(data, packets, limit)
            }
            Shape::Ac3 => ranges(data, Ac3Reader::new(data).flatten(), limit),
            Shape::Dts => ranges(data, DtsReader::new(data).flatten(), limit),
            Shape::TrueHd => {
                let (mut packets, next) = ranges(data, TrueHdReader::new(data).flatten(), limit);
                if is_last {
                    return (packets, next);
                }
                // Only some packets say what the others are like, so the next piece has to
                // start with one of those.
                let is_start = |packet: &Range<usize>| {
                    matches!(
                        data[packet.start + 4..],
                        [0xf8, 0x72, 0x6f, 0xba | 0xbb, ..]
                    )
                };
                let last = packets.iter().rposition(is_start).unwrap_or(0);
                let next = packets.get(last).map_or(0, |packet| packet.start);
                packets.truncate(last);
                (packets, if last > 0 { next } else { 0 })
            }
            Shape::Mpeg(mpeg) => mpeg.split(data, limit),
            Shape::Flac => split_flac(data, limit, is_last),
            Shape::Pcm(size, packet) => {
                let whole = match is_last {
                    true => data.len() / size * size,
                    false => data.len() / packet * packet,
                };
                let starts = (0..whole).step_by(packet);
                let packets = starts.map(|start| start..(start + packet).min(whole));
                (packets.collect(), whole)
            }
        }
    }
}

/// Where some parts of the data are, up to a limit, and where the last one ends.
fn ranges<'a>(
    data: &'a [u8],
    parts: impl Iterator<Item = &'a [u8]>,
    limit: usize,
) -> (Vec<Range<usize>>, usize) {
    let ranges = parts.map(|part| {
        let start = part.as_ptr() as usize - data.as_ptr() as usize;
        start..start + part.len()
    });
    let ranges: Vec<_> = ranges.take_while(|range| range.end <= limit).collect();
    let next = ranges.last().map_or(0, |last| last.end);
    (ranges, next)
}

fn read_at(file: &mut File, place: u64, size: usize) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.seek(SeekFrom::Start(place))?;
    file.take(size as u64).read_to_end(&mut data)?;
    Ok(data)
}

/// The size of an ID3 tag at the start of the data.
fn tag_size(data: &[u8]) -> Option<u64> {
    let &[b'I', b'D', b'3', _, _, flags, a, b, c, d] = data else {
        return None;
    };
    let size = [a, b, c, d]
        .iter()
        .fold(0, |size, &byte| size << 7 | u64::from(byte & 0x7f));
    Some(10 + size + if flags & 0x10 != 0 { 10 } else { 0 })
}

/// Finds the sound in a `.dtshd` file.
fn dts_in_chunks(file: &mut File, place: &Range<u64>) -> Result<Range<u64>, SourceError> {
    let mut at = place.start;
    loop {
        let head = read_at(file, at, 16)?;
        let Some((name, size)) = head.split_first_chunk::<8>() else {
            return Err(wrong("there is no sound in this DTS-HD file"));
        };
        let Ok(size) = <[u8; 8]>::try_from(size) else {
            return Err(wrong("there is no sound in this DTS-HD file"));
        };
        let start = at + 16;
        let end = start
            .saturating_add(u64::from_be_bytes(size))
            .min(place.end);
        if name == b"STRMDATA" {
            return Ok(start..end);
        }
        at = end;
    }
}

fn wrong(what: &str) -> SourceError {
    SourceError {
        tracer: None,
        what: what.into(),
        is_final: true,
    }
}

/// The start of a frame of MPEG audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mpeg {
    /// 1 to 3.
    layer: u8,
    rate: u32,
    channels: u32,
    samples: i64,
    is_first_version: bool,
}

impl Mpeg {
    /// Gives the size of the frame too.
    fn read(data: &[u8]) -> Option<(Mpeg, usize)> {
        const FIRST: [[u32; 14]; 3] = [
            [
                32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
            ],
            [
                32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
            ],
            [
                32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
            ],
        ];
        const SECOND: [[u32; 14]; 2] = [
            [
                32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
            ],
            [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
        ];
        let &[0xff, second, third, fourth, ..] = data else {
            return None;
        };
        let layer = 4 - (second >> 1 & 3);
        // How far the sample rate is from that of the first version.
        let shift = match second >> 3 & 3 {
            0 => 2,
            1 => return None,
            2 => 1,
            _ => 0,
        };
        if second & 0xe0 != 0xe0 || layer == 4 {
            return None;
        }
        let base = *[44100, 48000, 32000].get(usize::from(third >> 2 & 3))?;
        let rate: u32 = base >> shift;
        // 0 stands for any other rate, which nobody uses.
        let code = usize::from(third >> 4).checked_sub(1)?;
        let rates = match shift {
            0 => &FIRST[usize::from(layer) - 1],
            _ => &SECOND[usize::from(layer > 1)],
        };
        let bits = *rates.get(code)? * 1000;
        let padding = u32::from(third >> 1 & 1);
        let samples = match (layer, shift) {
            (1, _) => 384,
            (3, 1..) => 576,
            _ => 1152,
        };
        let size = match layer {
            1 => (12 * bits / rate + padding) * 4,
            _ => samples / 8 * bits / rate + padding,
        };
        let mpeg = Mpeg {
            layer,
            rate,
            channels: if fourth >> 6 == 3 { 1 } else { 2 },
            samples: samples.into(),
            is_first_version: shift == 0,
        };
        Some((mpeg, size as usize))
    }

    /// The size of the frame at the start of the data, if it goes on like this one.
    fn size_of(&self, data: &[u8]) -> Option<usize> {
        let (mpeg, size) = Mpeg::read(data)?;
        (mpeg.layer == self.layer && mpeg.rate == self.rate).then_some(size)
    }

    fn split(&self, data: &[u8], limit: usize) -> (Vec<Range<usize>>, usize) {
        let mut packets: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        while at < limit {
            let follows = packets.last().is_some_and(|last| last.end == at);
            let size = self.size_of(&data[at..]).filter(|size| {
                let next = &data[(at + size).min(data.len())..];
                // Other data can look like a frame by chance.
                follows || next.is_empty() || self.size_of(next).is_some()
            });
            match size {
                Some(size) if at + size <= limit => {
                    packets.push(at..at + size);
                    at += size;
                }
                Some(_) => break,
                None => at += 1,
            }
        }
        (packets, at)
    }
}

/// What encoders write into the first frame, in place of sound.
struct Notes {
    frames: Option<i64>,
    /// Samples that are not meant to be heard at the start, and after the end.
    lead: i64,
    rest: i64,
}

impl Notes {
    fn read(mpeg: &Mpeg, frame: &[u8]) -> Option<Notes> {
        /// What each decoder adds at the start.
        const DECODER: i64 = 529;
        if mpeg.layer != 3 {
            return None;
        }
        let start = match (mpeg.is_first_version, mpeg.channels) {
            (true, 1) | (false, 2) => 4 + 17,
            (true, _) => 4 + 32,
            (false, _) => 4 + 9,
        };
        let plain = Notes {
            frames: None,
            lead: 0,
            rest: 0,
        };
        let notes = frame.get(start..)?;
        if !notes.starts_with(b"Xing") && !notes.starts_with(b"Info") {
            return frame.get(4 + 32..)?.starts_with(b"VBRI").then_some(plain);
        }
        let flags = *notes.get(7)?;
        let number = |at: usize| Some(u32::from_be_bytes(notes.get(at..at + 4)?.try_into().ok()?));
        let frames = number(8).filter(|_| flags & 1 != 0).map(i64::from);
        // The number of frames and of bytes, a table, and the quality.
        let sizes = [(1, 4), (2, 4), (4, 100), (8, 4)];
        let sizes = sizes.iter().filter(|(flag, _)| flags & flag != 0);
        let after: usize = 8 + sizes.map(|(_, size)| size).sum::<usize>();
        let Some([name, .., a, b, c]) = notes.get(after..after + 24) else {
            return Some(Notes { frames, ..plain });
        };
        let added = i64::from(u32::from_be_bytes([0, *a, *b, *c]));
        // Some encoders write zeros, because they do not know it.
        if added == 0 || !name.is_ascii_alphabetic() {
            return Some(Notes { frames, ..plain });
        }
        Some(Notes {
            frames,
            lead: (added >> 12) + DECODER,
            rest: ((added & 0xfff) - DECODER).max(0),
        })
    }

    fn sound_end(&self, samples: i64) -> Option<i64> {
        let end = self.frames? * samples - self.rest;
        (self.rest > 0 && end > self.lead).then_some(end)
    }
}

fn open_flac(file: File, place: Range<u64>, start: &[u8]) -> Result<BareFile, SourceError> {
    let cut_off = || wrong("this FLAC file has no sound");
    let info = start.get(8..42).ok_or_else(cut_off)?;
    let mut at = 4;
    // The metadata, of which pictures can be larger than what was read.
    let mut reader = file;
    loop {
        let head = read_at(&mut reader, place.start + at, 4)?;
        let &[kind, a, b, c] = &head[..] else {
            return Err(cut_off());
        };
        at += 4 + u64::from(u32::from_be_bytes([0, a, b, c]));
        if kind & 0x80 != 0 {
            break;
        }
    }
    let config = [b"fLaC\x80\0\0\x22", info].concat();
    let stream = Stream {
        config: Some(config),
        codec_id: Some("A_FLAC".into()),
        ..Stream::new(0, StreamKind::Audio, Codec::Flac, "FLAC")
    };
    let place = place.start + at..place.end;
    let mut file = BareFile::new(reader, stream, Shape::Flac, place);
    let (rate, more) = (&info[10..13], info[13]);
    let rate = u32::from_be_bytes([0, rate[0], rate[1], rate[2]]) >> 4;
    let channels = u32::from(info[12] >> 1 & 7) + 1;
    let bits = (u32::from(info[12] & 1) << 4 | u32::from(more >> 4)) + 1;
    if rate == 0 {
        return Err(cut_off());
    }
    file.set_sound(rate, channels, Some(bits));
    Ok(file)
}

/// Reads the header of a FLAC frame, and gives the number of samples.
fn flac_header(data: &[u8]) -> Option<i64> {
    let &[0xff, 0xf8 | 0xf9, codes, channels, first, ..] = data else {
        return None;
    };
    if channels >> 4 > 10 || channels & 1 != 0 || codes & 15 == 15 {
        return None;
    }
    // The number of the frame, which is stored like a letter in UTF-8.
    let mut at = 4 + match first.leading_ones() {
        0 => 1,
        count @ 2..=7 => count as usize,
        _ => return None,
    };
    let samples = match codes >> 4 {
        0 => return None,
        1 => 192,
        code @ 2..=5 => 144 << code,
        6 => {
            at += 1;
            i64::from(*data.get(at - 1)?) + 1
        }
        7 => {
            at += 2;
            i64::from(u16::from_be_bytes([*data.get(at - 2)?, *data.get(at - 1)?])) + 1
        }
        code => 1 << code,
    };
    at += match codes & 15 {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    let check = data.get(..at)?.iter().fold(0u8, |check, &byte| {
        (0..8).fold(check ^ byte, |check, _| {
            check << 1 ^ if check & 0x80 != 0 { 7 } else { 0 }
        })
    });
    (check == *data.get(at)?).then_some(samples)
}

/// The checksum of FLAC frames for each byte.
const FLAC_CHECK: [u16; 256] = {
    let mut table = [0; 256];
    let mut byte = 0;
    while byte < 256 {
        let mut check = (byte as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            check = check << 1 ^ if check & 0x8000 != 0 { 0x8005 } else { 0 };
            bit += 1;
        }
        table[byte] = check;
        byte += 1;
    }
    table
};

/// A frame does not tell its size. It ends where its checksum is right and the
/// next one starts.
fn split_flac(data: &[u8], limit: usize, is_last: bool) -> (Vec<Range<usize>>, usize) {
    /// Frames are never this large.
    const TOO_LARGE: usize = 3 << 20;
    let mut packets = Vec::new();
    let mut at = 0;
    while at < limit {
        if flac_header(&data[at..]).is_none() {
            at += 1;
            continue;
        }
        let mut check = 0u16;
        // Where to go on if this frame is damaged.
        let mut other = None;
        let mut end = None;
        for (place, &byte) in data.iter().enumerate().skip(at).take(TOO_LARGE) {
            if place > at && byte == 0xff && flac_header(&data[place..]).is_some() {
                if check == 0 {
                    end = Some(place);
                    break;
                }
                other.get_or_insert(place);
            }
            check = check << 8 ^ FLAC_CHECK[usize::from((check >> 8) as u8 ^ byte)];
        }
        let is_cut = end.is_none() && data.len() - at <= TOO_LARGE;
        if is_cut && is_last && check == 0 {
            end = Some(data.len());
        }
        match (end, other) {
            (Some(end), _) if end <= limit => {
                packets.push(at..end);
                at = end;
            }
            (Some(_), _) => break,
            // The rest of it may be in the next piece.
            (None, _) if is_cut && !is_last => break,
            (None, Some(other)) => at = other,
            (None, None) => at = (at + TOO_LARGE).min(data.len()),
        }
    }
    (packets, at)
}

fn open_wav(mut file: File, place: Range<u64>) -> Result<BareFile, SourceError> {
    let start = read_at(&mut file, place.start, 40)?;
    // The chunks of W64 files have longer names and sizes, which count both.
    let is_w64 = start.starts_with(b"riff");
    let (head, mut at) = if is_w64 { (24, 40) } else { (8, 12) };
    let (mut format, mut large) = (Vec::new(), None);
    let number = |bytes: &[u8]| {
        bytes
            .iter()
            .rev()
            .fold(0, |sum, &byte| sum << 8 | u64::from(byte))
    };
    let sound = loop {
        let chunk = read_at(&mut file, place.start + at, head)?;
        if chunk.len() < head {
            return Err(wrong("there is no sound in this WAV file"));
        }
        let inside = place.start + at + head as u64;
        let size = match is_w64 {
            true => number(&chunk[16..24]).saturating_sub(24),
            false => number(&chunk[4..8]),
        };
        match &chunk[..4] {
            b"ds64" => large = Some(number(&read_at(&mut file, inside + 8, 8)?)),
            b"fmt " => format = read_at(&mut file, inside, size.min(64) as usize)?,
            b"data" => {
                // Programs that write to a pipe do not know the size.
                let size = match size {
                    0 | 0xffff_ffff => large.filter(|&size| size > 0).unwrap_or(u64::MAX),
                    size => size,
                };
                break inside..inside.saturating_add(size).min(place.end);
            }
            _ => {}
        }
        let size = size.next_multiple_of(if is_w64 { 8 } else { 2 });
        at = at.saturating_add(head as u64).saturating_add(size);
    };
    let (codec, name) = sound_of(&format);
    let Codec::Pcm(pcm) = codec else {
        return Err(wrong("only WAV files without compression can be opened"));
    };
    let (channels, rate) = (number(&format[2..4]) as u32, number(&format[4..8]) as u32);
    let size = (pcm.bits / 8 * channels) as usize;
    if size == 0 || rate == 0 || number(&format[12..14]) != size as u64 {
        return Err(wrong("the format of this WAV file is not known"));
    }
    // It would be nothing but noise.
    const HIDDEN: [[u8; 4]; 3] = [
        [0xfe, 0x7f, 0x01, 0x80],
        [0xff, 0x1f, 0x00, 0xe8],
        [0x72, 0xf8, 0x1f, 0x4e],
    ];
    let first = read_at(&mut file, sound.start, 64 << 10)?;
    if pcm.bits == 16
        && first
            .windows(4)
            .any(|four| HIDDEN.iter().any(|known| known == four))
    {
        return Err(wrong(
            "this WAV file has DTS or AC-3 in it. Save that as a .dts or .ac3 file first",
        ));
    }
    let id = if pcm.is_float {
        "A_PCM/FLOAT/IEEE"
    } else {
        "A_PCM/INT/LIT"
    };
    let stream = Stream {
        codec_id: Some(id.into()),
        ..Stream::new(0, StreamKind::Audio, codec, name)
    };
    // 20 ms
    let shape = Shape::Pcm(size, size * (rate / 50).max(1) as usize);
    let mut file = BareFile::new(file, stream, shape, sound);
    file.set_sound(rate, channels, Some(pcm.bits));
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of MP3 with 128 kb/s and 44.1 kHz, in stereo.
    fn mpeg_frame() -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0x00];
        frame.resize(417, 0);
        frame
    }

    #[test]
    fn finds_mpeg_frames() {
        let frame = mpeg_frame();
        let (mpeg, size) = Mpeg::read(&frame).unwrap();
        assert_eq!((mpeg.layer, mpeg.rate, mpeg.channels), (3, 44100, 2));
        assert_eq!((mpeg.samples, size), (1152, 417));
        // Something that looks like a frame does not count without another one after it.
        let chance = [0, 0xff, 0xfb, 0x90, 0, 0, 0];
        let data = [&frame[..], &frame, &chance, &frame, &frame].concat();
        let (packets, next) = mpeg.split(&data, data.len());
        let starts: Vec<usize> = packets.iter().map(|packet| packet.start).collect();
        assert_eq!(starts, [0, 417, 841, 1258]);
        assert_eq!(next, data.len());
    }

    #[test]
    fn reads_what_mp3_encoders_added() {
        let mut frame = mpeg_frame();
        frame[36..40].copy_from_slice(b"Info");
        frame[43] = 1;
        frame[47] = 10;
        frame[48..52].copy_from_slice(b"LAME");
        // 576 samples at the start and 1000 at the end
        frame[48 + 21..48 + 24].copy_from_slice(&[0x24, 0x03, 0xe8]);
        let (mpeg, _) = Mpeg::read(&frame).unwrap();
        let notes = Notes::read(&mpeg, &frame).unwrap();
        assert_eq!((notes.lead, notes.rest), (1105, 471));
        assert_eq!(notes.sound_end(1152), Some(11520 - 471));
        assert!(Notes::read(&mpeg, &mpeg_frame()).is_none());
    }

    #[test]
    fn finds_flac_frames() {
        let format = flac_tracer::AudioFormat {
            sample_rate: 48000,
            channels: 2,
            bits_per_sample: 16,
        };
        let samples: Vec<i32> = (0..30_000).map(|i| i * 7919 % 20_000 - 10_000).collect();
        let file = flac_tracer::encode(format, Default::default(), &samples).unwrap();
        let data = &file[42..];
        let (packets, next) = split_flac(data, data.len(), true);
        assert_eq!(next, data.len());
        let count = |packets: &[Range<usize>]| -> i64 {
            let counts = packets
                .iter()
                .map(|packet| flac_header(&data[packet.clone()]).unwrap());
            counts.sum()
        };
        assert_eq!(count(&packets), 15_000);
        // A piece ends with a whole frame.
        let (some, next) = split_flac(&data[..data.len() - 9], data.len() - 9, false);
        assert_eq!(some, packets[..packets.len() - 1]);
        assert_eq!(next, some.last().unwrap().end);
        // A damaged frame is left out.
        let mut data = data.to_vec();
        data[packets[1].start + 100] ^= 1;
        let (rest, _) = split_flac(&data, data.len(), true);
        assert_eq!(rest, [&packets[..1], &packets[2..]].concat());
    }
}
