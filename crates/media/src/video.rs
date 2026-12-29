//! One adapter for each video tracer.
//!
//! All of them get packets as they are in the container, and give pictures in
//! the order in which they are shown. Each packet has a tag, which comes back
//! with its picture and tells its time.

use std::collections::VecDeque;
use std::thread::available_parallelism;

use crate::headers::H264Sequence;
use crate::{Codec, Color, Stream, Trouble, TroubleKind, guard, obstacle};

/// A decoded picture.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// The tag of the packet it was in.
    pub tag: Option<i64>,
    pub width: usize,
    pub height: usize,
    /// How much smaller the color planes are in each direction, as powers of
    /// two.
    pub chroma_shift: (u8, u8),
    /// Bits per sample, for luma and for color.
    pub depth: (u8, u8),
    /// Y, Cb and Cr, or only Y.
    pub planes: Vec<Plane>,
    pub color: Color,
    /// Where the color samples lie in relation to those of luma, for each
    /// direction. Otherwise they lie in the middle of the luma samples.
    pub is_chroma_at_edge: (bool, bool),
    /// Width and height of a pixel in relation to each other, if the video says
    /// it and the container may not.
    pub pixel_aspect: Option<(u32, u32)>,
    /// Whether the first row belongs to the earlier field, if the video says
    /// that the picture is interlaced.
    pub is_top_first: Option<bool>,
    /// Whether parts of it are missing.
    pub is_damaged: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plane {
    pub width: usize,
    pub height: usize,
    /// All rows, without gaps between them.
    pub samples: Samples,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Samples {
    Bytes(Vec<u8>),
    Words(Vec<u16>),
}

impl Plane {
    fn words<'a>(width: usize, height: usize, rows: impl Iterator<Item = &'a [u16]>) -> Plane {
        let mut samples = Vec::with_capacity(width * height);
        rows.take(height)
            .for_each(|row| samples.extend_from_slice(row));
        Plane {
            width,
            height,
            samples: Samples::Words(samples),
        }
    }
}

/// Makes other rows out of all rows.
fn with_rows(
    plane: Plane,
    width: usize,
    change: impl Fn(&dyn Fn(usize) -> u32, usize) -> u32,
) -> Plane {
    let (old, height) = (plane.width.max(1), plane.height);
    fn all<T: Copy + Into<u32>>(
        samples: &[T],
        old: usize,
        width: usize,
        change: impl Fn(&dyn Fn(usize) -> u32, usize) -> u32,
        back: fn(u32) -> T,
    ) -> Vec<T> {
        let rows = samples.chunks_exact(old).flat_map(|row| {
            let change = &change;
            (0..width).map(move |x| back(change(&|at| row[at.min(old - 1)].into(), x)))
        });
        rows.collect()
    }
    Plane {
        width,
        height,
        samples: match &plane.samples {
            Samples::Bytes(samples) => {
                Samples::Bytes(all(samples, old, width, change, |sample| sample as u8))
            }
            Samples::Words(samples) => {
                Samples::Words(all(samples, old, width, change, |sample| sample as u16))
            }
        },
    }
}

impl Plane {
    /// Every second sample is new, in the middle between two old ones.
    fn with_double_width(self) -> Plane {
        let width = self.width * 2;
        with_rows(self, width, |row, x| match x % 2 {
            0 => row(x / 2),
            _ => (row(x / 2) + row(x / 2 + 1)).div_ceil(2),
        })
    }

    fn with_double_height(self) -> Plane {
        fn doubled<T: Copy>(samples: &[T], width: usize) -> Vec<T> {
            let rows = samples.chunks_exact(width.max(1));
            rows.flat_map(|row| [row, row]).flatten().copied().collect()
        }
        Plane {
            width: self.width,
            height: self.height * 2,
            samples: match &self.samples {
                Samples::Bytes(samples) => Samples::Bytes(doubled(samples, self.width)),
                Samples::Words(samples) => Samples::Words(doubled(samples, self.width)),
            },
        }
    }

    fn with_half_width(self) -> Plane {
        let width = self.width.div_ceil(2);
        with_rows(self, width, |row, x| {
            (row(2 * x) + row(2 * x + 1)).div_ceil(2)
        })
    }
}

