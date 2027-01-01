//! Reads packets from files, with `mkv-tracer`, `mp4-tracer` and
//! `video-container-tracer`, or from files with nothing but sound.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mkv_tracer::{MkvFile, TrackKind as MkvKind};
use mp4_tracer::{Codec as Mp4Codec, FourCc, TrackKind as Mp4Kind};

use subtitle_tracer::Format as SubtitleFormat;
use video_tracer::Codec as OlderVideo;

use crate::bare::BareFile;
use crate::other::OtherFile;
use crate::{
    ALWAYS, AudioFormat, Codec, Color, Packet, PcmFormat, SoundCodec, Stream, StreamKind,
    VideoFormat,
};

/// An open file.
pub struct Source {
    pub(crate) reader: Reader,
    pub(crate) path: PathBuf,
    streams: Vec<Stream>,
    selected: Vec<usize>,
    duration: Option<i64>,
    title: Option<String>,
    /// The same open file, which tells how far it was read.
    place: Option<File>,
}

pub(crate) enum Reader {
    Mkv(Box<MkvFile<File>>),
    Mp4(Box<mp4_tracer::Reader<File>>),
    Other(Box<OtherFile>),
    Bare(Box<BareFile>),
}

/// A packet without its data.
pub(crate) struct Found {
    pub stream: usize,
    pub time: Option<i64>,
    pub is_key: bool,
    pub is_shown: bool,
    pub size: u64,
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

impl From<video_container_tracer::Error> for SourceError {
    fn from(error: video_container_tracer::Error) -> SourceError {
        use video_container_tracer::Error;
        SourceError {
            tracer: Some("video-container-tracer"),
            what: match error {
                Error::UnknownFormat => {
                    "This is not a video or sound file that can be opened".into()
                }
                _ => error.to_string(),
            },
            is_final: matches!(error, Error::Io(_) | Error::UnknownFormat),
        }
    }
}

impl Source {
    /// Opens a file. The first bytes tell the format, not the name.
    pub fn open(path: &Path) -> Result<Source, SourceError> {
        let file = File::open(path)?;
        let place = file.try_clone().ok();
        let source = Source::read(path, file)?;
        Ok(Source { place, ..source })
    }

