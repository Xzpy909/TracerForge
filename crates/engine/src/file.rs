//! Describes a file for the window.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Serialize;
use tracerforge_media::{
    Chapter, Codec, Details, Index, Seeker, Source, SourceError, Stream, StreamKind, date_text,
    name_sound, obstacle, profile,
};
use tracerforge_shared::opening::{Contents, Known, News, Step};

use crate::colors::{ColorOptions, Colors};
use crate::hdr::{self, HdrInfo};
use crate::mux::mp4_codec;
use crate::subtitles::from_name;

/// How many places of a video to look at.
const SAMPLES: usize = 16;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub title: Option<String>,
    pub video: VideoInfo,
    pub tracks: Vec<TrackInfo>,
    pub chapters: Vec<ChapterInfo>,
    pub tags: Vec<(String, String)>,
    /// What can be kept about the recording: names and values.
    pub origin: Vec<(String, String)>,
    pub attachments: Vec<AttachmentInfo>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoInfo {
    pub track: usize,
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub frames: usize,
    /// Frames per second, as a fraction.
    pub fps: (u32, u32),
    pub is_constant: bool,
    /// How long it is, in seconds.
    pub duration: f64,
    /// Whether it needs a display with more light than usual.
    pub is_hdr: bool,
    /// What it says about each of its pictures.
    pub hdr: HdrInfo,
    /// Frames to look at for black bars and interlacing.
    pub samples: Vec<usize>,
    /// What the encoders are told about its colors.
    pub colors: ColorOptions,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    /// Its place in the video file, or in its own file.
    pub index: usize,
    /// The file that it is from, if it was added to the video.
    pub file: Option<String>,
    /// `audio` or `subtitle`
    pub kind: &'static str,
    pub codec: String,
    pub language: Option<String>,
    pub name: Option<String>,
    pub is_default: bool,
    pub is_forced: bool,
    pub can_copy: bool,
    pub can_convert: bool,
    pub fits_mp4: bool,
    /// How much is in it, if that is known.
    pub bytes: Option<u64>,
    pub packets: Option<u64>,
    /// What the file says about its purpose, such as "SDH".
    pub marks: Vec<&'static str>,
    /// How much later to play it, in milliseconds.
    pub delay: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterInfo {
    pub frame: usize,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentInfo {
    pub name: String,
    pub size: u64,
}

/// The first video stream that can be decoded.
pub fn main_video(source: &Source) -> Result<Stream, String> {
    let mut videos = source
        .streams()
        .iter()
        .filter(|stream| stream.kind == StreamKind::Video);
    let video = videos.next().ok_or("There is no video in this file.")?;
    match obstacle(video) {
        None => Ok(video.clone()),
        Some(trouble) => Err(format!(
            "{} video cannot be opened: {}.",
            video.codec_name, trouble.what
        )),
    }
}

/// Reads a file. Finding all frames can take a while, so `tell` gets what happens.
pub fn describe(path: &Path, mut tell: impl FnMut(News)) -> Result<FileInfo, String> {
    let text = |error: SourceError| error.to_string();
    tell(News {
        phase: Some(Step::Contents),
        size: fs::metadata(path).ok().map(|facts| facts.len()),
        ..News::default()
    });
    let mut source = Source::open(path).map_err(text)?;
    let video = main_video(&source)?;
    let details = source.details().map_err(text)?;
    let origin = origin(&mut source).map_err(text)?;
    let mastering = source.mastering(&video).map_err(text)?;
    tell(News {
        contents: contents(&source, &video, &details),
        ..News::default()
    });
    let index = find_frames(path, &mut source, video.index, &mut tell).map_err(text)?;
    if index.is_empty() {
        return Err("The video has no pictures.".into());
    }
    let format = video
        .video
        .as_ref()
        .ok_or("The file does not describe its video.")?;
    let last = index.len() - 1;
    let duration = index.time(last) + index.duration(last) - index.time(0);
    // The index has gone through the file, so the names come last.
    name_sound(&mut source).map_err(text)?;
    let tracks = source.streams().iter().filter_map(|stream| {
        let amount = index.amount(stream.index);
        Some(TrackInfo {
            bytes: amount.map(|amount| amount.bytes),
            packets: amount.map(|amount| amount.packets),
            ..track(stream)?
        })
    });
    let entries = index.entries();
    let chapters = details
        .chapters
        .into_iter()
        .map(|Chapter { start, name, .. }| {
            // Rounded times may lie just behind their picture.
            let frame = entries.partition_point(|entry| entry.time < start - 2_000_000);
            ChapterInfo {
                frame: frame.min(last),
                name,
            }
        });
    let attachments = details
        .attachments
        .into_iter()
        .map(|attachment| AttachmentInfo {
            name: attachment.name,
            size: attachment.size,
        });
    tell(News {
        phase: Some(Step::Hdr),
        frames: Some(index.len()),
        ..News::default()
    });
    // The video itself often knows more about its colors than the file.
    let first = Source::open(path).ok().and_then(|source| {
        let mut seeker = Seeker::new(source, video.index, index.clone()).ok()?;
        seeker.picture(0).ok()
    });
    let color = first
        .as_ref()
        .map_or(format.color, |picture| picture.color.or(format.color));
    let colors = Colors::of(color, first.as_deref(), mastering.as_ref());
    let hdr = match Source::open(path) {
        Ok(source) => hdr::look(source, &video, color.transfer),
        Err(_) => HdrInfo::default(),
    };
    tell(News {
        hdr: Some(hdr.names()),
        ..News::default()
    });
    Ok(FileInfo {
        path: path.to_string_lossy().into_owned(),
        name: path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        title: source.title().map(str::to_owned),
        video: VideoInfo {
            track: video.index,
            codec: codec(&video),
            width: format.width,
            height: format.height,
            frames: index.len(),
            fps: index.frame_rate(),
            is_constant: index.is_constant(),
            duration: duration as f64 / 1e9,
            is_hdr: matches!(color.transfer, 16 | 18),
            hdr,
            samples: index.samples(SAMPLES),
            colors: colors.all_options(),
        },
        tracks: tracks.collect(),
        chapters: chapters.collect(),
        tags: details
            .tags
            .into_iter()
            .map(|tag| (tag.name, tag.value))
            .collect(),
        origin,
        attachments: attachments.collect(),
    })
}

fn codec(video: &Stream) -> String {
    match profile(video) {
        Some(profile) => format!("{} {profile}", video.codec_name),
        None => video.codec_name.clone(),
    }
}

/// What is known before the frames are.
fn contents(source: &Source, video: &Stream, details: &Details) -> Option<Contents> {
    let format = video.video.as_ref()?;
    let count = |kind| {
        let streams = source.streams().iter();
        streams.filter(|stream| stream.kind == kind).count()
    };
    let fps = format.frame_duration.filter(|&duration| duration > 0);
    Some(Contents {
        container: source.container().into(),
        codec: codec(video),
        width: format.width,
        height: format.height,
        fps: fps.map(|duration| ((1e12 / duration as f64).round() as u32, 1000)),
        duration: source.duration().map(|duration| duration as f64 / 1e9),
        audio: count(StreamKind::Audio),
        subtitles: count(StreamKind::Subtitle),
        chapters: details.chapters.len(),
        attachments: details.attachments.len(),
    })
}

fn find_frames(
    path: &Path,
    source: &mut Source,
    video: usize,
    tell: &mut impl FnMut(News),
) -> Result<Index, SourceError> {
    let found = Index::known(path, video);
    let known = match found {
        Some(_) => Some(Known::Before),
        None => source.has_table().then_some(Known::Table),
    };
    tell(News {
        phase: Some(Step::Frames),
        known,
        ..News::default()
    });
    if let Some(index) = found {
        return Ok(index);
    }
    let mut damaged = 0;
    let index = Index::open(path, source, video, |scan| {
        damaged = scan.damaged;
        tell(News {
            read: scan.position,
            frames: Some(scan.pictures),
            time: Some(scan.time as f64 / 1e9),
            damaged: Some(damaged),
            ..News::default()
        });
    })?;
    tell(News {
        damaged: Some(damaged),
        ..News::default()
    });
    Ok(index)
}

/// Describes the sound in a file, to add it to a video.
pub fn describe_sound(path: &Path) -> Result<Vec<TrackInfo>, String> {
    let text = |error: SourceError| error.to_string();
    let mut source = Source::open(path).map_err(text)?;
    name_sound(&mut source).map_err(text)?;
    let (name, delay) = delay_in_name(path);
    let (language, _) = from_name(&name);
    let tracks = source.streams().iter().filter_map(track);
    let tracks = tracks.filter(|track| track.kind == "audio");
    let mut tracks: Vec<TrackInfo> = tracks
        .map(|track| TrackInfo {
            file: Some(path.to_string_lossy().into_owned()),
            language: track.language.or_else(|| language.clone()),
            // The video has its own.
            is_default: false,
            delay,
            ..track
        })
        .collect();
    if tracks.is_empty() {
        return Err("There is no sound in this file.".into());
    }
    // With something else in the file, nobody knows how much is sound.
    if let ([track], 1) = (&mut tracks[..], source.streams().len()) {
        track.bytes = std::fs::metadata(path).ok().map(|about| about.len());
    }
    Ok(tracks)
}

/// Programs that take sound out of a video write into the name how much later it
/// starts: "Whiplash DELAY -21ms.ac3". Gives the name without that, and the delay.
fn delay_in_name(path: &Path) -> (PathBuf, i64) {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let found = stem.to_ascii_lowercase().rfind("delay").and_then(|place| {
        let (number, _) = stem[place + 5..].split_once("ms")?;
        let name = stem[..place].trim_end().to_owned() + ".";
        Some((name.into(), number.trim().parse().ok()?))
    });
    found.unwrap_or_else(|| (path.to_owned(), 0))
}

fn origin(source: &mut Source) -> Result<Vec<(String, String)>, SourceError> {
    let origin = source.origin()?;
    let date = |name: &str, date: Option<i64>| Some((name.to_owned(), date_text(date?)));
    let dates = [
        date("Created", origin.dates.created),
        date("Modified", origin.dates.modified),
    ];
    let facts = origin
        .facts
        .iter()
        .filter_map(|fact| Some((fact.label(), fact.text()?)));
    Ok(dates.into_iter().flatten().chain(facts).collect())
}

fn track(stream: &Stream) -> Option<TrackInfo> {
    let kind = match stream.kind {
        StreamKind::Audio => "audio",
        StreamKind::Subtitle => "subtitle",
        _ => return None,
    };
    let channels = stream.audio.as_ref().map(|audio| match audio.channels {
        channels @ 6..=8 => format!(" {}.1", channels - 1),
        channels => format!(" {channels}.0"),
    });
    let is_readable = stream.blocked.is_none();
    let id = stream.codec_id.as_deref();
    Some(TrackInfo {
        index: stream.index,
        file: None,
        kind,
        codec: format!("{}{}", stream.codec_name, channels.unwrap_or_default()),
        language: stream.language.clone(),
        name: stream.title.clone(),
        is_default: stream.is_default,
        is_forced: stream.is_forced,
        can_copy: is_readable && id.is_some(),
        // ASS already is what other text becomes.
        can_convert: obstacle(stream).is_none() && stream.codec != Codec::Ass,
        fits_mp4: id.is_some_and(|id| mp4_codec(id).is_some()),
        bytes: None,
        packets: None,
        marks: [
            (stream.is_for_deaf, "SDH"),
            (stream.is_commentary, "Commentary"),
        ]
        .into_iter()
        .filter_map(|(is_set, mark)| is_set.then_some(mark))
        .collect(),
        delay: 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_delay_in_a_name() {
        let of = |name: &str| {
            let (name, delay) = delay_in_name(Path::new(name));
            (from_name(&name).0, delay)
        };
        assert_eq!(
            of("Whiplash.eng DELAY -21ms.ac3"),
            (Some("eng".into()), -21)
        );
        assert_eq!(
            of("Moonforge_hu_DELAY 104 ms.dts"),
            (Some("hun".into()), 104)
        );
        assert_eq!(of("The delay of ms Calypso.flac"), (None, 0));
        assert_eq!(of("Calypso.ces.flac"), (Some("ces".into()), 0));
    }
}