/// What the tracers have in common.
trait Adapter: Send {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble>;
    /// Gives a picture as soon as one can be had without waiting.
    fn next(&mut self) -> Result<Option<Picture>, Trouble>;
    /// Declares the end, so that `next` gives everything that is left.
    fn flush(&mut self);
    /// Forgets everything, to go on with a packet where decoding can start.
    fn reset(&mut self);
}

/// Decodes a video stream with its tracer.
pub struct VideoDecoder {
    adapter: Box<dyn Adapter>,
    stream: Stream,
}

impl VideoDecoder {
    /// Fails if there is no tracer for the stream, or if it does not accept the
    /// configuration.
    pub fn new(stream: &Stream) -> Result<VideoDecoder, Trouble> {
        if let Some(trouble) = obstacle(stream) {
            return Err(trouble);
        }
        let adapter = guard(|| new_adapter(stream))?;
        Ok(VideoDecoder {
            adapter,
            stream: stream.clone(),
        })
    }

    /// Takes a packet. Pictures come out of [`next_picture`](Self::next_picture), often later.
    pub fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        let result = guard(|| self.adapter.decode(data, tag));
        self.renew_after_crash(&result);
        result
    }

    /// The next picture in the order in which they are shown, if one is ready.
    pub fn next_picture(&mut self) -> Result<Option<Picture>, Trouble> {
        let result = guard(|| self.adapter.next());
        self.renew_after_crash(&result);
        result
    }

    /// Declares the end, so that [`next_picture`](Self::next_picture) gives all that is left.
    pub fn flush(&mut self) {
        let result = guard(|| {
            self.adapter.flush();
            Ok(())
        });
        self.renew_after_crash(&result);
    }

    /// Prepares for a packet from somewhere else in the file.
    pub fn reset(&mut self) {
        let result = guard(|| {
            self.adapter.reset();
            Ok(())
        });
        self.renew_after_crash(&result);
    }

    /// Nobody knows in what state a panic left the decoder.
    fn renew_after_crash<T>(&mut self, result: &Result<T, Trouble>) {
        if result
            .as_ref()
            .is_err_and(|trouble| trouble.kind == TroubleKind::Crashed)
            && let Ok(adapter) = guard(|| new_adapter(&self.stream))
        {
            self.adapter = adapter;
        }
    }
}

fn new_adapter(stream: &Stream) -> Result<Box<dyn Adapter>, Trouble> {
    let config = stream.config.as_deref();
    Ok(match stream.codec {
        Codec::H264 => Box::new(H264::new(config)?),
        Codec::Hevc => Box::new(Hevc::new(config)?),
        Codec::Av1 => Box::new(Av1::new(config)),
        Codec::Vp8 => Box::new(Vp8::new()),
        Codec::Vp9 => Box::new(Vp9::new()),
        Codec::Video(codec) => Box::new(Older::new(codec, stream)?),
        _ => return Err(Trouble::new(TroubleKind::NoTracer, "this is not video")),
    })
}

/// Threads for a decoder. One core stays free for everything else.
fn threads() -> usize {
    available_parallelism()
        .map_or(4, usize::from)
        .saturating_sub(1)
        .clamp(1, 16)
}

fn missing_config() -> Trouble {
    Trouble::new(
        TroubleKind::Damaged,
        "the container has no decoder configuration",
    )
}

struct H264 {
    decoder: r264_tracer::Decoder,
    /// The decoder does not give this along with the frames.
    color: Color,
}

impl H264 {
    fn new(config: Option<&[u8]>) -> Result<H264, Trouble> {
        let config = config.ok_or_else(missing_config)?;
        let mut decoder = r264_tracer::Decoder::with_threads(threads());
        decoder.configure(config).map_err(trouble_264)?;
        Ok(H264 {
            decoder,
            color: color_264(config).unwrap_or(Color::UNKNOWN),
        })
    }
}