    fn read(path: &Path, mut file: File) -> Result<Source, SourceError> {
        let mut start = Vec::new();
        (&file).take(8).read_to_end(&mut start)?;
        file.seek(SeekFrom::Start(0))?;
        if mp4_tracer::is_mp4(&start) {
            return Source::open_mp4(path, mp4_tracer::Reader::open(file)?);
        }
        if start.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]) {
            return Ok(Source::open_mkv(path, MkvFile::open(file)?));
        }
        let mut file = match BareFile::open(file)? {
            Ok(file) => {
                return Ok(Source {
                    streams: vec![file.stream().clone()],
                    selected: Vec::new(),
                    duration: None,
                    title: None,
                    reader: Reader::Bare(Box::new(file)),
                    path: path.to_owned(),
                    place: None,
                });
            }
            Err(file) => file,
        };
        file.seek(SeekFrom::Start(0))?;
        let file = OtherFile::open(file)?;
        Ok(Source {
            streams: file.streams().to_vec(),
            selected: Vec::new(),
            duration: file.duration(),
            title: None,
            reader: Reader::Other(Box::new(file)),
            path: path.to_owned(),
            place: None,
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
            place: None,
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
            place: None,
        })
    }

    /// The tracer that reads this file.
    pub fn tracer(&self) -> &'static str {
        match self.reader {
            Reader::Mkv(_) => "mkv-tracer",
            Reader::Mp4(_) => "mp4-tracer",
            Reader::Other(_) => "video-container-tracer",
            Reader::Bare(ref file) => file.stream().codec.tracer().unwrap_or("none"),
        }
    }

    /// The short name of the kind of file.
    pub fn container(&self) -> &'static str {
        match &self.reader {
            Reader::Mkv(file) if file.is_webm() => "WebM",
            Reader::Mkv(_) => "MKV",
            Reader::Mp4(_) => "MP4",
            Reader::Bare(_) => "Sound",
            Reader::Other(file) => file.container(),
        }
    }

    /// Whether the file lists its frames, so that nobody has to look for them.
    pub fn has_table(&self) -> bool {
        matches!(self.reader, Reader::Mp4(_))
    }

    /// How far into the file the reader is, in bytes.
    pub fn position(&self) -> Option<u64> {
        self.place.as_ref()?.stream_position().ok()
    }

    pub fn streams(&self) -> &[Stream] {
        &self.streams
    }

    /// Gives the codec of a stream a better name.
    pub(crate) fn rename(&mut self, stream: usize, name: &str) {
        self.streams[stream].codec_name = name.to_owned();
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
            Reader::Other(file) => file.select(streams),
            // It has only one.
            Reader::Bare(_) => {}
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
            Reader::Other(file) => file.seek(time)?,
            Reader::Bare(file) => file.seek(time)?,
        }
        Ok(())
    }

    /// What is known about the next packet of the selected streams without its data,
    /// or `None` at the end. MKV files can skip the data, if that is wanted.
    pub(crate) fn next_found(&mut self, skips: bool) -> Result<Option<Found>, SourceError> {
        if let Reader::Mkv(file) = &mut self.reader
            && skips
        {
            let Some(frame) = file.next_frame_info()? else {
                return Ok(None);
            };
            let mut tracks = file.tracks().iter();
            let stream = tracks.position(|track| track.number == frame.track);
            return Ok(Some(Found {
                stream: stream.unwrap_or(usize::MAX),
                time: frame.time,
                is_key: frame.is_key,
                is_shown: !frame.is_invisible,
                size: frame.size,
            }));
        }
        Ok(self.next_packet()?.map(|packet| Found {
            stream: packet.stream,
            time: packet.time,
            is_key: packet.is_key,
            is_shown: !packet.shown.is_empty(),
            size: packet.data.len() as u64,
        }))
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
                    addition: frame
                        .additions()
                        .iter()
                        .find(|addition| addition.id == 1)
                        .map(|addition| addition.data.clone()),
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
                    addition: None,
                    data: packet.data,
                }))
            }
            Reader::Other(file) => file.next_packet(),
            Reader::Bare(file) => file.next_packet(),
        }
    }
}

