//! Reads packets from files, with `mkv-tracer` and `mp4-tracer`.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mkv_tracer::{MkvFile, TrackKind as MkvKind};
use mp4_tracer::{Codec as Mp4Codec, FourCc, TrackKind as Mp4Kind};

use crate::{
    ALWAYS, AudioFormat, Codec, Color, Packet, PcmFormat, Stream, StreamKind, VideoFormat,
};

/// An open file.
pub struct Source {
    pub(crate) reader: Reader,
    pub(crate) path: PathBuf,
    streams: Vec<Stream>,
    selected: Vec<usize>,
    duration: Option<i64>,
    title: Option<String>,
}

pub(crate) enum Reader {
    Mkv(Box<MkvFile<File>>),
    Mp4(Box<mp4_tracer::Reader<File>>),
}

/// Why nothing could be read.
#[derive(Debug, Clone)]
pub struct SourceError {
    /// The tracer that says so.
    pub tracer: Option<&'static str>,
    pub what: String,
    /// Whether it makes no sense to go on reading.
    pub is_final: bool,
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.what)
    }
}

impl std::error::Error for SourceError {}

impl From<io::Error> for SourceError {
    fn from(error: io::Error) -> SourceError {
        SourceError {
            tracer: None,
            what: error.to_string(),
            is_final: true,
        }
    }
}

impl From<mkv_tracer::Error> for SourceError {
    fn from(error: mkv_tracer::Error) -> SourceError {
        let is_final = matches!(
            error,
            mkv_tracer::Error::Io(_) | mkv_tracer::Error::UnexpectedEnd
        );
        SourceError {
            tracer: Some("mkv-tracer"),
            what: error.to_string(),
            is_final,
        }
    }
}

impl From<mp4_tracer::Error> for SourceError {
    fn from(error: mp4_tracer::Error) -> SourceError {
        let is_final = matches!(error, mp4_tracer::Error::Io(_));
        SourceError {
            tracer: Some("mp4-tracer"),
            what: error.to_string(),
            is_final,
        }
    }
}

impl Source {
    /// Opens a file. The first bytes tell the format, not the name.
    pub fn open(path: &Path) -> Result<Source, SourceError> {
        let mut file = File::open(path)?;
        let mut start = Vec::new();
        (&file).take(8).read_to_end(&mut start)?;
        file.seek(SeekFrom::Start(0))?;
        if mp4_tracer::is_mp4(&start) {
            return Source::open_mp4(path, mp4_tracer::Reader::open(file)?);
        }
        if start.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
            return Ok(Source::open_mkv(path, MkvFile::open(file)?));
        }
        let what = match &start[..] {
            [b'f', b'L', b'a', b'C', ..] | [b'I', b'D', b'3', ..] => {
                "Sound files without a container cannot be opened yet"
            }
            _ => "This is not an MKV, WebM, MP4 or MOV file",
        };
        Err(SourceError {
            tracer: None,
            what: what.into(),
            is_final: true,
        })
    }

    fn open_mkv(path: &Path, file: MkvFile<File>) -> Source {
        let streams = file.tracks().iter().enumerate();
        Source {
            streams: streams
                .map(|(index, track)| mkv_stream(index, track))
                .collect(),
            selected: Vec::new(),
            duration: file.info().duration,
            title: file.info().title.clone(),
            reader: Reader::Mkv(Box::new(file)),
            path: path.to_owned(),
        }
    }

    fn open_mp4(path: &Path, file: mp4_tracer::Reader<File>) -> Result<Source, SourceError> {
        let streams = file.tracks().iter().enumerate();
        Ok(Source {
            streams: streams
                .map(|(index, track)| mp4_stream(index, track))
                .collect(),
            selected: Vec::new(),
            duration: i64::try_from(file.duration().as_nanos())
                .ok()
                .filter(|&d| d > 0),
            title: None,
            reader: Reader::Mp4(Box::new(file)),
            path: path.to_owned(),
        })
    }

    /// The tracer that reads this file.
    pub fn tracer(&self) -> &'static str {
        match self.reader {
            Reader::Mkv(_) => "mkv-tracer",
            Reader::Mp4(_) => "mp4-tracer",
        }
    }

    pub fn streams(&self) -> &[Stream] {
        &self.streams
    }

    /// How long the file plays, in nanoseconds, if it tells.
    pub fn duration(&self) -> Option<i64> {
        self.duration
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Reads only these streams from now on. Go to some time afterwards.
    pub fn select(&mut self, streams: &[usize]) {
        self.selected = streams.to_vec();
        match &mut self.reader {
            Reader::Mkv(file) => {
                let numbers: Vec<u64> = streams.iter().map(|&i| file.tracks()[i].number).collect();
                file.select_tracks(|track| numbers.contains(&track.number));
            }
            Reader::Mp4(file) => file.select(streams),
        }
    }

    /// Goes to the last place at or before a time where decoding can start.
    pub fn seek(&mut self, time: i64) -> Result<(), SourceError> {
        let time = time.max(0);
        match &mut self.reader {
            Reader::Mkv(file) => {
                // Pictures are the ones that cannot start anywhere.
                let is_video = |&&i: &&usize| self.streams[i].kind == StreamKind::Video;
                let lead = self
                    .selected
                    .iter()
                    .find(is_video)
                    .or(self.selected.first());
                let Some(&lead) = lead else { return Ok(()) };
                let track = &file.tracks()[lead];
                let is_audio = self.streams[lead].kind == StreamKind::Audio;
                let pre_roll = if is_audio { track.seek_pre_roll } else { 0 };
                let number = track.number;
                file.seek(number, time.saturating_sub(pre_roll).max(0))?;
            }
            Reader::Mp4(file) => file.seek(Duration::from_nanos(time.unsigned_abs())),
        }
        Ok(())
    }

    /// The next packet of the selected streams, or `None` at the end.
    pub fn next_packet(&mut self) -> Result<Option<Packet>, SourceError> {
        match &mut self.reader {
            Reader::Mkv(file) => {
                let Some(frame) = file.next_frame()? else {
                    return Ok(None);
                };
                let number = frame.track();
                let stream = file
                    .tracks()
                    .iter()
                    .position(|track| track.number == number);
                let stream = stream.unwrap_or(usize::MAX);
                Ok(Some(Packet {
                    stream,
                    time: frame.time(),
                    duration: frame.duration(),
                    is_key: frame.is_key(),
                    shown: if frame.is_invisible() { 0..0 } else { ALWAYS },
                    trim_end: frame.discard_padding().max(0),
                    data: frame.into_data(),
                }))
            }
            Reader::Mp4(file) => {
                let Some(packet) = file.next_packet()? else {
                    return Ok(None);
                };
                let track = &file.tracks()[packet.track];
                let shown = packet.shown.map(|shown| {
                    track.nanoseconds(shown.start).max(0)..track.nanoseconds(shown.end)
                });
                Ok(Some(Packet {
                    stream: packet.track,
                    time: Some(track.nanoseconds(packet.sample.time)),
                    duration: Some(track.nanoseconds(packet.sample.duration.into())),
                    is_key: packet.sample.is_key,
                    shown: shown.unwrap_or(0..0),
                    trim_end: 0,
                    data: packet.data,
                }))
            }
        }
    }
}

