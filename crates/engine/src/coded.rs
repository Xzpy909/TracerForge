//! Reads what the encoders write.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use av1_tracer::{ChromaLayout, StreamInfo};
use tracerforge_media::headers::{HevcOrder, PPS, SPS, VPS};
use tracerforge_media::units::obus;
use tracerforge_media::{Source, StreamKind};

use crate::track::{Sample, Samples};

/// An encoded video. Its samples are in the order to decode them in, and get
/// their times from those of the pictures.
pub struct Coded {
    pub codec_id: &'static str,
    pub config: Vec<u8>,
    /// Bits per sample.
    pub bits: u32,
    pub samples: Samples,
}

type Times = Vec<(i64, i64)>;

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// Gives a sample its times. `number` is its place in the order to decode in,
/// and `shown` that in the order in which pictures are shown.
fn timed(times: &Times, number: usize, shown: usize, is_key: bool, data: Vec<u8>) -> Sample {
    let last = times.last().copied().unwrap_or((0, 0));
    let of = |place: usize| times.get(place).copied().unwrap_or(last);
    Sample {
        time: of(shown).0,
        decode_time: Some(of(number).0),
        duration: of(shown).1,
        is_key,
        trim_end: 0,
        data,
    }
}

// --- AV1 ---

/// Reads an IVF file with AV1.
pub fn av1(path: &Path, times: Times) -> Result<Coded, String> {
    let mut file = BufReader::new(File::open(path).map_err(text)?);
    let mut head = [0; 32];
    file.read_exact(&mut head)
        .map_err(|_| "the encoder wrote no video")?;
    if !head.starts_with(b"DKIF") {
        return Err("the encoder did not write an IVF file".into());
    }
    let mut next = move || -> io::Result<Option<Vec<u8>>> {
        let mut head = [0; 12];
        match file.read_exact(&mut head) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            result => result?,
        }
        let size = u32::from_le_bytes(head[..4].try_into().expect("4 bytes"));
        let mut data = vec![0; size as usize];
        file.read_exact(&mut data)?;
        Ok(Some(data))
    };
    let first = next().map_err(text)?.ok_or("the encoder wrote no video")?;
    let info = av1_tracer::read_info(&first).map_err(text)?;
    let header = obus(&first).find(|obu| obu.kind == SEQUENCE_HEADER);
    let header = header.ok_or("the video has no sequence header")?;
    let config = av1_config(&info, header.whole);
    let mut first = Some(first);
    let mut number = 0;
    let samples = std::iter::from_fn(move || {
        let data = match first.take() {
            Some(data) => data,
            None => match next() {
                Ok(Some(data)) => data,
                Ok(None) => return None,
                Err(error) => return Some(Err(error.to_string())),
            },
        };
        let is_key = obus(&data).any(|obu| obu.kind == SEQUENCE_HEADER);
        // Files have other means to tell where a picture starts.
        let kept = obus(&data).filter(|obu| obu.kind != TEMPORAL_DELIMITER);
        let kept: Vec<u8> = kept.flat_map(|obu| obu.whole).copied().collect();
        let sample = timed(&times, number, number, is_key, kept);
        number += 1;
        Some(Ok(sample))
    });
    Ok(Coded {
        codec_id: "V_AV1",
        config,
        bits: info.bit_depth.into(),
        samples: Box::new(samples),
    })
}

const SEQUENCE_HEADER: u8 = 1;
const TEMPORAL_DELIMITER: u8 = 2;

/// The contents of an `av1C` box, which MKV files have too.
fn av1_config(info: &StreamInfo, header: &[u8]) -> Vec<u8> {
    let depth = match info.bit_depth {
        8 => 0,
        10 => 0x40,
        _ => 0x60,
    };
    let layout = match info.layout {
        ChromaLayout::Monochrome => 0x1c,
        ChromaLayout::Yuv420 => 0x0c,
        ChromaLayout::Yuv422 => 0x08,
        ChromaLayout::Yuv444 => 0,
    };
    let mut config = vec![0x81, info.profile << 5 | info.level & 31, depth | layout, 0];
    config.extend(header);
    config
}

