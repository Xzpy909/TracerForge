//! Reads all containers but MKV and MP4, with `video-container-tracer`. What
//! comes out looks as if it were from one of those two, so that nobody else has
//! to care.

use std::collections::VecDeque;
use std::fs::File;

use aac_tracer::AdtsReader;
use subtitle_tracer::Format as SubtitleFormat;
use video_container_tracer::{Codec as Kind, Format, Packet as Raw, Reader, Track, TrackKind};
use video_tracer::Codec as OlderVideo;

use crate::headers::{H264Order, h264_config, hevc_config, with_lengths};
use crate::source::{
    SourceError, WindowsVideo, known_language, subtitle_name, video_name, video_of,
};
use crate::{
    ALWAYS, AudioFormat, Codec, Color, Packet, PcmFormat, SoundCodec, Stream, StreamKind,
    VideoDecoder, VideoFormat,
};

/// How many packets to look at to learn about the tracks.
const LOOK: usize = 3000;
/// How many packets of a video show whether they have times.
const LOOK_AT_TIMES: usize = 60;

pub(crate) struct OtherFile {
    reader: Reader<File>,
    streams: Vec<Stream>,
    shapes: Vec<Shape>,
    ready: VecDeque<Packet>,
    is_over: bool,
}

/// How to change the packets of a track.
enum Shape {
    Same,
    /// H.264 and HEVC, which get lengths in place of start codes.
    StartCodes,
    /// H.264 in containers that only know when to decode a picture.
    Untimed(Box<Untimed>),
    /// AAC with a header for each packet.
    Adts,
    Dvb,
}

impl OtherFile {
    pub fn open(file: File) -> Result<OtherFile, SourceError> {
        let mut reader = Reader::open(file)?;
        let facts = look(&mut reader)?;
        let mut streams = Vec::new();
        let mut shapes = Vec::new();
        let mut has_sound = false;
        for (index, (track, facts)) in reader.tracks().iter().zip(facts).enumerate() {
            let (mut stream, shape) = stream(index, track, facts);
            // Players start with the first one.
            stream.is_default = match stream.kind {
                StreamKind::Video => true,
                StreamKind::Audio => !std::mem::replace(&mut has_sound, true),
                _ => false,
            };
            streams.push(stream);
            shapes.push(shape);
        }
        Ok(OtherFile {
            reader,
            streams,
            shapes,
            ready: VecDeque::new(),
            is_over: false,
        })
    }

    pub fn streams(&self) -> &[Stream] {
        &self.streams
    }

    /// The short name of the kind of file.
    pub fn container(&self) -> &'static str {
        match self.reader.format() {
            Format::MpegTs => "TS",
            Format::M2ts => "M2TS",
            Format::MpegPs => "MPEG",
            Format::Avi => "AVI",
            Format::Flv => "FLV",
            Format::Asf => "WMV",
            Format::Ogg => "Ogg",
            _ => "Video",
        }
    }

    pub fn duration(&self) -> Option<i64> {
        self.reader.duration().filter(|&duration| duration > 0)
    }

    pub fn select(&mut self, streams: &[usize]) {
        self.reader.select(streams);
        self.forget();
    }

    pub fn seek(&mut self, time: i64) -> Result<(), SourceError> {
        self.forget();
        Ok(self.reader.seek(time)?)
    }

    fn forget(&mut self) {
        self.ready.clear();
        self.is_over = false;
        for shape in &mut self.shapes {
            if let Shape::Untimed(untimed) = shape {
                untimed.forget();
            }
        }
    }

    pub fn next_packet(&mut self) -> Result<Option<Packet>, SourceError> {
        loop {
            if let Some(packet) = self.ready.pop_front() {
                return Ok(Some(packet));
            }
            if self.is_over {
                return Ok(None);
            }
            let Some(raw) = self.reader.next_packet()? else {
                self.is_over = true;
                for shape in &mut self.shapes {
                    if let Shape::Untimed(untimed) = shape {
                        self.ready.extend(untimed.finish());
                    }
                }
                continue;
            };
            let Some(shape) = self.shapes.get_mut(raw.track) else {
                continue;
            };
            let is_video = self.streams[raw.track].kind == StreamKind::Video;
            match shape {
                Shape::Same => self.ready.push_back(packet(raw, is_video)),
                Shape::StartCodes => self
                    .ready
                    .push_back(packet(raw, is_video).with(with_lengths)),
                Shape::Untimed(untimed) => self.ready.extend(untimed.take(raw)),
                Shape::Adts => self
                    .ready
                    .push_back(packet(raw, is_video).with(without_header)),
                Shape::Dvb => self
                    .ready
                    .push_back(packet(raw, is_video).with(|data| for_mkv(data).to_vec())),
            }
        }
    }
}

