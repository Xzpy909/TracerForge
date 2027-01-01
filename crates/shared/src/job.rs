//! What a job is, and what it says while it runs.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

/// Everything there is to know about a job.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Job {
    pub source: PathBuf,
    pub target: PathBuf,
    /// Whether to replace a file with the name of the target.
    #[serde(default)]
    pub overwrite: bool,
    /// The VapourSynth script, with the cuts.
    pub script: String,
    /// The first and the last frame of each part to keep. All, if it is empty.
    #[serde(default)]
    pub keep: Vec<(usize, usize)>,
    pub encoder: Encoder,
    /// The options for each time that the encoder runs.
    pub passes: Vec<Vec<String>>,
    pub tracks: Vec<TrackJob>,
    pub container: ContainerJob,
    #[serde(default)]
    pub hdr: HdrJob,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Encoder {
    Av1,
    X264,
    X265,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackJob {
    /// Its place in the source, or in its own file.
    pub index: usize,
    /// The file that it is from, if it is not from the source.
    #[serde(default)]
    pub file: Option<PathBuf>,
    /// Whether that file has sound and not subtitles.
    #[serde(default)]
    pub is_sound: bool,
    pub action: Action,
    /// Kilobits per second, for Opus.
    #[serde(default)]
    pub kbps: u32,
    pub name: Option<String>,
    pub language: Option<String>,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub is_forced: bool,
    /// In milliseconds.
    #[serde(default)]
    pub delay: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Copy,
    Opus,
    Flac,
    /// Turns the text of subtitles into ASS.
    Ass,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ContainerJob {
    pub is_mp4: bool,
    pub title: Option<String>,
    pub video_name: Option<String>,
    pub video_language: Option<String>,
    pub chapters: Chapters,
    pub tags: Vec<(String, String)>,
    /// Whether to copy dates, the place, the device and other tags of the source.
    pub keeps_origin: bool,
    /// Which attachments of the source to keep, by their place.
    pub kept_attachments: Vec<usize>,
    pub added_attachments: Vec<PathBuf>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Chapters {
    #[default]
    Source,
    File(PathBuf),
    None,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    #[default]
    Waiting,
    /// Looks through the source.
    Reading,
    Encoding,
    /// Writes the finished file.
    Writing,
    Done,
    Failed,
    Cancelled,
}

/// How far a job is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub phase: Phase,
    /// The part of the phase that is done, from 0 to 1.
    pub done: f64,
    pub frames: usize,
    pub all_frames: usize,
    pub pass: usize,
    pub passes: usize,
    /// Frames per second of the video, and how many are encoded in a second.
    pub frame_rate: f64,
    pub speed: f64,
    /// Without pauses.
    pub seconds: f64,
    /// The size of the video so far, then that of the finished file.
    pub bytes: u64,
    /// The frame of the source that the encoder gets.
    pub source_frame: usize,
    /// Goes up with each new picture.
    pub picture: u64,
    pub error: Option<String>,
}

/// Something to look at while a job runs.
#[derive(Debug, Clone, Default)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    /// Red, green, blue and an unused byte for each pixel.
    pub pixels: Vec<u8>,
}

/// What a job says about itself, and what it is told.
#[derive(Default)]
pub struct Control {
    status: Mutex<Status>,
    text: Mutex<Text>,
    picture: Mutex<Arc<Picture>>,
    is_cancelled: AtomicBool,
    is_paused: AtomicBool,
}

/// The output of the encoder, and what TracerForge adds.
#[derive(Debug, Clone, Default)]
pub struct Text {
    pub lines: Vec<String>,
    /// A line that is replaced again and again.
    pub live: String,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Control {
    pub fn status(&self) -> Status {
        lock(&self.status).clone()
    }

    /// The lines from a number on, and the live one.
    pub fn text(&self, from: usize) -> Text {
        let text = lock(&self.text);
        Text {
            lines: text.lines.get(from..).unwrap_or_default().to_vec(),
            live: text.live.clone(),
        }
    }

    pub fn picture(&self) -> Arc<Picture> {
        lock(&self.picture).clone()
    }

    pub fn cancel(&self) {
        self.is_cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.is_cancelled.load(Ordering::Relaxed)
    }

    pub fn pause(&self, is_paused: bool) {
        self.is_paused.store(is_paused, Ordering::Relaxed);
    }

    pub fn show(&self, picture: Picture) {
        *lock(&self.picture) = Arc::new(picture);
    }

    pub fn is_paused(&self) -> bool {
        self.is_paused.load(Ordering::Relaxed)
    }

    /// Changes the text.
    pub fn write(&self, change: impl FnOnce(&mut Text)) {
        change(&mut lock(&self.text));
    }

    pub fn update(&self, change: impl FnOnce(&mut Status)) {
        change(&mut lock(&self.status));
    }

    pub fn say(&self, line: impl Into<String>) {
        self.write(|text| text.lines.push(line.into()));
    }

    /// Waits during a pause, and returns how long it was.
    pub fn wait(&self) -> Duration {
        let start = Instant::now();
        while self.is_paused() && !self.is_cancelled() {
            thread::sleep(Duration::from_millis(100));
        }
        start.elapsed()
    }

    pub fn check(&self) -> Result<(), String> {
        match self.is_cancelled() {
            true => Err("cancelled".into()),
            false => Ok(()),
        }
    }
}

/// Which HDR metadata to carry over.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HdrJob {
    pub dolby_vision: bool,
    pub hdr10_plus: bool,
    /// What the script cuts off at the left, top, right and bottom before it
    /// changes the size.
    pub crop: [u32; 4],
}