fn known_language(language: &str) -> Option<String> {
    (!language.is_empty() && language != "und").then(|| language.to_owned())
}

fn mkv_stream(index: usize, track: &mkv_tracer::Track) -> Stream {
    let kind = match track.kind {
        MkvKind::Video => StreamKind::Video,
        MkvKind::Audio => StreamKind::Audio,
        MkvKind::Subtitle => StreamKind::Subtitle,
        _ => StreamKind::Other,
    };
    let audio = track.audio.as_ref();
    let bits = audio.and_then(|audio| audio.bit_depth).unwrap_or(16) as u32;
    let pcm = |is_float, is_big_endian| {
        Codec::Pcm(PcmFormat {
            bits,
            is_float,
            is_signed: bits > 8,
            is_big_endian,
        })
    };
    let (codec, name) = match track.codec_id.as_str() {
        "V_MPEG4/ISO/AVC" => (Codec::H264, "H.264"),
        "V_MPEGH/ISO/HEVC" => (Codec::Hevc, "HEVC"),
        "V_AV1" => (Codec::Av1, "AV1"),
        "V_VP8" => (Codec::Vp8, "VP8"),
        "V_VP9" => (Codec::Vp9, "VP9"),
        "V_PRORES" => (Codec::Other, "ProRes"),
        "V_MPEG1" => (Codec::Other, "MPEG-1 video"),
        "V_MPEG2" => (Codec::Other, "MPEG-2 video"),
        id if id.starts_with("V_MPEG4/ISO/") => (Codec::Other, "MPEG-4 Part 2"),
        id if id.starts_with("A_AAC") => (Codec::Aac, "AAC"),
        "A_OPUS" => (Codec::Opus, "Opus"),
        "A_FLAC" => (Codec::Flac, "FLAC"),
        "A_MPEG/L3" => (Codec::Mp3, "MP3"),
        "A_PCM/INT/LIT" => (pcm(false, false), "PCM"),
        "A_PCM/INT/BIG" => (pcm(false, true), "PCM"),
        "A_PCM/FLOAT/IEEE" => (pcm(true, false), "PCM"),
        "A_EAC3" => (Codec::Other, "E-AC-3"),
        id if id.starts_with("A_AC3") => (Codec::Other, "AC-3"),
        id if id.starts_with("A_DTS") => (Codec::Other, "DTS"),
        "A_TRUEHD" => (Codec::Other, "TrueHD"),
        "A_VORBIS" => (Codec::Other, "Vorbis"),
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => (Codec::Ass, "ASS"),
        "S_HDMV/PGS" => (Codec::Other, "PGS"),
        "S_TEXT/UTF8" => (Codec::Other, "SRT"),
        "S_TEXT/WEBVTT" => (Codec::Other, "WebVTT"),
        "S_VOBSUB" => (Codec::Other, "VobSub"),
        id => (Codec::Other, id),
    };
    Stream {
        index,
        kind,
        codec,
        codec_name: name.to_owned(),
        config: track.codec_private.clone(),
        language: known_language(&track.language),
        title: track.name.clone(),
        is_default: track.is_default && track.is_enabled,
        is_forced: track.is_forced,
        codec_id: Some(track.codec_id.clone()),
        delay: track.codec_delay,
        pre_roll: track.seek_pre_roll,
        video: track
            .video
            .as_ref()
            .map(|video| mkv_video(video, track.default_duration)),
        audio: audio.map(|audio| AudioFormat {
            sample_rate: audio.sample_rate as u32,
            channels: audio.channels as u32,
            bits: audio.bit_depth.map(|bits| bits as u32),
        }),
        blocked: track
            .unsupported
            .map(|why| format!("mkv-tracer cannot read this track: {why}")),
    }
}