impl Packet {
    fn with(self, change: impl FnOnce(&[u8]) -> Vec<u8>) -> Packet {
        Packet {
            data: change(&self.data),
            ..self
        }
    }
}

fn packet(raw: Raw, is_video: bool) -> Packet {
    let shown = match raw.time {
        // It only helps to decode what follows.
        Some(time) if time < 0 && is_video => 0..0,
        Some(time) if raw.trim_start > 0 => (time + raw.trim_start).max(0)..i64::MAX,
        _ => ALWAYS,
    };
    Packet {
        stream: raw.track,
        time: raw.time,
        duration: raw.duration,
        is_key: raw.is_key,
        shown,
        trim_end: raw.trim_end,
        addition: None,
        data: raw.data,
    }
}

/// The sound without the header in front of it.
fn without_header(data: &[u8]) -> Vec<u8> {
    let packet = AdtsReader::new(data).next().and_then(Result::ok);
    packet.map_or_else(|| data.to_vec(), |packet| packet.data.to_vec())
}

/// MKV files leave out the two bytes at the start of DVB subtitles, and the one
/// at the end.
fn for_mkv(data: &[u8]) -> &[u8] {
    let data = data.strip_prefix(&[0x20, 0]).unwrap_or(data);
    data.strip_suffix(&[0xff]).unwrap_or(data)
}

/// Pictures of H.264 that wait until their times are known. AVI files only tell
/// when to decode them. The pictures from one key picture to the next are shown
/// at the same times, but in another order.
struct Untimed {
    /// The parameter sets, with start codes.
    parameters: Vec<u8>,
    order: H264Order,
    /// With the number that tells the order.
    waiting: Vec<(i64, Packet)>,
}

impl Untimed {
    fn new(parameters: Vec<u8>) -> Untimed {
        let mut untimed = Untimed {
            parameters,
            order: H264Order::default(),
            waiting: Vec::new(),
        };
        untimed.forget();
        untimed
    }

    fn forget(&mut self) {
        self.waiting.clear();
        self.order = H264Order::default();
        self.order.place(&self.parameters);
    }

    fn take(&mut self, mut raw: Raw) -> Vec<Packet> {
        let place = self.order.place(&raw.data);
        raw.time = raw.decode_time.or(raw.time);
        let is_start = raw.is_key || place.is_some_and(|(is_fresh, _)| is_fresh);
        let done = if is_start { self.finish() } else { Vec::new() };
        // What cannot be read stays where it is.
        let last = self.waiting.last().map_or(0, |last| last.0);
        let number = place.map_or(last, |(_, number)| number);
        let packet = packet(raw, true).with(with_lengths);
        self.waiting.push((number, packet));
        done
    }

    fn finish(&mut self) -> Vec<Packet> {
        let waiting = std::mem::take(&mut self.waiting);
        let mut times: Vec<Option<i64>> = waiting.iter().map(|(_, packet)| packet.time).collect();
        times.sort();
        let mut order: Vec<usize> = (0..waiting.len()).collect();
        order.sort_by_key(|&place| waiting[place].0);
        let mut packets: Vec<Packet> = waiting.into_iter().map(|(_, packet)| packet).collect();
        for (place, time) in order.into_iter().zip(times) {
            packets[place].time = time;
        }
        packets
    }
}

/// What only the packets of a track tell.
#[derive(Default)]
struct Facts {
    /// The configuration as MKV files have it.
    config: Option<Vec<u8>>,
    /// The first parameter sets, with start codes.
    parameters: Vec<u8>,
    color: Option<Color>,
    layer: Option<u8>,
    is_untimed: bool,
}

