//! Encodes a video from file to file.

use std::collections::VecDeque;
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::process::{Child, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use tracerforge_media::{
    Chapter, Color, Index, Mastering, Origin, Source, Stream, StreamDates, StreamKind, Tag,
    obstacle,
};
use tracerforge_shared::job::{
    Action, Chapters, Control, Encoder, HdrJob, Job, Phase, Picture, TrackJob,
};
use tracerforge_shared::tools::{Tools, media_type, quiet, read};

use crate::coded;
use crate::file::main_video;
use crate::hdr::{self, Dolby, Dynamic, Fitted};
use crate::mkv::{Extras, File};
use crate::mux::{self, Container};
use crate::parts::{self, Parts};
use crate::sound::{self, Target};
use crate::subtitles;
use crate::track::{Look, Samples, Store, Track, VideoLook};
use crate::y4m::{self, Format};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// A folder for what is only needed during a job.
struct Workshop(PathBuf);

impl Workshop {
    /// Next to the target, because there is room for the video.
    fn create(target: &Path) -> Result<Workshop, String> {
        let name = target.file_stem().unwrap_or_default().to_string_lossy();
        for number in 1..1000 {
            let end = if number == 1 {
                String::new()
            } else {
                format!(" {number}")
            };
            let folder = target.with_file_name(format!("{name} temp{end}"));
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Workshop(folder)),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(format!("{}: {error}", folder.display())),
            }
        }
        Err("there are too many folders for temporary files".into())
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Workshop {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Runs a job to its end. What happens is in `control`.
pub fn run(job: &Job, tools: &Tools, control: &Control) {
    let result = check(job).and_then(|()| work(job, tools, control));
    control.update(|status| match result {
        Ok(()) => {
            status.phase = Phase::Done;
            status.done = 1.0;
        }
        Err(_) if control.is_cancelled() => status.phase = Phase::Cancelled,
        Err(ref error) => {
            status.phase = Phase::Failed;
            status.error = Some(error.clone());
        }
    });
    if let Err(error) = result {
        control.say("");
        control.say(if control.is_cancelled() {
            "Cancelled".into()
        } else {
            error
        });
    }
}

fn check(job: &Job) -> Result<(), String> {
    let same = |a: &Path, b: &Path| {
        a.canonicalize()
            .ok()
            .zip(b.canonicalize().ok())
            .is_some_and(|(a, b)| a == b)
    };
    if same(&job.source, &job.target) {
        return Err("The target is the source. Choose another name.".into());
    }
    if job.target.exists() && !job.overwrite {
        return Err(format!("{} already exists.", job.target.display()));
    }
    let is_ordered = job.keep.iter().all(|(first, last)| first <= last)
        && job.keep.windows(2).all(|pair| pair[0].1 < pair[1].0);
    if !is_ordered {
        return Err("The parts to keep are not in order.".into());
    }
    if job.passes.is_empty() {
        return Err("There are no options for the encoder.".into());
    }
    Ok(())
}

fn work(job: &Job, tools: &Tools, control: &Control) -> Result<(), String> {
    control.update(|status| status.phase = Phase::Reading);
    let mut source = Source::open(&job.source).map_err(text)?;
    let video = main_video(&source)?;
    let details = source.details().map_err(text)?;
    let index = Index::open(&job.source, &mut source, video.index, |done| {
        control.update(|status| status.done = done);
    });
    let index = index.map_err(text)?;
    if job.keep.iter().any(|&(_, last)| last >= index.len()) {
        return Err("A part to keep ends after the video.".into());
    }
    // Where each track is. Files with subtitles have no streams.
    let mut origins: Vec<Option<(&Path, Stream)>> = Vec::new();
    for track in &job.tracks {
        let is_text_file = track.file.is_some() && !track.is_sound;
        if (is_text_file || track.action == Action::Ass) && job.container.is_mp4 {
            return Err("Subtitles need an MKV file.".into());
        }
        let (path, stream) = match &track.file {
            Some(_) if is_text_file => {
                origins.push(None);
                continue;
            }
            Some(file) => {
                let opened = Source::open(file);
                let opened = opened.map_err(|error| format!("{}: {error}", file.display()))?;
                (&**file, opened.streams().get(track.index).cloned())
            }
            None => (&*job.source, source.streams().get(track.index).cloned()),
        };
        // The file may be another one by now.
        let stream = stream.filter(|stream| !track.is_sound || stream.kind == StreamKind::Audio);
        let stream = stream.ok_or_else(|| format!("{}: the track is missing.", label(track)))?;
        let trouble = match track.action {
            Action::Copy => stream.blocked.clone(),
            _ => obstacle(&stream).map(|trouble| trouble.what.to_string()),
        };
        if let Some(trouble) = trouble {
            return Err(format!(
                "{} ({}): {trouble}",
                label(track),
                stream.codec_name
            ));
        }
        let fits = |id: &String| mux::mp4_codec(id).is_some();
        let is_copied = track.action == Action::Copy;
        if job.container.is_mp4 && is_copied && !stream.codec_id.as_ref().is_some_and(fits) {
            return Err(format!(
                "{} ({}) does not fit into MP4.",
                label(track),
                stream.codec_name
            ));
        }
        origins.push(Some((path, stream)));
    }
    let keep: Vec<RangeInclusive<usize>> = job.keep.iter().map(|&(a, b)| a..=b).collect();
    let parts = Parts::new(&keep, &index);
    let mut times = parts::times(&keep, &index);
    let wanted = wanted_hdr(job);
    let dynamic = match wanted.dolby_vision || wanted.hdr10_plus {
        true => hdr::read(&mut source, &video, &index, &keep, &wanted, |done| {
            control.update(|status| status.done = done);
            !control.is_cancelled()
        })?,
        false => None,
    };
    if let Some(folder) = job
        .target
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
    {
        fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    let workshop = Workshop::create(&job.target)?;
    let script = workshop.path("script.vpy");
    fs::write(&script, &job.script).map_err(text)?;

    let format = video.video.as_ref();
    let (n, d) = index.frame_rate();
    let picture = subtitles::Picture {
        width: format.map_or(1920, |format| format.width),
        height: format.map_or(1080, |format| format.height),
        rate: f64::from(n) / f64::from(d),
    };

    // The sound is converted while the video is encoded. What fails first ends
    // the others.
    let is_stopped = AtomicBool::new(false);
    let trouble = Mutex::new(None);
    let fail = |error: String| {
        lock(&trouble).get_or_insert(error);
        is_stopped.store(true, Ordering::Relaxed);
    };
    let (encoded, sounds) = thread::scope(|scope| {
        let tracks = job.tracks.iter().zip(&origins).enumerate();
        let converted = tracks.map(|(number, (track, origin))| {
            let store = workshop.path(&format!("track {number}.packets"));
            let (parts, is_stopped, fail) = (&parts, &is_stopped, &fail);
            let delay = track.delay * 1_000_000;
            let target = match (track.action, origin) {
                (Action::Opus, Some(_)) => {
                    Target::Opus(if track.kbps == 0 { 128 } else { track.kbps })
                }
                (Action::Flac, Some(_)) => Target::Flac,
                (Action::Copy, Some(_)) => return None,
                (Action::Ass, _) | (_, None) => {
                    return Some(scope.spawn(move || {
                        let is_cancelled = || is_stopped.load(Ordering::Relaxed);
                        let read = match (&track.file, origin) {
                            (Some(file), _) => subtitles::from_file(file, track.index, picture),
                            (None, Some((path, stream))) => {
                                subtitles::convert(path, stream, picture, is_cancelled)
                            }
                            (None, None) => Err("it is missing".into()),
                        };
                        let stored = read.and_then(|(described, samples)| {
                            let mut store = Store::create(&store).map_err(text)?;
                            for sample in subtitles::place(&samples, parts, delay) {
                                store.write(&sample).map_err(text)?;
                            }
                            Ok((described, store))
                        });
                        stored
                            .map_err(|error| fail(format!("{}: {error}", label(track))))
                            .ok()
                    }));
                }
            };
            let (path, stream) = origin.as_ref()?;
            Some(scope.spawn(move || {
                sound::convert(path, stream, target, parts, delay, &store, is_stopped)
                    .map_err(|error| fail(format!("{}: {error}", label(track))))
                    .ok()
            }))
        });
        let converted: Vec<_> = converted.collect();
        let encoded = encode(
            job,
            tools,
            control,
            &workshop,
            &keep,
            times.len(),
            dynamic.as_ref(),
            &is_stopped,
        );
        let encoded = encoded.map_err(fail).ok();
        let sounds = converted.into_iter().map(|thread| match thread?.join() {
            Ok(sound) => sound,
            Err(_) => {
                fail("A decoder crashed.".into());
                None
            }
        });
        (encoded, sounds.collect::<Vec<Option<(Track, Store)>>>())
    });
    if let Some(error) = lock(&trouble).take() {
        return Err(error);
    }
    let (coded, facts, fitted) = encoded.ok_or("The encoder wrote nothing.")?;
    control.check()?;

    control.update(|status| {
        status.phase = Phase::Writing;
        status.done = 0.0;
    });
    let mut is_constant = index.is_constant();
    times = parts::split(&times, factor(facts.frames, times.len()));
    if times.len() != facts.frames {
        // The script changed the number of frames, so theirs do not count.
        let (n, d) = facts.fps;
        let time = |number: usize| {
            (number as i128 * 1_000_000_000 * i128::from(d) / i128::from(n.max(1))) as i64
        };
        times = (0..facts.frames)
            .map(|n| (time(n), time(n + 1) - time(n)))
            .collect();
        is_constant = true;
    }
    let length = times.last().map_or(0, |last| last.0 + last.1);
    let dolby = fitted.dolby.as_ref().map(|&(dolby, _)| dolby);
    let has_hdr = dolby.is_some() || fitted.hdr10_plus.is_some();
    let coded = match job.encoder {
        Encoder::Av1 => coded::av1(&coded, times),
        Encoder::X264 => coded::h264(&coded, times),
        Encoder::X265 => coded::hevc(&coded, times, fitted.hevc_extras()),
    }?;
    // No filter turns the picture, so players still have to.
    let rotation = video.video.as_ref().map_or(0, |video| video.rotation);
    let mut look = VideoLook {
        rotation,
        ..facts.look(coded.bits, is_constant)
    };
    if coded.bits >= 10 {
        let is_av1 = job.encoder == Encoder::Av1;
        let config = |dolby: Dolby| dolby.config(is_av1, facts.width, facts.height, facts.fps);
        look.dolby_vision = dolby.map(config);
    } else if has_hdr {
        control.say("");
        control.say("Dolby Vision and HDR10+ are left out, because they need 10 bits.");
    }
    let mut origin = match job.container.keeps_origin {
        true => source.origin().map_err(text)?,
        false => Origin::default(),
    };
    // What somebody typed replaces what the source says.
    let typed = job.container.tags.iter().map(|(name, _)| name.trim());
    let typed: Vec<String> = typed.map(str::to_uppercase).collect();
    origin
        .facts
        .retain(|fact| !typed.contains(&fact.mkv_name()));
    let dates =
        |stream: usize| -> StreamDates { origin.streams.get(stream).copied().unwrap_or_default() };
    let tags = match (job.encoder, job.passes.last()) {
        (Encoder::Av1, Some(options)) => encoder_tags(&tools.av1enc, options, coded.bits),
        // The others write this into the video.
        _ => Vec::new(),
    };
    let video = Track {
        tags,
        config: Some(coded.config),
        name: job.container.video_name.clone(),
        language: job.container.video_language.clone(),
        is_default: true,
        dates: dates(video.index),
        ..Track::new(coded.codec_id, Look::Video(look))
    };
    if !job.tracks.is_empty() {
        control.say("");
        control.say("Tracks");
    }
    let mut tracks: Vec<(Track, Samples)> = vec![(video, coded.samples)];
    for ((track, origin), converted) in job.tracks.iter().zip(&origins).zip(sounds) {
        let stream = origin.as_ref().map(|(_, stream)| stream);
        let how = match track.action {
            Action::Copy => "copied".to_owned(),
            Action::Ass => "ASS".to_owned(),
            Action::Opus => format!("Opus, {} kb/s", track.kbps),
            Action::Flac => "FLAC".to_owned(),
        };
        let language = track.language.as_deref().unwrap_or("und");
        let codec = stream.map_or("", |stream| &stream.codec_name);
        control.say(match &track.file {
            None => format!("  {}  {language}  {codec}, {how}", track.index),
            Some(file) => {
                let name = file.file_name().unwrap_or_default().to_string_lossy();
                match codec {
                    "" => format!("  +  {language}  {name}"),
                    _ => format!("  +  {language}  {name}: {codec}, {how}"),
                }
            }
        });
        let (described, samples) = match converted {
            Some((described, store)) => (described, store.read().map_err(text)?),
            None => {
                let (path, stream) = origin.as_ref().ok_or("A track is missing.")?;
                let delay = track.delay * 1_000_000;
                (
                    sound::copied(stream)?,
                    sound::copy(path, stream, parts.clone(), delay)?,
                )
            }
        };
        let described = Track {
            name: track.name.clone(),
            language: track.language.clone(),
            is_default: track.is_default,
            is_forced: track.is_forced,
            is_for_deaf: stream.is_some_and(|stream| stream.is_for_deaf),
            is_commentary: stream.is_some_and(|stream| stream.is_commentary),
            dates: match track.file {
                None => dates(track.index),
                Some(_) => StreamDates::default(),
            },
            ..described
        };
        tracks.push((described, samples));
    }

    let chapters = match &job.container.chapters {
        Chapters::Source => moved(&details.chapters, &parts),
        Chapters::File(path) => read_chapters(&String::from_utf8_lossy(&read(path)?))?,
        Chapters::None => Vec::new(),
    };
    let mut attachments = Vec::new();
    if !job.container.is_mp4 {
        for &place in &job.container.kept_attachments {
            let known = details
                .attachments
                .get(place)
                .ok_or("an attachment is missing")?;
            attachments.push(File {
                name: known.name.clone(),
                media_type: known.media_type.clone(),
                description: known.description.clone(),
                data: source.read_attachment(place).map_err(text)?,
            });
        }
        for path in &job.container.added_attachments {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            attachments.push(File {
                media_type: media_type(&name).into(),
                name,
                description: None,
                data: read(path)?,
            });
        }
    }
    let tags = job
        .container
        .tags
        .iter()
        .filter(|(name, _)| !name.trim().is_empty());
    let extras = Extras {
        title: job.container.title.clone(),
        chapters,
        tags: tags
            .map(|(name, value)| Tag {
                name: name.clone(),
                value: value.clone(),
            })
            .collect(),
        origin,
        attachments,
    };
    let container = if job.container.is_mp4 {
        Container::Mp4
    } else {
        Container::Mkv
    };
    // The target only appears when it is complete.
    let name = if job.container.is_mp4 {
        "finished.mp4"
    } else {
        "finished.mkv"
    };
    let finished = workshop.path(name);
    mux::write(&finished, container, tracks, &extras, |time| {
        control.update(|status| status.done = (time as f64 / length.max(1) as f64).clamp(0.0, 1.0));
        !control.is_cancelled()
    })?;
    let size = fs::metadata(&finished).map_err(text)?.len();
    if job.target.exists() && !job.overwrite {
        return Err(format!(
            "{} appeared in the meantime.",
            job.target.display()
        ));
    }
    fs::rename(&finished, &job.target).map_err(text)?;
    control.update(|status| status.bytes = size);
    control.say("");
    control.say(format!("Wrote {}", job.target.display()));
    Ok(())
}

/// What to call a track in messages.
fn label(track: &TrackJob) -> String {
    match &track.file {
        Some(file) => file.display().to_string(),
        None => format!("Track {}", track.index),
    }
}

/// The files with HDR metadata for av1enc.
const RPU_FILE: &str = "rpu.bin";
const HDR10_PLUS_FILE: &str = "hdr10plus.json";

/// Which HDR metadata to carry over. The user may have given x265 a file.
fn wanted_hdr(job: &Job) -> HdrJob {
    let has = |name: &str| {
        let mut options = job.passes.iter().flatten();
        options.any(|option| option == name || option.starts_with(&format!("{name}=")))
    };
    let mut pairs = job.passes.iter().flat_map(|options| options.windows(2));
    let can_carry = match job.encoder {
        // This metadata is only for HDR, which needs 10 bits.
        Encoder::Av1 => !pairs.any(|pair| pair == ["--bits", "8"]),
        Encoder::X264 => false,
        Encoder::X265 => true,
    };
    HdrJob {
        dolby_vision: job.hdr.dolby_vision && can_carry && !has("--dolby-vision-rpu"),
        hdr10_plus: job.hdr.hdr10_plus && can_carry && !has("--dhdr10-info"),
        ..job.hdr.clone()
    }
}

/// Changes the HDR metadata for the new video, and writes the files for the
/// encoder.
fn fit_hdr(
    dynamic: &Dynamic,
    encoder: Encoder,
    facts: &Facts,
    workshop: &Workshop,
    control: &Control,
) -> Result<Fitted, String> {
    let transfer = facts.color().transfer;
    let fitted = dynamic.fit(facts.width, facts.height, facts.frames, transfer)?;
    if encoder == Encoder::Av1 {
        if let Some(file) = fitted.rpu_file() {
            fs::write(workshop.path(RPU_FILE), file).map_err(text)?;
        }
        if let Some(file) = fitted.hdr10_plus_file() {
            let file = file
                .map_err(|error| format!("HDR10+: {error}. Switch it off to encode without it."))?;
            fs::write(workshop.path(HDR10_PLUS_FILE), file).map_err(text)?;
        }
    }
    control.say("HDR metadata");
    for note in &fitted.notes {
        control.say(format!("  {note}"));
    }
    control.say("");
    Ok(fitted)
}

/// Where the chapters are after cutting.
fn moved(chapters: &[Chapter], parts: &Parts) -> Vec<Chapter> {
    let mut result: Vec<Chapter> = Vec::new();
    for chapter in chapters {
        let Some(start) = parts.place_or_next(chapter.start) else {
            continue;
        };
        // Of several that start in the same gap, the last one goes on.
        result.retain(|other| other.start != start);
        result.push(Chapter {
            start,
            end: None,
            name: chapter.name.clone(),
        });
    }
    result
}

/// Reads a text file with lines such as `CHAPTER01=00:01:02.345` and
/// `CHAPTER01NAME=Opening`.
fn read_chapters(file: &str) -> Result<Vec<Chapter>, String> {
    let mut chapters: Vec<Chapter> = Vec::new();
    for line in file.trim_start_matches('\u{feff}').lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        if key.ends_with("NAME") {
            if let Some(chapter) = chapters.last_mut() {
                chapter.name = value.to_owned();
            }
            continue;
        }
        let seconds = value.split(':').try_fold(0.0, |sum, part| {
            Some(sum * 60.0 + part.replace(',', ".").parse::<f64>().ok()?)
        });
        let seconds = seconds.ok_or_else(|| format!("{value} is not a time for a chapter"))?;
        chapters.push(Chapter {
            start: (seconds * 1e9).round() as i64,
            end: None,
            name: String::new(),
        });
    }
    match chapters.is_empty() {
        true => {
            Err("There are no chapters in the file. Lines look like CHAPTER01=00:01:02.345".into())
        }
        false => Ok(chapters),
    }
}

/// What the script says about its video.
#[derive(Debug, Clone, Deserialize)]
struct Facts {
    width: u32,
    height: u32,
    frames: usize,
    fps: (u32, u32),
    colors: Colors,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Colors {
    primaries: Option<u8>,
    transfer: Option<u8>,
    matrix: Option<u8>,
    range: Option<u8>,
    chroma: Option<u8>,
    mastering_x: Option<Vec<f64>>,
    mastering_y: Option<Vec<f64>>,
    white_x: Option<f64>,
    white_y: Option<f64>,
    min_luminance: Option<f64>,
    max_luminance: Option<f64>,
    max_light: Option<u64>,
    average_light: Option<u64>,
    aspect_x: Option<u32>,
    aspect_y: Option<u32>,
}

impl Facts {
    fn color(&self) -> Color {
        let colors = &self.colors;
        Color {
            primaries: colors.primaries.unwrap_or(2),
            transfer: colors.transfer.unwrap_or(2),
            matrix: colors.matrix.unwrap_or(2),
            full_range: colors.range.map(|range| range == 1),
        }
    }

    fn mastering(&self) -> Option<Mastering> {
        let colors = &self.colors;
        let primaries = colors
            .mastering_x
            .as_deref()
            .zip(colors.mastering_y.as_deref());
        let primaries = primaries.and_then(|(x, y)| match (x, y) {
            (&[rx, gx, bx], &[ry, gy, by]) => Some([(rx, ry), (gx, gy), (bx, by)]),
            _ => None,
        });
        let luminance = colors.min_luminance.zip(colors.max_luminance);
        let content_light = colors.max_light.zip(colors.average_light);
        let is_known = primaries.is_some() || luminance.is_some() || content_light.is_some();
        is_known.then(|| Mastering {
            primaries,
            white_point: colors.white_x.zip(colors.white_y),
            luminance,
            content_light,
        })
    }

    fn look(&self, bits: u32, is_constant: bool) -> VideoLook {
        let aspect = self.colors.aspect_x.zip(self.colors.aspect_y);
        VideoLook {
            width: self.width,
            height: self.height,
            pixel_aspect: aspect.filter(|&(x, y)| x > 0 && y > 0).unwrap_or((1, 1)),
            rotation: 0,
            frame_rate: is_constant.then_some(self.fps),
            bits,
            color: self.color(),
            chroma_place: match self.colors.chroma {
                Some(0) => Some((1, 2)),
                Some(1) => Some((2, 2)),
                Some(2) => Some((1, 1)),
                Some(3) => Some((2, 1)),
                _ => None,
            },
            mastering: self.mastering(),
            dolby_vision: None,
        }
    }

    /// Options that tell the encoder about the colors, unless there are some.
    fn options(&self, encoder: Encoder, given: &[String]) -> Vec<String> {
        let color = self.color();
        let primaries = match color.primaries {
            1 => "bt709",
            4 => "bt470m",
            5 => "bt470bg",
            6 => "smpte170m",
            7 => "smpte240m",
            8 => "film",
            9 => "bt2020",
            11 => "smpte431",
            12 => "smpte432",
            _ => "",
        };
        let transfer = match color.transfer {
            1 => "bt709",
            4 => "bt470m",
            5 => "bt470bg",
            6 => "smpte170m",
            7 => "smpte240m",
            8 => "linear",
            13 => "iec61966-2-1",
            14 => "bt2020-10",
            15 => "bt2020-12",
            16 => "smpte2084",
            18 => "arib-std-b67",
            _ => "",
        };
        let matrix = match color.matrix {
            1 => "bt709",
            5 => "bt470bg",
            6 => "smpte170m",
            7 => "smpte240m",
            9 => "bt2020nc",
            10 => "bt2020c",
            _ => "",
        };
        let range = match (color.full_range, encoder) {
            (Some(true), Encoder::X264) => "pc",
            (Some(true), _) => "full",
            _ => "",
        };
        let chroma = match (self.colors.chroma, encoder) {
            (Some(0), Encoder::Av1) => "left",
            (Some(2), Encoder::Av1) => "topleft",
            // The others take this for what is usual.
            _ => "",
        };
        let (mut display, mut light) = (String::new(), String::new());
        if let Some(mastering) = self.mastering() {
            if let (Some([red, green, blue]), Some(white), Some((low, high))) = (
                mastering.primaries,
                mastering.white_point,
                mastering.luminance,
            ) {
                let point = |(x, y): (f64, f64)| {
                    format!("({},{})", (x * 50000.0).round(), (y * 50000.0).round())
                };
                display = format!(
                    "G{}B{}R{}WP{}L({},{})",
                    point(green),
                    point(blue),
                    point(red),
                    point(white),
                    (high * 10000.0).round(),
                    (low * 10000.0).round()
                );
            }
            if let Some((pixel, average)) = mastering.content_light {
                light = format!("{pixel},{average}");
            }
        }
        let names = match encoder {
            Encoder::Av1 => ["--primaries", "--matrix", "--master-display", "--max-cll"],
            Encoder::X264 => [
                "--colorprim",
                "--colormatrix",
                "--mastering-display",
                "--cll",
            ],
            Encoder::X265 => [
                "--colorprim",
                "--colormatrix",
                "--master-display",
                "--max-cll",
            ],
        };
        let options = [
            (names[0], primaries),
            ("--transfer", transfer),
            (names[1], matrix),
            ("--range", range),
            ("--chroma", chroma),
            (names[2], &display),
            (names[3], &light),
        ];
        let missing = options.into_iter().filter(|(name, value)| {
            !value.is_empty() && !given.iter().any(|option| option == name)
        });
        missing
            .flat_map(|(name, value)| [name.to_owned(), value.to_owned()])
            .collect()
    }
}

/// Ends a process if nobody waits for it.
struct Running(Child);

/// How often to look whether a job was cancelled.
const GLANCE: Duration = Duration::from_millis(100);

impl Running {
    fn wait(&mut self) -> Result<ExitStatus, String> {
        self.0.wait().map_err(text)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Runs the encoder as often as necessary. Returns what it wrote.
fn encode(
    job: &Job,
    tools: &Tools,
    control: &Control,
    workshop: &Workshop,
    keep: &[RangeInclusive<usize>],
    kept: usize,
    dynamic: Option<&Dynamic>,
    is_stopped: &AtomicBool,
) -> Result<(PathBuf, Facts, Fitted), String> {
    let (program, name) = match job.encoder {
        Encoder::Av1 => (&tools.av1enc, "av1enc"),
        Encoder::X264 => (&tools.x264, "x264"),
        Encoder::X265 => (&tools.x265, "x265"),
    };
    if program.as_os_str().is_empty() {
        return Err(format!(
            "{name} was not found. Tell where it is under Tools, Programs."
        ));
    }
    let output = match job.encoder {
        Encoder::Av1 => "video.ivf",
        Encoder::X264 => "video.mkv",
        Encoder::X265 => "video.hevc",
    };
    let mut facts = None;
    let mut fitted = Fitted::default();
    let mut elapsed = Duration::ZERO;
    let mut all_fed = 0;
    for (number, options) in job.passes.iter().enumerate() {
        control.check()?;
        // Each pass has a speed of its own.
        let mut clock = Clock::new();
        let mut worker = tools.worker()?;
        worker
            .arg("encode")
            .arg(workshop.path("script.vpy"))
            .arg(workshop.path("facts.json"));
        worker
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let worker = worker
            .spawn()
            .map_err(|error| format!("Python did not start: {error}"))?;
        let mut worker = Running(worker);
        let errors = worker.0.stderr.take().expect("it was asked for");
        let errors = thread::spawn(move || {
            let mut text = Vec::new();
            let _ = BufReader::new(errors).read_to_end(&mut text);
            String::from_utf8_lossy(&text).trim().to_owned()
        });
        let video = worker.0.stdout.take().expect("it was asked for");
        let mut video = BufReader::with_capacity(1 << 20, video);
        let mut head = String::new();
        video.read_line(&mut head).map_err(text)?;
        let Some(format) = Format::parse(&head) else {
            worker.wait()?;
            let error = errors.join().unwrap_or_default();
            return Err(match error.is_empty() {
                true => "The script gave no video that can be encoded.".into(),
                false => error,
            });
        };
        let found = read(&workshop.path("facts.json"))?;
        let found: Facts = serde_json::from_slice(&found).map_err(text)?;

        if let Some(dynamic) = dynamic.filter(|_| number == 0) {
            fitted = fit_hdr(dynamic, job.encoder, &found, workshop, control)?;
        }
        let factor = factor(found.frames, kept);
        let mut options = options.clone();
        options.extend(found.options(job.encoder, &options));
        for (name, file) in [
            ("--dolby-vision", RPU_FILE),
            ("--hdr10plus", HDR10_PLUS_FILE),
        ] {
            if workshop.path(file).exists() {
                options.extend([name.to_owned(), file.to_owned()]);
            }
        }
        options.extend(["--frames".into(), found.frames.to_string()]);
        let is_analysis =
            job.encoder == Encoder::Av1 && options.windows(2).any(|pair| pair == ["--pass", "1"]);
        let last: &[&str] = match job.encoder {
            // The first pass only writes statistics.
            Encoder::Av1 if is_analysis => &["-"],
            Encoder::Av1 => &["-", output],
            Encoder::X264 => &["--demuxer", "y4m", "--output", output, "-"],
            Encoder::X265 => &["--y4m", "--input", "-", "--output", output],
        };
        options.extend(last.iter().map(|&option| option.to_owned()));
        if number > 0 {
            control.say("");
        }
        control.say(shown_command(name, &options));
        control.say("");
        let mut encoder = quiet(program);
        encoder.args(&options).current_dir(&workshop.0);
        // Asks av1enc for colors and the line with the bar, which the window can show.
        encoder.env("AV1_TRACER_TERMINAL", "1");
        encoder
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        let encoder = encoder
            .spawn()
            .map_err(|error| format!("{name} did not start: {error}"))?;
        let mut encoder = Running(encoder);
        let stderr = encoder.0.stderr.take().expect("it was asked for");
        let stdin = encoder.0.stdin.take().expect("it was asked for");

        control.update(|status| {
            status.phase = Phase::Encoding;
            status.done = 0.0;
            status.frames = 0;
            status.all_frames = found.frames;
            status.pass = number + 1;
            status.passes = job.passes.len();
            status.frame_rate = f64::from(found.fps.0) / f64::from(found.fps.1.max(1));
        });
        let (result, fed) = thread::scope(|scope| {
            scope.spawn(|| listen(stderr, control));
            let feed = || -> Result<bool, String> {
                // Closed at the end, so that the encoder finishes.
                let mut stdin = stdin;
                if stdin.write_all(head.as_bytes()).is_err() {
                    return Ok(false);
                }
                let (mut line, mut frame) = (Vec::new(), Vec::new());
                let mut count = 0;
                while y4m::read_frame(&mut video, &format, &mut line, &mut frame).map_err(text)? {
                    let pause = control.wait();
                    control.check()?;
                    if is_stopped.load(Ordering::Relaxed) {
                        return Err("The sound failed.".into());
                    }
                    if stdin
                        .write_all(&line)
                        .and_then(|()| stdin.write_all(&frame))
                        .is_err()
                    {
                        // It ended by itself, and has said why.
                        return Ok(false);
                    }
                    count += 1;
                    clock.tick(pause);
                    if let Some(speed) = clock.speed_if_due() {
                        let size =
                            fs::metadata(workshop.path(output)).map_or(0, |facts| facts.len());
                        let is_bt709 = found.color().guess(format.width, format.height).matrix != 6;
                        let (width, height, pixels) = format.thumbnail(&frame, 960, is_bt709);
                        control.show(Picture {
                            width,
                            height,
                            pixels,
                        });
                        control.update(|status| {
                            status.frames = count;
                            status.done = count as f64 / found.frames.max(1) as f64;
                            status.speed = speed;
                            status.bytes = size;
                            status.source_frame = source_frame(keep, (count - 1) / factor);
                            status.picture += 1;
                        });
                    }
                }
                Ok(true)
            };
            let feeder = scope.spawn(feed);
            // Reading and writing can take long, so look after both from here.
            let mut glance = Instant::now();
            let result = loop {
                if control.is_cancelled() || is_stopped.load(Ordering::Relaxed) {
                    let _ = encoder.0.kill();
                    let _ = worker.0.kill();
                }
                if let Some(result) = encoder.0.try_wait().map_err(text)? {
                    break result;
                }
                thread::sleep(GLANCE);
                if !control.is_paused() {
                    elapsed += glance.elapsed();
                }
                glance = Instant::now();
                control.update(|status| status.seconds = elapsed.as_secs_f64());
            };
            let fed = feeder
                .join()
                .unwrap_or_else(|_| Err("The program has a fault.".into()));
            Ok::<_, String>((result, fed))
        })?;
        control.check()?;
        let is_complete = fed?;
        if is_complete && !worker.wait()?.success() {
            return Err(errors.join().unwrap_or_default());
        }
        if !result.success() || !is_complete {
            let code = result
                .code()
                .map_or_else(String::new, |code| format!(" with code {code}"));
            return Err(format!("{name} stopped{code}. The output says why."));
        }
        all_fed += found.frames;
        let size = fs::metadata(workshop.path(output)).map_or(0, |facts| facts.len());
        control.update(|status| {
            status.frames = found.frames;
            status.done = 1.0;
            status.speed = all_fed as f64 / elapsed.as_secs_f64().max(0.001);
            status.bytes = size;
        });
        facts = Some(found);
    }
    let facts = facts.ok_or("There are no options for the encoder.")?;
    Ok((workshop.path(output), facts, fitted))
}

/// How many frames the script makes out of each one of the source.
fn factor(frames: usize, kept: usize) -> usize {
    match frames.checked_rem(kept) {
        Some(0) => (frames / kept).max(1),
        _ => 1,
    }
}

/// Which frame of the source becomes a frame of the video.
fn source_frame(keep: &[RangeInclusive<usize>], mut number: usize) -> usize {
    for frames in keep {
        let length = frames.end() - frames.start() + 1;
        if number < length {
            return frames.start() + number;
        }
        number -= length;
    }
    keep.last().map_or(number, |frames| *frames.end())
}

/// A command as people write it.
fn shown_command(name: &str, options: &[String]) -> String {
    let quoted = options
        .iter()
        .map(|option| match option.contains([' ', '(', ';']) {
            true => format!("\"{option}\""),
            false => option.clone(),
        });
    std::iter::once(name.to_owned())
        .chain(quoted)
        .collect::<Vec<_>>()
        .join(" ")
}

/// What encoded the video, and with which settings. MediaInfo shows these tags
/// as the writing library and the encoding settings.
fn encoder_tags(program: &Path, options: &[String], bits: u32) -> Vec<Tag> {
    let version = quiet(program).arg("--version").output();
    let version = version.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let version = version.unwrap_or_default();
    let version = version.trim().strip_prefix("av1enc").unwrap_or_default();
    let tag = |name: &str, value| Tag {
        name: name.into(),
        value,
    };
    vec![
        tag("ENCODER", format!("av1-tracer{version}")),
        tag("ENCODER_SETTINGS", av1_settings(options, bits)),
    ]
}

/// All settings of av1enc, also those that were left as they are.
fn av1_settings(options: &[String], bits: u32) -> String {
    let usual = av1_tracer::EncoderSettings::default();
    let value = |name: &str, usual: String| {
        // Like av1enc, this takes the last one, with a space or `=` before the value.
        let found = options.iter().enumerate().rev().find_map(|(at, option)| {
            match option.strip_prefix(name)?.strip_prefix('=') {
                Some(value) => Some(value),
                None if option == name => options.get(at + 1).map(String::as_str),
                None => None,
            }
        });
        found.map_or(usual, str::to_owned)
    };
    let bitrate = value("--bitrate", String::new());
    let rate = match bitrate.is_empty() {
        true => (
            "quantizer",
            value("--quantizer", usual.quantizer.to_string()),
        ),
        false => ("rc=2pass / bitrate", bitrate),
    };
    let settings = [
        rate,
        ("speed", value("--speed", usual.speed.to_string())),
        ("bits", bits.to_string()),
        ("screen", value("--screen", "auto".into())),
        ("grain", value("--grain", usual.film_grain.to_string())),
        ("key-distance", usual.key_distance.to_string()),
    ];
    let mut settings: Vec<(&str, String)> = settings.into();
    let zones = value("--zones", String::new());
    if !zones.is_empty() {
        settings.push(("zones", zones));
    }
    let settings = settings.iter();
    let settings: Vec<_> = settings
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    settings.join(" / ")
}

/// Passes on what the encoder says. A carriage return starts a line anew.
fn listen(output: impl Read, control: &Control) {
    let mut line = Vec::new();
    let mut has_returned = false;
    for byte in BufReader::new(output).bytes().map_while(Result::ok) {
        if has_returned && byte != b'\n' {
            let live = String::from_utf8_lossy(&line).trim_end().to_owned();
            if !live.is_empty() {
                control.write(|text| text.live = live);
            }
            line.clear();
        }
        has_returned = byte == b'\r';
        match byte {
            b'\r' => {}
            b'\n' => {
                control.write(|text| {
                    text.live.clear();
                    text.lines
                        .push(String::from_utf8_lossy(&line).trim_end().to_owned());
                });
                line.clear();
            }
            _ => line.push(byte),
        }
    }
    control.write(|text| {
        text.live.clear();
        if !line.is_empty() {
            text.lines
                .push(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
    });
}

/// Measures the speed.
struct Clock {
    start: Instant,
    paused: Duration,
    frames: usize,
    /// The number of frames at some times in the last seconds.
    recent: VecDeque<(f64, usize)>,
    shown: Option<Instant>,
}

impl Clock {
    fn new() -> Clock {
        Clock {
            start: Instant::now(),
            paused: Duration::ZERO,
            frames: 0,
            recent: VecDeque::new(),
            shown: None,
        }
    }

    fn seconds(&self) -> f64 {
        self.start
            .elapsed()
            .saturating_sub(self.paused)
            .as_secs_f64()
    }

    fn tick(&mut self, pause: Duration) {
        self.frames += 1;
        if pause > Duration::from_millis(50) {
            self.paused += pause;
        }
    }

    /// Frames per second, if it is time to show something new.
    fn speed_if_due(&mut self) -> Option<f64> {
        let is_due = self
            .shown
            .is_none_or(|shown| shown.elapsed() >= Duration::from_secs(1));
        if !is_due {
            return None;
        }
        self.shown = Some(Instant::now());
        let now = self.seconds();
        self.recent.push_back((now, self.frames));
        while self.recent.len() > 20 {
            self.recent.pop_front();
        }
        let &(time, frames) = self.recent.front()?;
        let span = now - time;
        Some(if span > 0.0 {
            (self.frames - frames) as f64 / span
        } else {
            0.0
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_chapter_files() {
        let file = "CHAPTER01=00:00:00.000\nCHAPTER01NAME=Opening\nCHAPTER02=00:01:02,500\n";
        let chapters = read_chapters(file).unwrap();
        assert_eq!(
            (chapters[0].start, chapters[0].name.as_str()),
            (0, "Opening")
        );
        assert_eq!(
            (chapters[1].start, chapters[1].name.as_str()),
            (62_500_000_000, "")
        );
        assert!(read_chapters("nothing").is_err());
    }

    #[test]
    fn describes_settings() {
        let options = ["--speed", "6", "--grain=50", "--speed", "3"].map(str::to_owned);
        assert_eq!(
            av1_settings(&options, 10),
            "quantizer=100 / speed=3 / bits=10 / screen=auto / grain=50 / key-distance=240"
        );
        let options = ["--pass", "2", "--bitrate", "1500"].map(str::to_owned);
        assert!(av1_settings(&options, 10).starts_with("rc=2pass / bitrate=1500 / speed=2 / "));
        let options = ["--zones", "0,99,q=60/200,299,b=1.5"].map(str::to_owned);
        assert!(av1_settings(&options, 10).ends_with(" / zones=0,99,q=60/200,299,b=1.5"));
    }

    #[test]
    fn tells_encoders_about_colors() {
        let colors = Colors {
            primaries: Some(9),
            transfer: Some(16),
            matrix: Some(9),
            chroma: Some(2),
            max_light: Some(1000),
            average_light: Some(400),
            ..Colors::default()
        };
        let facts = Facts {
            width: 1920,
            height: 1080,
            frames: 1,
            fps: (24, 1),
            colors,
        };
        let options = |encoder, given: &[String]| facts.options(encoder, given).join(" ");
        assert_eq!(
            options(Encoder::Av1, &["--transfer".into(), "hlg".into()]),
            "--primaries bt2020 --matrix bt2020nc --chroma topleft --max-cll 1000,400"
        );
        assert_eq!(
            options(Encoder::X264, &[]),
            "--colorprim bt2020 --transfer smpte2084 --colormatrix bt2020nc --cll 1000,400"
        );
    }

    #[test]
    fn hears_all_lines() {
        let control = Control::default();
        listen(&b"one\r\n1 %\r2 %\r\n\rlast"[..], &control);
        assert_eq!(control.text(0).lines, ["one", "2 %", "last"]);
        assert_eq!(control.text(5).lines, [""; 0]);
    }

    #[test]
    fn finds_frames_of_the_source() {
        let keep = [10..=19, 100..=104];
        assert_eq!(
            [0, 9, 10, 14, 30].map(|n| source_frame(&keep, n)),
            [10, 19, 100, 104, 104]
        );
        assert_eq!(source_frame(&[], 7), 7);
    }
}