pub(crate) fn known_language(language: &str) -> Option<String> {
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
    let is_windows = track.codec_id == "V_MS/VFW/FOURCC";
    let windows = track.codec_private.as_deref().filter(|_| is_windows);
    let windows = windows.map(WindowsVideo::read);
    let (codec, name) = match track.codec_id.as_str() {
        "V_MPEG4/ISO/AVC" => (Codec::H264, "H.264"),
        "V_MPEGH/ISO/HEVC" => (Codec::Hevc, "HEVC"),
        "V_AV1" => (Codec::Av1, "AV1"),
        "V_VP8" => (Codec::Vp8, "VP8"),
        "V_VP9" => (Codec::Vp9, "VP9"),
        "V_MPEG1" => (Codec::Video(OlderVideo::Mpeg2), "MPEG-1 video"),
        "V_MS/VFW/FOURCC" => match windows.and_then(|windows| windows.fourcc) {
            Some(fourcc) => video_of(fourcc),
            None => (Codec::Other, "V_MS/VFW/FOURCC"),
        },
        id if OlderVideo::from_matroska(id).is_some() => {
            let codec = OlderVideo::from_matroska(id).expect("it was just there");
            (Codec::Video(codec), video_name(codec))
        }
        id if id.starts_with("A_AAC") => (Codec::Aac, "AAC"),
        "A_OPUS" => (Codec::Opus, "Opus"),
        "A_FLAC" => (Codec::Flac, "FLAC"),
        "A_MPEG/L3" => (Codec::Sound(SoundCodec::Mp3), "MP3"),
        "A_PCM/INT/LIT" => (pcm(false, false), "PCM"),
        "A_PCM/INT/BIG" => (pcm(false, true), "PCM"),
        "A_PCM/FLOAT/IEEE" => (pcm(true, false), "PCM"),
        "A_EAC3" => (Codec::Sound(SoundCodec::Ac3), "E-AC-3"),
        id if id.starts_with("A_AC3") => (Codec::Sound(SoundCodec::Ac3), "AC-3"),
        id if id.starts_with("A_DTS") => (Codec::Sound(SoundCodec::Dts), "DTS"),
        "A_TRUEHD" | "A_MLP" => (Codec::Sound(SoundCodec::TrueHd), "TrueHD"),
        "A_VORBIS" => (Codec::Sound(SoundCodec::Vorbis), "Vorbis"),
        "A_ALAC" => (Codec::Sound(SoundCodec::Alac), "ALAC"),
        "A_MPEG/L2" => (Codec::Sound(SoundCodec::Mp2), "MP2"),
        "A_MPEG/L1" => (Codec::Sound(SoundCodec::Mp1), "MP1"),
        "A_MS/ACM" => sound_of(track.codec_private.as_deref().unwrap_or_default()),
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => (Codec::Ass, "ASS"),
        id if SubtitleFormat::from_matroska(id).is_some() => {
            let format = SubtitleFormat::from_matroska(id).expect("it was just there");
            (Codec::Subtitle(format), subtitle_name(format))
        }
        id => (Codec::Other, id),
    };
    Stream {
        index,
        kind,
        codec,
        codec_name: name.to_owned(),
        config: match windows {
            Some(windows) => Some(windows.rest.to_vec()),
            None => track.codec_private.clone(),
        },
        fourcc: windows.and_then(|windows| windows.fourcc),
        pixel_bits: windows.and_then(|windows| windows.pixel_bits),
        language: known_language(&track.language),
        title: track.name.clone(),
        is_default: track.is_default && track.is_enabled,
        is_forced: track.is_forced,
        is_for_deaf: track.is_for_hearing_impaired,
        is_commentary: track.is_commentary,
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

/// A `BITMAPINFOHEADER` and what follows it.
#[derive(Clone, Copy)]
pub(crate) struct WindowsVideo<'a> {
    pub fourcc: Option<[u8; 4]>,
    pub pixel_bits: Option<u16>,
    pub rest: &'a [u8],
}

impl WindowsVideo<'_> {
    pub fn read(data: &[u8]) -> WindowsVideo<'_> {
        let bits = data.get(14..16);
        WindowsVideo {
            fourcc: data.get(16..20).and_then(|code| code.try_into().ok()),
            pixel_bits: bits.map(|bits| u16::from_le_bytes([bits[0], bits[1]])),
            rest: data.get(40..).unwrap_or_default(),
        }
    }
}

/// The codec for four letters, with a name to read.
pub(crate) fn video_of(fourcc: [u8; 4]) -> (Codec, &'static str) {
    match OlderVideo::from_fourcc(fourcc) {
        Some(codec) => (Codec::Video(codec), video_name(codec)),
        None => (Codec::Other, "unknown"),
    }
}

/// The codec of a `WAVEFORMATEX`, with a name to read.
pub(crate) fn sound_of(format: &[u8]) -> (Codec, &'static str) {
    let number = |at: usize| match format.get(at..at + 2) {
        Some(&[low, high]) => u16::from_le_bytes([low, high]),
        _ => 0,
    };
    let bits = u32::from(number(14));
    // The extensible format has the number at another place.
    let tag = match number(0) {
        0xfffe => number(24),
        tag => tag,
    };
    let pcm = |is_float| {
        Codec::Pcm(PcmFormat {
            bits,
            is_float,
            is_signed: bits > 8,
            is_big_endian: false,
        })
    };
    match tag {
        1 => (pcm(false), "PCM"),
        3 => (pcm(true), "PCM"),
        0x50 => (Codec::Sound(SoundCodec::Mp2), "MP2"),
        0x55 => (Codec::Sound(SoundCodec::Mp3), "MP3"),
        0x160..=0x163 => (Codec::Sound(SoundCodec::Wma), "WMA"),
        0x2000 => (Codec::Sound(SoundCodec::Ac3), "AC-3"),
        0x2001 => (Codec::Sound(SoundCodec::Dts), "DTS"),
        _ => (Codec::Other, "unknown"),
    }
}