/// Looks at the start of all tracks that do not describe themselves, and goes
/// back.
fn look(reader: &mut Reader<File>) -> Result<Vec<Facts>, SourceError> {
    let tracks = reader.tracks().to_vec();
    let may_lack_times = matches!(
        reader.format(),
        Format::Avi | Format::Asf | Format::Mxf | Format::Usm | Format::Psmf | Format::Nut
    );
    let mut facts: Vec<Facts> = tracks.iter().map(|_| Facts::default()).collect();
    // How many packets are still to be looked at.
    let mut left: Vec<usize> = Vec::new();
    for (track, facts) in tracks.iter().zip(&mut facts) {
        let times = if may_lack_times { LOOK_AT_TIMES } else { 1 };
        left.push(match track.codec() {
            Kind::H264 | Kind::Hevc => {
                if let Some(config) = track.config() {
                    facts.parameters = config.to_vec();
                    facts.config = config_of(track.codec(), config);
                }
                times
            }
            Kind::Vc1 if may_lack_times => times,
            Kind::Aac if track.config().is_none() => 1,
            Kind::Mp3 => 1,
            _ => 0,
        });
    }
    let is_open = |left: &[usize]| left.iter().any(|&left| left > 0);
    if !is_open(&left) {
        return Ok(facts);
    }
    let wanted = left.iter().enumerate().filter(|(_, left)| **left > 0);
    let wanted: Vec<usize> = wanted.map(|(track, _)| track).collect();
    reader.select(&wanted);
    for _ in 0..LOOK {
        let raw = match reader.next_packet() {
            Ok(Some(raw)) => raw,
            Ok(None) => break,
            Err(error) => {
                let error = SourceError::from(error);
                if error.is_final {
                    return Err(error);
                }
                continue;
            }
        };
        let (codec, left_here) = (tracks[raw.track].codec(), &mut left[raw.track]);
        if *left_here == 0 {
            continue;
        }
        let facts = &mut facts[raw.track];
        let is_known = match codec {
            Kind::H264 | Kind::Hevc => {
                if facts.config.is_none() {
                    facts.config = config_of(codec, &raw.data);
                    facts.parameters = raw.data.clone();
                }
                if codec == Kind::Hevc && facts.color.is_none() {
                    facts.color = facts
                        .config
                        .as_ref()
                        .and_then(|config| color_of_hevc(config, &raw.data));
                }
                facts.is_untimed |= raw.time.is_none() && raw.decode_time.is_some();
                facts.config.is_some()
            }
            Kind::Aac => {
                facts.config = config_of_aac(&raw.data);
                facts.config.is_some()
            }
            Kind::Mp3 => {
                facts.layer = layer(&raw.data);
                facts.layer.is_some()
            }
            _ => {
                facts.is_untimed |= raw.time.is_none() && raw.decode_time.is_some();
                true
            }
        };
        // The last one waits until everything is known.
        if is_known || *left_here > 1 {
            *left_here -= 1;
        }
        if !is_open(&left) {
            break;
        }
    }
    let all: Vec<usize> = (0..tracks.len()).collect();
    reader.select(&all);
    reader.seek(0)?;
    Ok(facts)
}

fn config_of(codec: Kind, data: &[u8]) -> Option<Vec<u8>> {
    match codec {
        Kind::H264 => h264_config(data),
        _ => hevc_config(data),
    }
}

/// Only the decoder knows the colors. They are the same in all pictures.
fn color_of_hevc(config: &[u8], picture: &[u8]) -> Option<Color> {
    let stream = Stream {
        config: Some(config.to_vec()),
        ..Stream::new(0, StreamKind::Video, Codec::Hevc, "HEVC")
    };
    let mut decoder = VideoDecoder::new(&stream).ok()?;
    decoder.decode(&with_lengths(picture), 0).ok()?;
    decoder.flush();
    Some(decoder.next_picture().ok()??.color)
}

/// The settings in the header of a packet, as MKV and MP4 files have them.
pub(crate) fn config_of_aac(data: &[u8]) -> Option<Vec<u8>> {
    let packet = AdtsReader::new(data).next()?.ok()?;
    const RATES: [u32; 13] = [
        96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350,
    ];
    let rate = RATES.iter().position(|&rate| rate == packet.sample_rate)?;
    let kind = u16::from(packet.object_type);
    let layout = u16::from(packet.channel_configuration);
    let bits = kind << 11 | (rate as u16) << 7 | layout << 3;
    Some(bits.to_be_bytes().to_vec())
}