// --- H.264 ---

/// Reads the MKV file that x264 writes.
pub fn h264(path: &Path, times: Times) -> Result<Coded, String> {
    let open = || -> Result<(Source, Vec<u8>), String> {
        let mut source = Source::open(path).map_err(text)?;
        let stream = source
            .streams()
            .iter()
            .find(|stream| stream.kind == StreamKind::Video);
        let stream = stream.ok_or("the encoder wrote no video")?;
        let (index, config) = (stream.index, stream.config.clone());
        source.select(&[index]);
        Ok((source, config.ok_or("the video has no configuration")?))
    };
    let (mut source, config) = open()?;
    let mut shown = Vec::new();
    while let Some(packet) = source.next_packet().map_err(text)? {
        shown.push(packet.time.unwrap_or(0));
    }
    let shown = places(&shown);
    let (mut source, _) = open()?;
    let mut number = 0;
    let samples = std::iter::from_fn(move || {
        let packet = match source.next_packet().transpose()? {
            Ok(packet) => packet,
            Err(error) => return Some(Err(error.to_string())),
        };
        let place = shown.get(number).copied().unwrap_or(number);
        let sample = timed(&times, number, place, packet.is_key, packet.data);
        number += 1;
        Some(Ok(sample))
    });
    Ok(Coded {
        codec_id: "V_MPEG4/ISO/AVC",
        // The profiles for more bits.
        bits: if matches!(config.get(1), Some(110 | 122 | 244)) {
            10
        } else {
            8
        },
        config,
        samples: Box::new(samples),
    })
}

/// The place that each value has when all are sorted.
fn places<T: Ord>(values: &[T]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..values.len()).collect();
    order.sort_by_key(|&number| &values[number]);
    let mut places = vec![0; values.len()];
    for (place, number) in order.into_iter().enumerate() {
        places[number] = place;
    }
    places
}

// --- HEVC ---

/// A picture in a file with start codes.
struct Unit {
    /// Where its NAL units are, and how long they are.
    nals: Vec<(u64, u32)>,
    /// How many of them come before the picture itself.
    lead: usize,
    is_key: bool,
    /// The number of the group of pictures that count together, and the place
    /// in it.
    shown: (u32, i64),
}

const DELIMITER: u8 = 35;

/// NAL units to put around a picture.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Extra {
    pub before: Option<Vec<u8>>,
    pub after: Option<Vec<u8>>,
}