fn mkv_video(video: &mkv_tracer::Video, frame_duration: Option<i64>) -> VideoFormat {
    let crop = &video.crop;
    let width = video.pixel_width.saturating_sub(crop.left + crop.right);
    let height = video.pixel_height.saturating_sub(crop.top + crop.bottom);
    let shown = video.display_width.zip(video.display_height);
    let shown = shown.filter(|&(w, h)| video.display_unit <= 3 && w > 0 && h > 0);
    let aspect = shown.map_or(1.0, |(w, h)| {
        (w * height) as f32 / (h * width).max(1) as f32
    });
    let code = |value: u64| u8::try_from(value).unwrap_or(2);
    let color = video
        .colour
        .as_ref()
        .map_or(Color::UNKNOWN, |colour| Color {
            primaries: code(colour.primaries),
            transfer: code(colour.transfer),
            matrix: code(colour.matrix),
            full_range: match colour.range {
                1 => Some(false),
                2 => Some(true),
                _ => None,
            },
        });
    // Matroska turns the other way round.
    let roll = video
        .projection
        .as_ref()
        .map_or(0.0, |projection| projection.roll);
    VideoFormat {
        width: width as u32,
        height: height as u32,
        // Rounded display sizes are not meant to stretch the picture.
        pixel_aspect: if (aspect - 1.0).abs() < 0.004 {
            1.0
        } else {
            aspect
        },
        rotation: (-roll).rem_euclid(360.0).round() as u32 % 360,
        frame_duration: frame_duration.filter(|&d| d > 0),
        color,
    }
}