/// Which layer of MPEG audio it is, 1 to 3.
fn layer(data: &[u8]) -> Option<u8> {
    match data {
        [0xff, second, ..] if second >> 5 == 7 => match second >> 1 & 3 {
            0 => None,
            code => Some(4 - code),
        },
        _ => None,
    }
}

fn older(codec: Kind, format_is_flash: bool) -> Option<OlderVideo> {
    Some(match codec {
        Kind::Mpeg1Video | Kind::Mpeg2Video => OlderVideo::Mpeg2,
        Kind::Mpeg4Video => OlderVideo::Mpeg4,
        Kind::Vc1 | Kind::Wmv3 => OlderVideo::Vc1,
        Kind::MsMpeg4V1 => OlderVideo::MsMpeg4V1,
        Kind::MsMpeg4V2 => OlderVideo::MsMpeg4V2,
        Kind::MsMpeg4V3 => OlderVideo::MsMpeg4V3,
        Kind::Wmv1 => OlderVideo::Wmv1,
        Kind::Wmv2 => OlderVideo::Wmv2,
        Kind::H263 => OlderVideo::H263,
        Kind::SorensonH263 => OlderVideo::SorensonSpark,
        Kind::Vp3 => OlderVideo::Vp3,
        Kind::Vp6 if format_is_flash => OlderVideo::Vp6Flash,
        Kind::Vp6 => OlderVideo::Vp6,
        Kind::Vp6Alpha => OlderVideo::Vp6FlashAlpha,
        Kind::Mjpeg => OlderVideo::MotionJpeg,
        Kind::Theora => OlderVideo::Theora,
        Kind::Dv => OlderVideo::Dv,
        Kind::DnxHd => OlderVideo::Dnxhd,
        Kind::ProRes => OlderVideo::ProRes,
        Kind::Ffv1 => OlderVideo::Ffv1,
        _ => return None,
    })
}