/// Reads the raw stream that x265 writes. `extras` are for the pictures in the
/// order in which they are shown.
pub fn hevc(path: &Path, times: Times, extras: Vec<Extra>) -> Result<Coded, String> {
    let mut reader = NalReader::new(File::open(path).map_err(text)?);
    let mut parameters: [Option<Vec<u8>>; 3] = Default::default();
    let mut order = HevcOrder::default();
    let mut units: Vec<Unit> = Vec::new();
    let mut before = Vec::new();
    while let Some((place, nal)) = reader.next().map_err(text)? {
        let Some(&head) = nal.first() else { continue };
        let kind = head >> 1 & 63;
        let whole = (place, nal.len() as u32);
        match kind {
            VPS..=PPS => {
                let known = &mut parameters[usize::from(kind - VPS)];
                if known.as_ref().is_some_and(|known| *known != nal) {
                    before.push(whole);
                    continue;
                }
                match kind {
                    SPS => order
                        .read_sps(&nal)
                        .ok_or("the sequence header is damaged")?,
                    PPS => order
                        .read_pps(&nal)
                        .ok_or("the picture header is damaged")?,
                    _ => {}
                }
                *known = Some(nal);
            }
            DELIMITER => {}
            0..=31 => {
                let is_first = nal.get(2).is_some_and(|byte| byte & 0x80 != 0);
                if is_first {
                    let shown = order.place(&nal).ok_or("a picture is damaged")?;
                    units.push(Unit {
                        lead: before.len(),
                        nals: std::mem::take(&mut before),
                        is_key: (16..=23).contains(&kind),
                        shown,
                    });
                }
                let unit = units.last_mut().ok_or("the video starts in the middle")?;
                unit.nals.push(whole);
            }
            // These belong to the picture in front of them.
            36..=38 | 40 | 45..=47 | 56..=63 => {
                if let Some(unit) = units.last_mut() {
                    unit.nals.push(whole);
                }
            }
            _ => before.push(whole),
        }
    }
    let [Some(vps), Some(sps), Some(pps)] = &parameters else {
        return Err("the encoder wrote no video".into());
    };
    let config = order
        .config(vps, sps, pps)
        .ok_or("the sequence header is damaged")?;
    let bits = order.bits();
    // This metadata is only for HDR, which needs 10 bits.
    let extras = if bits < 10 { Vec::new() } else { extras };
    let shown: Vec<_> = units.iter().map(|unit| unit.shown).collect();
    let shown = places(&shown);
    let mut file = File::open(path).map_err(text)?;
    let mut read = move |unit: &Unit, extra: Option<&Extra>| -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        let add = |data: &mut Vec<u8>, nal: Option<&Vec<u8>>| {
            if let Some(nal) = nal {
                data.extend((nal.len() as u32).to_be_bytes());
                data.extend(nal);
            }
        };
        for (number, &(place, size)) in unit.nals.iter().enumerate() {
            if number == unit.lead {
                add(&mut data, extra.and_then(|extra| extra.before.as_ref()));
            }
            data.extend(size.to_be_bytes());
            file.seek(SeekFrom::Start(place))?;
            (&file).take(size.into()).read_to_end(&mut data)?;
        }
        add(&mut data, extra.and_then(|extra| extra.after.as_ref()));
        Ok(data)
    };
    let samples = units.into_iter().enumerate().map(move |(number, unit)| {
        let data = read(&unit, extras.get(shown[number])).map_err(text)?;
        Ok(timed(&times, number, shown[number], unit.is_key, data))
    });
    Ok(Coded {
        codec_id: "V_MPEGH/ISO/HEVC",
        config,
        bits,
        samples: Box::new(samples),
    })
}

/// Splits a file at its start codes.
struct NalReader {
    file: File,
    buffer: Vec<u8>,
    /// Where the buffer starts in the file.
    place: u64,
    /// Where the current unit starts in the buffer, after its start code.
    start: Option<usize>,
    /// How far there is no other start code.
    seen: usize,
    is_at_end: bool,
}

impl NalReader {
    fn new(file: File) -> NalReader {
        NalReader {
            file,
            buffer: Vec::new(),
            place: 0,
            start: None,
            seen: 0,
            is_at_end: false,
        }
    }

    fn next(&mut self) -> io::Result<Option<(u64, Vec<u8>)>> {
        loop {
            let codes = self.buffer[self.seen..].windows(3);
            let code = codes.into_iter().position(|bytes| bytes == [0, 0, 1]);
            let code = code.map(|code| self.seen + code);
            let end = match code {
                Some(code) => code,
                None if self.is_at_end => self.buffer.len(),
                None => {
                    self.seen = self.buffer.len().saturating_sub(2);
                    self.read_more()?;
                    continue;
                }
            };
            let start = self.start;
            self.start = code.map(|code| code + 3);
            self.seen = code.map_or(end, |code| code + 3);
            if let Some(start) = start {
                // Zeros at the end belong to the next start code.
                let nal = &self.buffer[start..end];
                let length = nal
                    .iter()
                    .rposition(|&byte| byte != 0)
                    .map_or(0, |last| last + 1);
                return Ok(Some((self.place + start as u64, nal[..length].to_vec())));
            }
            if code.is_none() {
                return Ok(None);
            }
        }
    }

    fn read_more(&mut self) -> io::Result<()> {
        let done = self.start.unwrap_or(self.seen);
        self.buffer.drain(..done);
        self.place += done as u64;
        self.seen -= done;
        self.start = self.start.map(|_| 0);
        let count = (&self.file).take(1 << 20).read_to_end(&mut self.buffer)?;
        self.is_at_end = count == 0;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_places() {
        assert_eq!(places(&[0, 80, 40, 20, 60]), [0, 4, 2, 1, 3]);
    }
}