fn mp4_stream(index: usize, track: &mp4_tracer::Track) -> Stream {
    let kind = match track.kind() {
        Mp4Kind::Video => StreamKind::Video,
        Mp4Kind::Audio => StreamKind::Audio,
        Mp4Kind::Text if !track.is_chapters() => StreamKind::Subtitle,
        _ => StreamKind::Other,
    };
    let description = track.descriptions().first();
    let audio = description.and_then(|description| description.audio());
    let pcm = audio.and_then(|audio| audio.pcm);
    let format = description.map_or_else(String::new, |d| d.format().to_string());
    let (codec, name) = match description.map(|description| description.codec()) {
        Some(Mp4Codec::H264) => (Codec::H264, "H.264"),
        Some(Mp4Codec::Hevc) => (Codec::Hevc, "HEVC"),
        Some(Mp4Codec::Av1) => (Codec::Av1, "AV1"),
        Some(Mp4Codec::Vp8) => (Codec::Vp8, "VP8"),
        Some(Mp4Codec::Vp9) => (Codec::Vp9, "VP9"),
        Some(Mp4Codec::Aac) => (Codec::Aac, "AAC"),
        Some(Mp4Codec::Opus) => (Codec::Opus, "Opus"),
        Some(Mp4Codec::Flac) => (Codec::Flac, "FLAC"),
        Some(Mp4Codec::Mp3) => (Codec::Mp3, "MP3"),
        Some(Mp4Codec::Pcm) => match pcm {
            Some(pcm) => {
                let format = PcmFormat {
                    bits: pcm.bits,
                    is_float: pcm.is_float,
                    is_signed: pcm.is_signed,
                    is_big_endian: pcm.is_big_endian,
                };
                (Codec::Pcm(format), "PCM")
            }
            None => (Codec::Other, "PCM"),
        },
        Some(Mp4Codec::ProRes) => (Codec::Other, "ProRes"),
        Some(Mp4Codec::Mpeg4Video) => (Codec::Other, "MPEG-4 Part 2"),
        Some(Mp4Codec::Mpeg2Video) => (Codec::Other, "MPEG-2 video"),
        Some(Mp4Codec::Ac3) => (Codec::Other, "AC-3"),
        Some(Mp4Codec::Eac3) => (Codec::Other, "E-AC-3"),
        Some(Mp4Codec::Dts) => (Codec::Other, "DTS"),
        Some(Mp4Codec::Alac) => (Codec::Other, "ALAC"),
        Some(Mp4Codec::Vorbis) => (Codec::Other, "Vorbis"),
        _ => (Codec::Other, format.as_str()),
    };
    let colr = description.and_then(|description| description.extension(FourCc(*b"colr")));
    let video = description.and_then(|description| description.video());
    let several = track.descriptions().iter().skip(1).any(|other| {
        Some(other.codec()) != description.map(|d| d.codec())
            || other.config() != description.and_then(|d| d.config())
    });
    Stream {
        index,
        kind,
        codec,
        codec_name: name.to_owned(),
        config: description
            .and_then(|description| description.config())
            .map(<[u8]>::to_vec),
        language: track.language().and_then(known_language),
        title: track.name().map(str::to_owned),
        is_default: track.is_enabled(),
        is_forced: false,
        codec_id: description.and_then(|description| mkv_name(description.codec(), codec)),
        delay: 0,
        pre_roll: 0,
        video: video.map(|video| VideoFormat {
            width: video.width,
            height: video.height,
            pixel_aspect: video.pixel_aspect.0 as f32 / video.pixel_aspect.1 as f32,
            rotation: track.rotation(),
            frame_duration: None,
            color: colr.map_or(Color::UNKNOWN, parse_colr),
        }),
        audio: audio.map(|audio| AudioFormat {
            sample_rate: audio.sample_rate,
            channels: audio.channels,
            bits: audio.pcm.map(|pcm| pcm.bits),
        }),
        blocked: several
            .then(|| "the coding changes inside the track, which cannot be followed yet".into()),
    }
}

/// What MKV files call a codec.
fn mkv_name(codec: Mp4Codec, known: Codec) -> Option<String> {
    let name = match (known, codec) {
        (Codec::Pcm(pcm), _) if pcm.is_float => "A_PCM/FLOAT/IEEE",
        (Codec::Pcm(pcm), _) if pcm.is_big_endian => "A_PCM/INT/BIG",
        (Codec::Pcm(_), _) => "A_PCM/INT/LIT",
        (_, Mp4Codec::H264) => "V_MPEG4/ISO/AVC",
        (_, Mp4Codec::Hevc) => "V_MPEGH/ISO/HEVC",
        (_, Mp4Codec::Av1) => "V_AV1",
        (_, Mp4Codec::Vp8) => "V_VP8",
        (_, Mp4Codec::Vp9) => "V_VP9",
        (_, Mp4Codec::Aac) => "A_AAC",
        (_, Mp4Codec::Opus) => "A_OPUS",
        (_, Mp4Codec::Flac) => "A_FLAC",
        (_, Mp4Codec::Mp3) => "A_MPEG/L3",
        (_, Mp4Codec::Ac3) => "A_AC3",
        (_, Mp4Codec::Eac3) => "A_EAC3",
        (_, Mp4Codec::Dts) => "A_DTS",
        _ => return None,
    };
    Some(name.to_owned())
}

/// Reads a `colr` box, which has an additional byte for the range in MP4 files.
fn parse_colr(colr: &[u8]) -> Color {
    let (b"nclx" | b"nclc", codes) = colr.split_at(colr.len().min(4)) else {
        return Color::UNKNOWN;
    };
    let code = |index: usize| match codes.get(2 * index..2 * index + 2) {
        Some(&[0, low]) => low,
        _ => 2,
    };
    Color {
        primaries: code(0),
        transfer: code(1),
        matrix: code(2),
        full_range: codes.get(6).map(|flags| flags & 0x80 != 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_colors() {
        let color = parse_colr(b"nclx\0\x09\0\x10\0\x09\x80");
        assert_eq!((color.primaries, color.transfer, color.matrix), (9, 16, 9));
        assert_eq!(color.full_range, Some(true));
        assert_eq!(parse_colr(b"nclc\0\x01\0\x01\0\x01").full_range, None);
        assert_eq!(parse_colr(b"pro"), Color::UNKNOWN);
    }
}