pub(crate) fn video_name(codec: OlderVideo) -> &'static str {
    match codec {
        OlderVideo::Mpeg2 => "MPEG-2 video",
        OlderVideo::Mpeg4 => "MPEG-4 Part 2",
        OlderVideo::MsMpeg4V1 => "Microsoft MPEG-4 v1",
        OlderVideo::MsMpeg4V2 => "Microsoft MPEG-4 v2",
        OlderVideo::MsMpeg4V3 => "Microsoft MPEG-4 v3",
        OlderVideo::Wmv1 => "WMV 7",
        OlderVideo::Wmv2 => "WMV 8",
        OlderVideo::H263 => "H.263",
        OlderVideo::SorensonSpark => "Sorenson Spark",
        OlderVideo::ProRes => "ProRes",
        OlderVideo::Vc1 => "VC-1",
        OlderVideo::MotionJpeg => "Motion JPEG",
        OlderVideo::Dnxhd => "DNxHD",
        OlderVideo::Dv => "DV",
        OlderVideo::Ffv1 => "FFV1",
        OlderVideo::HuffYuv => "HuffYUV",
        OlderVideo::UtVideo => "Ut Video",
        OlderVideo::Cinepak => "Cinepak",
        OlderVideo::Theora => "Theora",
        OlderVideo::Vp3 => "VP3",
        OlderVideo::Vp6 | OlderVideo::Vp6Flash | OlderVideo::Vp6FlashAlpha => "VP6",
        _ => "older video",
    }
}

/// What people call a format of subtitles.
pub fn subtitle_name(format: SubtitleFormat) -> &'static str {
    match format {
        SubtitleFormat::Srt => "SRT",
        SubtitleFormat::WebVtt | SubtitleFormat::WebVttWebm | SubtitleFormat::WebVttMp4 => "WebVTT",
        SubtitleFormat::Tx3g => "MP4 text",
        SubtitleFormat::Ttml | SubtitleFormat::TtmlSmooth => "TTML",
        SubtitleFormat::Usf => "USF",
        SubtitleFormat::Pgs => "PGS",
        SubtitleFormat::TextSt => "Blu-ray text",
        SubtitleFormat::VobSub => "VobSub",
        SubtitleFormat::DvbSub => "DVB",
        SubtitleFormat::Xsub => "DivX",
        SubtitleFormat::Svcd => "SVCD",
        SubtitleFormat::Cvd => "CVD",
        SubtitleFormat::Cea608Mp4 => "CEA-608",
        SubtitleFormat::Cea708Mp4 => "CEA-708",
        SubtitleFormat::Teletext => "Teletext",
        SubtitleFormat::Arib => "ARIB",
        SubtitleFormat::MicroDvd => "MicroDVD",
        SubtitleFormat::Sami => "SAMI",
        SubtitleFormat::EbuStl | SubtitleFormat::SpruceStl => "STL",
        SubtitleFormat::Lrc => "LRC",
        SubtitleFormat::Scc => "SCC",
        SubtitleFormat::Mcc => "MCC",
        _ => "text",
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
    let fourcc = description.map(|description| description.format().0);
    let older = fourcc.and_then(OlderVideo::from_fourcc);
    let subtitles = fourcc.and_then(SubtitleFormat::from_mp4);
    let (codec, name) = match description.map(|description| description.codec()) {
        Some(Mp4Codec::H264) => (Codec::H264, "H.264"),
        Some(Mp4Codec::Hevc) => (Codec::Hevc, "HEVC"),
        Some(Mp4Codec::Av1) => (Codec::Av1, "AV1"),
        Some(Mp4Codec::Vp8) => (Codec::Vp8, "VP8"),
        Some(Mp4Codec::Vp9) => (Codec::Vp9, "VP9"),
        Some(Mp4Codec::Aac) => (Codec::Aac, "AAC"),
        Some(Mp4Codec::Opus) => (Codec::Opus, "Opus"),
        Some(Mp4Codec::Flac) => (Codec::Flac, "FLAC"),
        Some(Mp4Codec::Mp3) => (Codec::Sound(SoundCodec::Mp3), "MP3"),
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
        Some(Mp4Codec::ProRes) => (Codec::Video(OlderVideo::ProRes), "ProRes"),
        Some(Mp4Codec::Mpeg4Video) => (Codec::Video(OlderVideo::Mpeg4), "MPEG-4 Part 2"),
        Some(Mp4Codec::Mpeg2Video) => (Codec::Video(OlderVideo::Mpeg2), "MPEG-2 video"),
        Some(Mp4Codec::Ac3) => (Codec::Sound(SoundCodec::Ac3), "AC-3"),
        Some(Mp4Codec::Eac3) => (Codec::Sound(SoundCodec::Ac3), "E-AC-3"),
        Some(Mp4Codec::Dts) => (Codec::Sound(SoundCodec::Dts), "DTS"),
        Some(Mp4Codec::Alac) => (Codec::Sound(SoundCodec::Alac), "ALAC"),
        Some(Mp4Codec::Vorbis) => (Codec::Sound(SoundCodec::Vorbis), "Vorbis"),
        _ if kind == StreamKind::Video && older.is_some() => {
            let codec = older.expect("it was just there");
            (Codec::Video(codec), video_name(codec))
        }
        _ if kind == StreamKind::Subtitle && subtitles.is_some() => {
            let format = subtitles.expect("it was just there");
            (Codec::Subtitle(format), subtitle_name(format))
        }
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
            .and_then(|description| match codec {
                Codec::Subtitle(SubtitleFormat::WebVttMp4) => {
                    description.extension(FourCc(*b"vttC"))
                }
                _ => description.config(),
            })
            .map(<[u8]>::to_vec),
        fourcc: fourcc.filter(|_| kind == StreamKind::Video),
        pixel_bits: None,
        language: track.language().and_then(known_language),
        title: track.name().map(str::to_owned),
        is_default: track.is_enabled(),
        is_forced: false,
        is_for_deaf: false,
        is_commentary: false,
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
            bits: match audio.pcm {
                Some(pcm) => Some(pcm.bits),
                None => description
                    .filter(|_| codec == Codec::Sound(SoundCodec::Alac))
                    .and_then(|description| alac_settings(description.config()?)?.get(5).copied())
                    .map(u32::from),
            },
        }),
        blocked: several
            .then(|| "the coding changes inside the track, which cannot be followed yet".into()),
    }
}