fn trouble_264(error: r264_tracer::Error) -> Trouble {
    let kind = match error {
        r264_tracer::Error::Unsupported(_) => TroubleKind::Unsupported,
        r264_tracer::Error::MissingParameterSet => TroubleKind::Missing,
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

/// Reads the colors from the first sequence parameter set in an `avcC` box.
fn color_264(config: &[u8]) -> Option<Color> {
    let length = u16::from_be_bytes([*config.get(6)?, *config.get(7)?]);
    let unit = config.get(8..8 + usize::from(length))?;
    // Without it, the range is unknown.
    let has_usability = H264Sequence::read(unit)?.has_usability;
    let info = r264_tracer::StreamInfo::from_nal(unit).ok()?;
    let codes = info.colour_description();
    Some(Color {
        primaries: codes.map_or(2, |codes| codes.colour_primaries),
        transfer: codes.map_or(2, |codes| codes.transfer_characteristics),
        matrix: codes.map_or(2, |codes| codes.matrix_coefficients),
        full_range: has_usability.then(|| info.is_full_range()),
    })
}

impl Adapter for H264 {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        self.decoder
            .decode_sample(data, Some(tag))
            .map_err(trouble_264)
    }

    fn next(&mut self) -> Result<Option<Picture>, Trouble> {
        let Some(frame) = self.decoder.next_frame() else {
            return Ok(None);
        };
        // Video without color comes out as 4:2:0 with grey color planes.
        let chroma_shift = match frame.chroma_format() {
            r264_tracer::ChromaFormat::Yuv422 => (1, 0),
            _ => (1, 1),
        };
        let plane = |index| {
            let (width, height) = frame.plane_size(index);
            if let Some(rows) = frame.rows_16(index) {
                return Plane::words(width, height, rows);
            }
            let mut samples = Vec::with_capacity(width * height);
            frame
                .rows(index)
                .into_iter()
                .flatten()
                .for_each(|row| samples.extend_from_slice(row));
            Plane {
                width,
                height,
                samples: Samples::Bytes(samples),
            }
        };
        Ok(Some(Picture {
            tag: frame.timestamp(),
            width: frame.width(),
            height: frame.height(),
            chroma_shift,
            depth: (frame.bit_depth(0), frame.bit_depth(1)),
            planes: (0..3).map(plane).collect(),
            color: self.color,
            is_chroma_at_edge: (true, false),
            pixel_aspect: None,
            is_top_first: match frame.scan() {
                r264_tracer::Scan::Progressive => None,
                scan => Some(scan == r264_tracer::Scan::TopFieldFirst),
            },
            is_damaged: frame.is_damaged(),
        }))
    }

    fn flush(&mut self) {
        self.decoder.flush();
    }

    fn reset(&mut self) {
        self.decoder.reset();
    }
}

struct Hevc {
    decoder: r265_tracer::Decoder,
    /// Size of the length before each NAL unit.
    length_size: usize,
}

impl Hevc {
    fn new(config: Option<&[u8]>) -> Result<Hevc, Trouble> {
        let config = config.ok_or_else(missing_config)?;
        let short = || {
            Trouble::new(
                TroubleKind::Damaged,
                "the decoder configuration is too short",
            )
        };
        let (length_size, sets) = parse_hvcc(config).ok_or_else(short)?;
        let mut options = r265_tracer::Options::default();
        options.threads = threads().min(8);
        let mut decoder = r265_tracer::Decoder::new(options);
        for set in sets {
            decoder.push_nal(set).map_err(trouble_265)?;
        }
        Ok(Hevc {
            decoder,
            length_size,
        })
    }
}

/// Reads an `hvcC` box: the size of the lengths, and the NAL units in it.
fn parse_hvcc(config: &[u8]) -> Option<(usize, Vec<&[u8]>)> {
    let length_size = usize::from(config.get(21)? & 3) + 1;
    let arrays = *config.get(22)?;
    let mut rest = config.get(23..)?;
    let mut take = |count: usize| {
        let (taken, after) = rest.split_at_checked(count)?;
        rest = after;
        Some(taken)
    };
    let mut units = Vec::new();
    for _ in 0..arrays {
        let head = take(3)?;
        for _ in 0..u16::from_be_bytes([head[1], head[2]]) {
            let length = take(2)?;
            units.push(take(u16::from_be_bytes([length[0], length[1]]).into())?);
        }
    }
    Some((length_size, units))
}

/// Splits a packet into NAL units, each of which comes after its length.
fn units(data: &[u8], length_size: usize) -> impl Iterator<Item = &[u8]> {
    let mut rest = data;
    std::iter::from_fn(move || {
        let (length, after) = rest.split_at_checked(length_size)?;
        let length = length
            .iter()
            .fold(0, |sum, &byte| sum << 8 | usize::from(byte));
        // Damaged data may end early.
        let (unit, after) = after.split_at(length.min(after.len()));
        rest = after;
        Some(unit)
    })
    .filter(|unit| !unit.is_empty())
}

fn trouble_265(error: r265_tracer::Error) -> Trouble {
    let kind = match error {
        r265_tracer::Error::Unsupported(_) | r265_tracer::Error::TooLarge => {
            TroubleKind::Unsupported
        }
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

impl Adapter for Hevc {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        self.decoder.set_timestamp(Some(tag));
        let mut result = Ok(());
        for unit in units(data, self.length_size) {
            result = result.and(self.decoder.push_nal(unit).map_err(trouble_265));
        }
        self.decoder.end_picture();
        result
    }

    fn next(&mut self) -> Result<Option<Picture>, Trouble> {
        let Some(frame) = self.decoder.next_frame() else {
            return Ok(None);
        };
        let (x, y) = frame.chroma.subsampling();
        let chroma_shift = (u8::from(x == 2), u8::from(y == 2));
        let color = frame.color.map_or(Color::UNKNOWN, |color| Color {
            primaries: color.primaries as u8,
            transfer: color.transfer as u8,
            matrix: color.matrix as u8,
            full_range: Some(color.full_range),
        });
        let plane = |plane: r265_tracer::Plane| Plane {
            width: plane.width,
            height: plane.height,
            samples: Samples::Words(plane.data),
        };
        Ok(Some(Picture {
            tag: frame.timestamp,
            width: frame.width,
            height: frame.height,
            chroma_shift,
            depth: (frame.bit_depth_luma as u8, frame.bit_depth_chroma as u8),
            // The types of `chroma_sample_loc_type` in H.265, figure E.1.
            is_chroma_at_edge: (
                matches!(frame.chroma_location, 0 | 2 | 4),
                matches!(frame.chroma_location, 2 | 3),
            ),
            planes: frame.planes.into_iter().map(plane).collect(),
            color,
            pixel_aspect: None,
            is_top_first: match frame.scan {
                r265_tracer::Scan::TopFieldFirst => Some(true),
                r265_tracer::Scan::BottomFieldFirst => Some(false),
                _ => None,
            },
            is_damaged: frame.damaged,
        }))
    }

    fn flush(&mut self) {
        self.decoder.flush();
    }

    fn reset(&mut self) {
        self.decoder.reset();
    }
}

/// Frames of decoders that work on them in the background. Looking at the
/// samples waits for that, so the newest ones stay here for a while.
struct Waiting<F> {
    frames: VecDeque<(i64, F)>,
    /// How many to keep.
    keep: usize,
    is_flushing: bool,
}

impl<F> Waiting<F> {
    fn new(keep: usize) -> Waiting<F> {
        Waiting {
            frames: VecDeque::new(),
            keep,
            is_flushing: false,
        }
    }

    fn push(&mut self, tag: i64, frames: Vec<F>) {
        self.is_flushing = false;
        self.frames
            .extend(frames.into_iter().map(|frame| (tag, frame)));
    }

    fn pop(&mut self) -> Option<(i64, F)> {
        let is_ready = self.is_flushing || self.frames.len() > self.keep;
        if is_ready {
            self.frames.pop_front()
        } else {
            None
        }
    }

    fn clear(&mut self) {
        self.frames.clear();
        self.is_flushing = false;
    }
}

struct Av1 {
    decoder: av1_tracer::Decoder,
    waiting: Waiting<av1_tracer::Frame>,
    /// The sequence header in the `av1C` box. The stream may leave it out.
    header: Vec<u8>,
}

impl Av1 {
    fn new(config: Option<&[u8]>) -> Av1 {
        let header = config
            .and_then(|config| config.get(4..))
            .unwrap_or_default()
            .to_vec();
        let mut av1 = Av1 {
            decoder: av1_tracer::Decoder::new(),
            waiting: Waiting::new(threads()),
            header,
        };
        av1.reset();
        av1
    }
}

fn trouble_av1(error: av1_tracer::DecodeError) -> Trouble {
    let kind = match error {
        av1_tracer::DecodeError::Unsupported(_) => TroubleKind::Unsupported,
        av1_tracer::DecodeError::MissingReference => TroubleKind::Missing,
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

impl Adapter for Av1 {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        let frames = self.decoder.decode(data).map_err(trouble_av1)?;
        self.waiting.push(tag, frames);
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Picture>, Trouble> {
        let Some((tag, frame)) = self.waiting.pop() else {
            return Ok(None);
        };
        let (chroma_shift, is_monochrome) = match frame.layout() {
            av1_tracer::ChromaLayout::Monochrome => ((0, 0), true),
            av1_tracer::ChromaLayout::Yuv420 => ((1, 1), false),
            av1_tracer::ChromaLayout::Yuv422 => ((1, 0), false),
            av1_tracer::ChromaLayout::Yuv444 => ((0, 0), false),
        };
        let color = frame.color();
        let planes = frame.planes().take(if is_monochrome { 1 } else { 3 });
        let planes = planes.map(|plane| Plane::words(plane.width(), plane.height(), plane.rows()));
        Ok(Some(Picture {
            tag: Some(tag),
            width: frame.width(),
            height: frame.height(),
            chroma_shift,
            depth: (frame.bit_depth(), frame.bit_depth()),
            planes: planes.collect(),
            color: Color {
                primaries: color.primaries,
                transfer: color.transfer,
                matrix: color.matrix,
                full_range: Some(color.full_range),
            },
            is_chroma_at_edge: (
                true,
                color.chroma_position == av1_tracer::ChromaPosition::Colocated,
            ),
            pixel_aspect: None,
            is_top_first: None,
            is_damaged: false,
        }))
    }

    fn flush(&mut self) {
        self.waiting.is_flushing = true;
    }

    fn reset(&mut self) {
        self.waiting.clear();
        // The tracer has no way to forget only the frames.
        self.decoder = av1_tracer::Decoder::new();
        self.decoder.set_threads(threads());
        if !self.header.is_empty() {
            // If it is wrong, the packets have their own.
            let _ = self.decoder.decode(&self.header);
        }
    }
}

/// The formats of `video-tracer`.
struct Older {
    decoder: video_tracer::Decoder,
}

impl Older {
    fn new(codec: video_tracer::Codec, stream: &Stream) -> Result<Older, Trouble> {
        let mut decoder = video_tracer::Decoder::with_threads(codec, threads());
        if let Some(video) = &stream.video {
            decoder.set_size(video.width as usize, video.height as usize);
        }
        if let Some(fourcc) = stream.fourcc {
            decoder.set_fourcc(fourcc);
        }
        if let Some(bits) = stream.pixel_bits {
            decoder.set_bits_per_pixel(bits);
        }
        if let Some(config) = stream.config.as_deref().filter(|config| !config.is_empty()) {
            match decoder.configure(config).map_err(trouble_older) {
                Err(trouble) if trouble.kind == TroubleKind::Unsupported => return Err(trouble),
                // Most videos have the headers in the packets too.
                _ => {}
            }
        }
        Ok(Older { decoder })
    }
}

fn trouble_older(error: video_tracer::Error) -> Trouble {
    let kind = match error {
        video_tracer::Error::Unsupported(_) => TroubleKind::Unsupported,
        video_tracer::Error::Missing(_) => TroubleKind::Missing,
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

/// The start of a frame of ProRes: its size and its name. MKV files leave it
/// out.
fn prores_head(data: &[u8]) -> Option<[u8; 8]> {
    if data.get(4..8) == Some(b"icpf") {
        return None;
    }
    let mut head = *b"\0\0\0\0icpf";
    head[..4].copy_from_slice(&(data.len() as u32 + 8).to_be_bytes());
    Some(head)
}

impl Adapter for Older {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        let head = match self.decoder.codec() {
            video_tracer::Codec::ProRes => prores_head(data),
            _ => None,
        };
        let result = match head {
            Some(head) => self.decoder.decode(&[&head, data].concat(), Some(tag)),
            None => self.decoder.decode(data, Some(tag)),
        };
        result.map_err(trouble_older)
    }

    fn next(&mut self) -> Result<Option<Picture>, Trouble> {
        use video_tracer::{ChromaFormat, Codec};
        let Some(frame) = self.decoder.next_frame() else {
            return Ok(None);
        };
        // Encoders do not know the rare layouts, so they become the next larger
        // one. Only 4:4:0 loses something.
        let (chroma_shift, change): (_, fn(Plane) -> Plane) = match frame.chroma_format() {
            ChromaFormat::Yuv420 => ((1, 1), |plane| plane),
            ChromaFormat::Yuv422 => ((1, 0), |plane| plane),
            ChromaFormat::Yuv440 => ((1, 1), Plane::with_half_width),
            ChromaFormat::Yuv411 => ((1, 0), Plane::with_double_width),
            ChromaFormat::Yuv410 => ((1, 1), |plane| {
                plane.with_double_width().with_double_height()
            }),
            ChromaFormat::Yuv444 | ChromaFormat::Gray => ((0, 0), |plane| plane),
            _ => {
                let what = "an unknown layout of the color planes";
                return Err(Trouble::new(TroubleKind::Unsupported, what));
            }
        };
        let plane = |index| {
            let (width, height) = frame.plane_size(index);
            if let Some(rows) = frame.rows_16(index) {
                return Plane::words(width, height, rows);
            }
            let rows = frame.rows(index).into_iter().flatten();
            Plane {
                width,
                height,
                samples: Samples::Bytes(rows.take(height).flatten().copied().collect()),
            }
        };
        // The fourth one would tell how opaque the picture is.
        let count = match frame.chroma_format() {
            ChromaFormat::Gray => 1,
            _ => frame.plane_count().min(3),
        };
        let color = frame.color();
        // These come from MPEG-1 and JPEG, which have the color in the middle.
        let is_in_middle = matches!(
            self.decoder.codec(),
            Codec::MotionJpeg
                | Codec::H263
                | Codec::SorensonSpark
                | Codec::Theora
                | Codec::Vp3
                | Codec::Vp6
                | Codec::Vp6Flash
                | Codec::Vp6FlashAlpha
                | Codec::Cinepak
        );
        Ok(Some(Picture {
            tag: frame.timestamp(),
            width: frame.width(),
            height: frame.height(),
            chroma_shift,
            depth: (
                frame.bit_depth(0),
                frame.bit_depth(if count > 1 { 1 } else { 0 }),
            ),
            planes: (0..count)
                .map(|index| match index {
                    0 => plane(index),
                    _ => change(plane(index)),
                })
                .collect(),
            color: Color {
                primaries: color.primaries,
                transfer: color.transfer,
                matrix: color.matrix,
                full_range: color.full_range,
            },
            is_chroma_at_edge: (!is_in_middle, false),
            pixel_aspect: frame.pixel_aspect(),
            is_top_first: frame
                .interlaced()
                .map(|order| order == video_tracer::FieldOrder::TopFirst),
            is_damaged: frame.is_damaged(),
        }))
    }

    fn flush(&mut self) {
        self.decoder.flush();
    }

    fn reset(&mut self) {
        self.decoder.reset();
    }
}

fn trouble_vpx(error: vpx_tracer::DecodeError) -> Trouble {
    let kind = match error {
        vpx_tracer::DecodeError::Unsupported(_) => TroubleKind::Unsupported,
        vpx_tracer::DecodeError::MissingReference => TroubleKind::Missing,
        _ => TroubleKind::Damaged,
    };
    Trouble::new(kind, error)
}

fn picture_vpx(tag: i64, frame: &vpx_tracer::Frame) -> Picture {
    let chroma_shift = match frame.layout() {
        vpx_tracer::ChromaLayout::Yuv420 => (1, 1),
        vpx_tracer::ChromaLayout::Yuv422 => (1, 0),
        vpx_tracer::ChromaLayout::Yuv440 => (0, 1),
        _ => (0, 0),
    };
    let (primaries, transfer, matrix) = match frame.color_space() {
        vpx_tracer::ColorSpace::Bt601 | vpx_tracer::ColorSpace::Smpte170 => (6, 6, 6),
        vpx_tracer::ColorSpace::Bt709 => (1, 1, 1),
        vpx_tracer::ColorSpace::Smpte240 => (7, 7, 7),
        // The transfer function is only in the container.
        vpx_tracer::ColorSpace::Bt2020 => (9, 2, 9),
        vpx_tracer::ColorSpace::Srgb => (1, 13, 0),
        _ => (2, 2, 2),
    };
    let planes = frame.planes();
    let planes = planes.map(|plane| Plane::words(plane.width(), plane.height(), plane.rows()));
    Picture {
        tag: Some(tag),
        width: frame.width(),
        height: frame.height(),
        chroma_shift,
        depth: (frame.bit_depth(), frame.bit_depth()),
        planes: planes.collect(),
        color: Color {
            primaries,
            transfer,
            matrix,
            full_range: Some(frame.full_range()),
        },
        is_chroma_at_edge: (true, false),
        pixel_aspect: None,
        is_top_first: None,
        is_damaged: false,
    }
}

struct Vp8 {
    decoder: vpx_tracer::vp8::Decoder,
    waiting: Waiting<vpx_tracer::Frame>,
}

impl Vp8 {
    fn new() -> Vp8 {
        Vp8 {
            decoder: vpx_tracer::vp8::Decoder::new(),
            waiting: Waiting::new(0),
        }
    }
}

impl Adapter for Vp8 {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        self.waiting
            .push(tag, self.decoder.decode(data).map_err(trouble_vpx)?);
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Picture>, Trouble> {
        Ok(self.waiting.pop().map(|(tag, frame)| {
            // The bit in a VP8 stream says BT.601 whatever the video holds.
            let color = Color {
                full_range: Some(frame.full_range()),
                ..Color::UNKNOWN
            };
            Picture {
                color,
                ..picture_vpx(tag, &frame)
            }
        }))
    }

    fn flush(&mut self) {
        self.waiting.is_flushing = true;
    }

    fn reset(&mut self) {
        *self = Vp8::new();
    }
}

struct Vp9 {
    decoder: vpx_tracer::vp9::Decoder,
    waiting: Waiting<vpx_tracer::Frame>,
}

impl Vp9 {
    fn new() -> Vp9 {
        let mut decoder = vpx_tracer::vp9::Decoder::new();
        decoder.set_threads(threads());
        Vp9 {
            decoder,
            waiting: Waiting::new(threads()),
        }
    }
}

impl Adapter for Vp9 {
    fn decode(&mut self, data: &[u8], tag: i64) -> Result<(), Trouble> {
        self.waiting
            .push(tag, self.decoder.decode(data).map_err(trouble_vpx)?);
        Ok(())
    }

    fn next(&mut self) -> Result<Option<Picture>, Trouble> {
        Ok(self
            .waiting
            .pop()
            .map(|(tag, frame)| picture_vpx(tag, &frame)))
    }

    fn flush(&mut self) {
        self.waiting.is_flushing = true;
    }

    fn reset(&mut self) {
        *self = Vp9::new();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_rare_layouts() {
        let plane = |width, samples: &[u8]| Plane {
            width,
            height: samples.len() / width,
            samples: Samples::Bytes(samples.to_vec()),
        };
        let small = plane(2, &[10, 20, 30, 50]);
        assert_eq!(
            small.clone().with_double_width(),
            plane(4, &[10, 15, 20, 20, 30, 40, 50, 50])
        );
        assert_eq!(
            small.with_double_height(),
            plane(2, &[10, 20, 10, 20, 30, 50, 30, 50])
        );
        assert_eq!(plane(3, &[10, 20, 7]).with_half_width(), plane(2, &[15, 7]));
    }

    #[test]
    fn completes_frames_of_prores() {
        assert_eq!(prores_head(&[0; 12]), Some(*b"\0\0\0\x14icpf"));
        assert_eq!(prores_head(b"\0\0\0\x0cicpf\0\0\0\0"), None);
    }

    #[test]
    fn splits_packets() {
        let data = [0, 2, 7, 8, 0, 0, 0, 9, 5];
        let found: Vec<&[u8]> = units(&data, 2).collect();
        assert_eq!(found, [&[7, 8][..], &[5]]);
    }

    #[test]
    fn reads_the_configuration_of_hevc() {
        let mut config = vec![0; 21];
        config.extend([3, 1, 0x20, 0, 2, 0, 1, 42, 0, 2, 43, 44]);
        let (length_size, units) = parse_hvcc(&config).unwrap();
        assert_eq!(length_size, 4);
        assert_eq!(units, [&[42][..], &[43, 44]]);
        assert!(parse_hvcc(&config[..config.len() - 1]).is_none());
    }
}
