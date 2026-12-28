//! Files and decoders, with one shape for all tracers.

mod audio;
mod details;
mod index;
mod mix;
mod origin;
mod profile;
mod source;
pub mod units;
mod video;

pub use audio::{AudioDecoder, Sound};
pub use details::{Attachment, Chapter, Details, Mastering, Tag};
pub use index::{Entry, Index, Seeker};
pub use mix::{Mixer, Resampler, Speaker};
pub use origin::{Dates, Fact, Movie, Origin, StreamDates, boxes, date_text, mp4_date, read_movie};
pub use profile::profile;
pub use source::{Source, SourceError};
pub use video::{Picture, Plane, Samples, VideoDecoder};

use std::any::Any;
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// One of the tracks in a file.
#[derive(Debug, Clone)]
pub struct Stream {
    /// Its place in [`Source::streams`].
    pub index: usize,
    pub kind: StreamKind,
    pub codec: Codec,
    /// The codec for people to read.
    pub codec_name: String,
    /// What the decoder needs before the first packet.
    pub config: Option<Vec<u8>>,
    pub language: Option<String>,
    pub title: Option<String>,
    pub is_default: bool,
    /// Whether these are subtitles to show even if nobody asks for any.
    pub is_forced: bool,
    /// The name of the codec in MKV files, if the stream is from one.
    pub codec_id: Option<String>,
    /// How much of the start of the decoded sound is not meant to be heard, in
    /// nanoseconds. The times of the packets take it into account.
    pub delay: i64,
    /// How much has to be decoded before the sound is right, in nanoseconds.
    pub pre_roll: i64,
    pub video: Option<VideoFormat>,
    pub audio: Option<AudioFormat>,
    /// Why the container reader cannot give the packets of this stream.
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
    Subtitle,
    Other,
}

/// What a decoder is needed for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
    Av1,
    Vp8,
    Vp9,
    Aac,
    Opus,
    Flac,
    Mp3,
    Ass,
    Pcm(PcmFormat),
    /// There is no tracer for it.
    Other,
}

impl Codec {
    /// The tracer for this codec.
    pub fn tracer(self) -> Option<&'static str> {
        Some(match self {
            Codec::H264 => "r264-tracer",
            Codec::Hevc => "r265-tracer",
            Codec::Av1 => "av1-tracer",
            Codec::Vp8 | Codec::Vp9 => "vpx-tracer",
            Codec::Aac => "aac-tracer",
            Codec::Opus => "opus-tracer",
            Codec::Flac => "flac-tracer",
            Codec::Mp3 => "mp3-tracer",
            Codec::Ass => "ass-tracer",
            Codec::Pcm(_) | Codec::Other => return None,
        })
    }
}

/// How uncompressed sound is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PcmFormat {
    pub bits: u32,
    pub is_float: bool,
    pub is_signed: bool,
    pub is_big_endian: bool,
}

/// What the container says about the pictures.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoFormat {
    pub width: u32,
    pub height: u32,
    /// Width of a pixel divided by its height.
    pub pixel_aspect: f32,
    /// How far to turn the pictures clockwise, in degrees.
    pub rotation: u32,
    /// How long a picture is shown, in nanoseconds, if all take the same time.
    pub frame_duration: Option<i64>,
    pub color: Color,
}

/// What the container says about the sound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioFormat {
    pub sample_rate: u32,
    pub channels: u32,
    /// Bits per sample, if the file tells.
    pub bits: Option<u32>,
}

/// How to turn samples into colors, as code points of ITU-T H.273. 2 stands
/// for unspecified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub full_range: Option<bool>,
}

impl Color {
    pub const UNKNOWN: Color = Color {
        primaries: 2,
        transfer: 2,
        matrix: 2,
        full_range: None,
    };

    /// Takes what is unspecified here from somewhere else.
    pub fn or(self, other: Color) -> Color {
        let pick = |own, other| if own == 2 { other } else { own };
        Color {
            primaries: pick(self.primaries, other.primaries),
            transfer: pick(self.transfer, other.transfer),
            matrix: pick(self.matrix, other.matrix),
            full_range: self.full_range.or(other.full_range),
        }
    }

    /// Fills in what is still unspecified in the way most players do.
    pub fn guess(self, width: usize, height: usize) -> Color {
        let usual = if width >= 1280 || height > 576 { 1 } else { 6 };
        self.or(Color {
            primaries: usual,
            transfer: usual,
            matrix: usual,
            full_range: Some(false),
        })
    }
}

/// A piece of a stream for the decoder. Times are in nanoseconds.
#[derive(Debug, Clone)]
pub struct Packet {
    /// Index of the stream.
    pub stream: usize,
    /// When what is in it starts. Without a time it follows the previous one.
    pub time: Option<i64>,
    pub duration: Option<i64>,
    /// Whether decoding can start here.
    pub is_key: bool,
    /// The time during which to present it. Empty if it only has to be decoded.
    pub shown: Range<i64>,
    /// How much of the end of the sound is not meant to be heard.
    pub trim_end: i64,
    pub data: Vec<u8>,
}

/// The whole time, for [`Packet::shown`].
pub const ALWAYS: Range<i64> = 0..i64::MAX;

/// Why a decoder gave nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trouble {
    pub kind: TroubleKind,
    pub what: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TroubleKind {
    NoTracer,
    Unsupported,
    Damaged,
    /// Something earlier is missing. That is normal right after a jump.
    Missing,
    Crashed,
}

impl Trouble {
    pub fn new(kind: TroubleKind, what: impl ToString) -> Trouble {
        Trouble {
            kind,
            what: what.to_string(),
        }
    }

    /// For a picture that the decoder calls incomplete.
    pub fn damaged_picture() -> Trouble {
        Trouble::new(TroubleKind::Damaged, "a picture came out damaged")
    }
}

/// Runs a decoder and turns a panic into an error, so that the program lives on.
fn guard<T>(run: impl FnOnce() -> Result<T, Trouble>) -> Result<T, Trouble> {
    catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|panic| Err(crash(&*panic)))
}

fn crash(panic: &(dyn Any + Send)) -> Trouble {
    let text = panic.downcast_ref::<&str>().copied();
    let text = text.or_else(|| panic.downcast_ref::<String>().map(String::as_str));
    Trouble::new(
        TroubleKind::Crashed,
        text.unwrap_or("panic without a message"),
    )
}

/// Why a stream cannot be decoded, if that is known before trying.
pub fn obstacle(stream: &Stream) -> Option<Trouble> {
    let no_tracer = |what: &str| Some(Trouble::new(TroubleKind::NoTracer, what));
    if let Some(why) = &stream.blocked {
        return Some(Trouble::new(TroubleKind::Unsupported, why));
    }
    match (stream.kind, stream.codec) {
        (_, Codec::Mp3) => no_tracer("mp3-tracer reads whole .mp3 files only, not packets"),
        (StreamKind::Video | StreamKind::Audio, Codec::Other | Codec::Ass) => {
            no_tracer("there is no tracer for this codec")
        }
        (StreamKind::Subtitle, codec) if codec != Codec::Ass => {
            no_tracer("there is no tracer for these subtitles")
        }
        _ => None,
    }
}