/// The settings of ALAC without the version and the flags that MP4 files have in
/// front of them.
pub fn alac_settings(config: &[u8]) -> Option<&[u8]> {
    match config {
        [0, 0, 0, 0, rest @ ..] if rest.len() >= 24 => Some(rest),
        _ => (config.len() >= 24).then_some(config),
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
        (_, Mp4Codec::Alac) => "A_ALAC",
        (_, Mp4Codec::Vorbis) => "A_VORBIS",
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
    fn reads_formats_of_windows() {
        let mut video = vec![0; 40];
        video[14] = 24;
        video[16..20].copy_from_slice(b"FFV1");
        video.extend([1, 2]);
        let read = WindowsVideo::read(&video);
        assert_eq!((read.pixel_bits, read.rest), (Some(24), &[1, 2][..]));
        let codec = video_of(read.fourcc.unwrap());
        assert_eq!(codec, (Codec::Video(OlderVideo::Ffv1), "FFV1"));
        assert_eq!(WindowsVideo::read(&[1]).fourcc, None);
        let mut sound = vec![0x61, 1, 2, 0];
        assert_eq!(sound_of(&sound).0, Codec::Sound(SoundCodec::Wma));
        sound[..2].copy_from_slice(&[0, 0]);
        assert_eq!(sound_of(&sound).0, Codec::Other);
    }

    #[test]
    fn reads_colors() {
        let color = parse_colr(b"nclx\0\x09\0\x10\0\x09\x80");
        assert_eq!((color.primaries, color.transfer, color.matrix), (9, 16, 9));
        assert_eq!(color.full_range, Some(true));
        assert_eq!(parse_colr(b"nclc\0\x01\0\x01\0\x01").full_range, None);
        assert_eq!(parse_colr(b"pro"), Color::UNKNOWN);
    }
}