/// Describes a track, and tells how to change its packets.
fn stream(index: usize, track: &Track, facts: Facts) -> (Stream, Shape) {
    let kind = match track.kind() {
        // The pictures for the second eye are of no use alone.
        _ if track.codec() == Kind::H264Mvc => StreamKind::Other,
        TrackKind::Video => StreamKind::Video,
        TrackKind::Audio => StreamKind::Audio,
        TrackKind::Subtitle => StreamKind::Subtitle,
        _ => StreamKind::Other,
    };
    let windows = track
        .windows_format()
        .filter(|_| kind == StreamKind::Video)
        .map(WindowsVideo::read);
    let fourcc = track
        .fourcc()
        .or(windows.and_then(|windows| windows.fourcc));
    let own = track.config().map(<[u8]>::to_vec);
    let mut config = own.clone();
    let mut shape = Shape::Same;
    let mut blocked = None;
    let sound = |codec, name, id| (Codec::Sound(codec), name, Some(id));
    let (codec, name, codec_id): (Codec, &str, Option<&str>) = match track.codec() {
        Kind::H264 => {
            config = facts.config;
            shape = match facts.is_untimed {
                true => Shape::Untimed(Box::new(Untimed::new(facts.parameters))),
                false => Shape::StartCodes,
            };
            (Codec::H264, "H.264", None)
        }
        Kind::Hevc => {
            config = facts.config;
            shape = Shape::StartCodes;
            blocked = facts.is_untimed.then_some(NO_TIMES);
            (Codec::Hevc, "HEVC", None)
        }
        Kind::Av1 => (Codec::Av1, "AV1", None),
        Kind::Vp8 => (Codec::Vp8, "VP8", None),
        Kind::Vp9 => (Codec::Vp9, "VP9", None),
        Kind::Aac => {
            if own.is_none() {
                config = facts.config;
                shape = Shape::Adts;
            }
            (Codec::Aac, "AAC", Some("A_AAC"))
        }
        Kind::AacLatm => (Codec::Other, "AAC (LATM)", None),
        Kind::Mp3 => match facts.layer {
            Some(1) => sound(SoundCodec::Mp1, "MP1", "A_MPEG/L1"),
            Some(2) => sound(SoundCodec::Mp2, "MP2", "A_MPEG/L2"),
            _ => (Codec::Sound(SoundCodec::Mp3), "MP3", Some("A_MPEG/L3")),
        },
        Kind::Ac3 => sound(SoundCodec::Ac3, "AC-3", "A_AC3"),
        Kind::Eac3 => sound(SoundCodec::Ac3, "E-AC-3", "A_EAC3"),
        Kind::Dts => sound(SoundCodec::Dts, "DTS", "A_DTS"),
        Kind::TrueHd => sound(SoundCodec::TrueHd, "TrueHD", "A_TRUEHD"),
        Kind::Vorbis => sound(SoundCodec::Vorbis, "Vorbis", "A_VORBIS"),
        Kind::Opus => (Codec::Opus, "Opus", Some("A_OPUS")),
        Kind::Flac => (Codec::Flac, "FLAC", Some("A_FLAC")),
        Kind::Wma1 | Kind::Wma2 | Kind::WmaPro | Kind::WmaLossless => {
            config = track.windows_format().map(<[u8]>::to_vec);
            (Codec::Sound(SoundCodec::Wma), "WMA", None)
        }
        Kind::Pcm => match track.audio().and_then(|audio| audio.pcm) {
            Some(pcm) => {
                let format = PcmFormat {
                    // 20 bits are stored in 24.
                    bits: pcm.bits.next_multiple_of(8),
                    is_float: pcm.is_float,
                    is_signed: pcm.is_signed,
                    is_big_endian: pcm.is_big_endian,
                };
                let id = match format {
                    PcmFormat { is_float: true, .. } if format.is_big_endian => None,
                    PcmFormat { is_float: true, .. } => Some("A_PCM/FLOAT/IEEE"),
                    // Samples with a byte have no sign in MKV files.
                    _ if format.is_signed != (format.bits > 8) => None,
                    _ if format.is_big_endian => Some("A_PCM/INT/BIG"),
                    _ => Some("A_PCM/INT/LIT"),
                };
                (Codec::Pcm(format), "PCM", id)
            }
            None => (Codec::Other, "PCM", None),
        },
        other => match (older(other, track.windows_format().is_none()), other) {
            (Some(codec), _) => {
                blocked = facts.is_untimed.then_some(NO_TIMES);
                (Codec::Video(codec), video_name(codec), None)
            }
            (_, Kind::Other) if kind == StreamKind::Video => {
                let (codec, name) = fourcc.map_or((Codec::Other, "unknown"), video_of);
                (codec, name, None)
            }
            _ => match subtitles(track, &mut config, &mut shape) {
                Some((format, id)) => (Codec::Subtitle(format), subtitle_name(format), id),
                None => (Codec::Other, "unknown", None),
            },
        },
    };
    let name = match (name, fourcc) {
        ("unknown", Some(fourcc)) if fourcc.iter().all(u8::is_ascii_graphic) => {
            String::from_utf8_lossy(&fourcc).into_owned()
        }
        ("unknown", _) => format!("{:?}", track.codec()),
        _ => name.to_owned(),
    };
    let audio = track.audio().map(|audio| AudioFormat {
        sample_rate: audio.sample_rate,
        channels: audio.channels,
        bits: audio.pcm.map(|pcm| pcm.bits),
    });
    // MKV files have to say this, so nothing else can be copied.
    let is_described = kind != StreamKind::Audio
        || audio
            .as_ref()
            .is_some_and(|audio| audio.sample_rate > 0 && audio.channels > 0);
    let delay = match (codec, config.as_deref()) {
        // What comes before the sound has times before 0.
        (Codec::Opus, Some([_, _, _, _, _, _, _, _, _, _, low, high, ..])) => {
            i64::from(u16::from_le_bytes([*low, *high])) * 1_000_000_000 / 48000
        }
        _ => 0,
    };
    let stream = Stream {
        config,
        fourcc,
        pixel_bits: windows.and_then(|windows| windows.pixel_bits),
        language: track.language().and_then(known_language),
        title: track.name().map(str::to_owned),
        is_for_deaf: track.is_for_hearing_impaired(),
        codec_id: codec_id.filter(|_| is_described).map(str::to_owned),
        delay,
        pre_roll: if codec == Codec::Opus { 80_000_000 } else { 0 },
        video: track.video().map(|video| VideoFormat {
            width: video.width,
            height: video.height,
            pixel_aspect: video.pixel_aspect.map_or(1.0, |(x, y)| x as f32 / y as f32),
            rotation: 0,
            frame_duration: None,
            color: facts.color.unwrap_or(Color::UNKNOWN),
        }),
        audio,
        blocked: match track.is_encrypted() {
            true => Some("it is encrypted".into()),
            false => blocked.map(str::to_owned),
        },
        ..Stream::new(index, kind, codec, &name)
    };
    (stream, shape)
}

const NO_TIMES: &str = "the file does not say when to show each picture";

/// The format of subtitles, and what MKV files call it if they can have it.
fn subtitles(
    track: &Track,
    config: &mut Option<Vec<u8>>,
    shape: &mut Shape,
) -> Option<(SubtitleFormat, Option<&'static str>)> {
    Some(match track.codec() {
        Kind::Pgs => (SubtitleFormat::Pgs, Some("S_HDMV/PGS")),
        Kind::TextSt => (SubtitleFormat::TextSt, None),
        Kind::DvbSubtitle => {
            *shape = Shape::Dvb;
            // MKV files have the pages first, and then the type.
            let mut descriptors = track.descriptors().iter();
            let first = descriptors.find(|known| known.tag == 0x59);
            *config = match first.map(|first| &first.data[..]) {
                // The language, the type and the pages.
                Some(&[_, _, _, kind, a, b, c, d, ..]) => Some(vec![a, b, c, d, kind]),
                _ => None,
            };
            let id = config.is_some().then_some("S_DVBSUB");
            (SubtitleFormat::DvbSub, id)
        }
        Kind::Teletext => {
            // The descriptor tells which pages have subtitles.
            let mut descriptors = track.descriptors().iter();
            let pages = descriptors.find(|known| matches!(known.tag, 0x46 | 0x56));
            *config = pages.map(|pages| pages.data.clone());
            (SubtitleFormat::Teletext, None)
        }
        // Without their colors, which are in another file.
        Kind::DvdSubtitle => (SubtitleFormat::VobSub, None),
        Kind::SvcdSubtitle => (SubtitleFormat::Svcd, None),
        Kind::CvdSubtitle => (SubtitleFormat::Cvd, None),
        Kind::Xsub => (SubtitleFormat::Xsub, None),
        Kind::Text => (SubtitleFormat::Srt, None),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describes_aac() {
        // LC, 48 kHz, stereo, 9 bytes with a header of 7
        let data = [0xff, 0xf1, 0x4c, 0x80, 0x01, 0x3f, 0xfc, 1, 2];
        assert_eq!(config_of_aac(&data), Some(vec![0x11, 0x90]));
        assert_eq!(without_header(&data), [1, 2]);
        assert_eq!(config_of_aac(&[1, 2, 3]), None);
    }

    #[test]
    fn knows_the_layers() {
        assert_eq!(layer(&[0xff, 0xfb]), Some(3));
        assert_eq!(layer(&[0xff, 0xfd]), Some(2));
        assert_eq!(layer(&[0xff, 0xff]), Some(1));
        assert_eq!(layer(&[0, 0xff]), None);
    }

    #[test]
    fn sorts_the_times_of_pictures() {
        let mut untimed = Untimed::new(Vec::new());
        let numbers = [(0, 0), (8, 40), (4, 80), (2, 120), (6, 160)];
        untimed.waiting = numbers
            .map(|(number, time)| {
                let packet = Packet {
                    stream: 0,
                    time: Some(time),
                    duration: None,
                    is_key: false,
                    shown: ALWAYS,
                    trim_end: 0,
                    addition: None,
                    data: Vec::new(),
                };
                (number, packet)
            })
            .into();
        let times: Vec<_> = untimed.finish().iter().map(|p| p.time.unwrap()).collect();
        assert_eq!(times, [0, 160, 80, 40, 120]);
    }
}
