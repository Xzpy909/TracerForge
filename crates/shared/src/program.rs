//! Talks with the program that has the tracers in it, `tracers`.
//!
//! - `tracers versions` prints a JSON object with the version of each tracer.
//! - `tracers describe FILE` prints lines with [`Reading`]. The last one has the
//!   description or the error.
//! - `tracers subtitles FILE` does the same for the tracks of a file with
//!   subtitles, and `tracers sound FILE` for the sound in a file.
//! - `tracers run` reads a line with an [`Order`], then lines with `pause`, `resume`
//!   and `cancel`. If its input ends, it cancels too. It prints lines with [`News`],
//!   and the pixels of a picture right after the line that announces it.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::job::{Control, Job, Phase, Picture, Status};
use crate::opening;
use crate::tools::{Tools, quiet};

/// How often both sides look for something new.
pub const GLANCE: Duration = Duration::from_millis(50);

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reading {
    News(opening::News),
    File(Value),
    Error(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Order {
    pub job: Job,
    pub tools: Tools,
}

/// What changed since the last time.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct News {
    pub status: Option<Status>,
    /// New lines of the output, and the one that still changes.
    pub lines: Vec<String>,
    pub live: String,
    /// The width and height. Four bytes for each pixel follow.
    pub picture: Option<(u32, u32)>,
}

/// Ends the program if nobody needs it any more.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

fn start(tools: &Tools, arguments: &[&str], input: Stdio) -> Result<Running, String> {
    if tools.tracers.as_os_str().is_empty() {
        return Err("The program with the tracers was not found.".into());
    }
    let mut command = quiet(&tools.tracers);
    command.args(arguments).stdin(input);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = command.spawn();
    let child = child.map_err(|error| format!("{}: {error}", tools.tracers.display()))?;
    Ok(Running(child))
}

/// Collects what the program says when it crashes.
fn complaints(running: &mut Running) -> thread::JoinHandle<String> {
    let mut errors = running.0.stderr.take().expect("it was asked for");
    thread::spawn(move || {
        let mut text = Vec::new();
        let _ = errors.read_to_end(&mut text);
        String::from_utf8_lossy(&text).trim().to_owned()
    })
}

fn crash(complaints: thread::JoinHandle<String>) -> String {
    let said = complaints.join().unwrap_or_default();
    format!("The tracers stopped. {said}").trim().to_owned()
}

/// The version of each tracer in the program.
pub fn versions(tools: &Tools) -> Result<BTreeMap<String, String>, String> {
    let mut running = start(tools, &["versions"], Stdio::null())?;
    let complaints = complaints(&mut running);
    let output = running.0.stdout.take().expect("it was asked for");
    serde_json::from_reader(output).map_err(|_| crash(complaints))
}

/// Describes a file for the window. `hear` gets what happens, and tells whether to
/// go on.
pub fn describe(
    tools: &Tools,
    path: &Path,
    hear: impl FnMut(opening::News) -> bool,
) -> Result<Value, String> {
    ask(tools, "describe", path, hear)
}

/// Describes the tracks of a file with subtitles.
pub fn describe_subtitles(tools: &Tools, path: &Path) -> Result<Value, String> {
    ask(tools, "subtitles", path, |_| true)
}

/// Describes the sound in a file.
pub fn describe_sound(tools: &Tools, path: &Path) -> Result<Value, String> {
    ask(tools, "sound", path, |_| true)
}

fn ask(
    tools: &Tools,
    what: &str,
    path: &Path,
    mut hear: impl FnMut(opening::News) -> bool,
) -> Result<Value, String> {
    let path = path.to_str().ok_or("The name of the file is not text.")?;
    let mut running = start(tools, &[what, path], Stdio::null())?;
    let complaints = complaints(&mut running);
    let output = running.0.stdout.take().expect("it was asked for");
    for line in BufReader::new(output).lines() {
        match serde_json::from_str(&line.map_err(text)?).map_err(text)? {
            Reading::News(news) => {
                if !hear(news) {
                    // The program ends with `running`.
                    return Err("Cancelled.".into());
                }
            }
            Reading::File(file) => return Ok(file),
            Reading::Error(error) => return Err(error),
        }
    }
    Err(crash(complaints))
}

/// Runs a job to its end. What happens is in `control`.
pub fn run(job: &Job, tools: &Tools, control: &Control) {
    control.update(|status| status.phase = Phase::Reading);
    if let Err(error) = follow(job, tools, control) {
        control.update(|status| {
            status.phase = match control.is_cancelled() {
                true => Phase::Cancelled,
                false => Phase::Failed,
            };
            status.error = Some(error.clone());
        });
        control.say("");
        control.say(error);
    }
}

fn follow(job: &Job, tools: &Tools, control: &Control) -> Result<(), String> {
    let mut running = start(tools, &["run"], Stdio::piped())?;
    let complaints = complaints(&mut running);
    let mut input = running.0.stdin.take().expect("it was asked for");
    let mut output = BufReader::new(running.0.stdout.take().expect("it was asked for"));
    let order = Order {
        job: job.clone(),
        tools: tools.clone(),
    };
    let order = serde_json::to_string(&order).map_err(text)?;
    // If it is gone already, the end of its output shows that.
    let _ = writeln!(input, "{order}");
    let is_over = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| pass_on(control, input, &is_over));
        let result = listen(&mut output, control);
        is_over.store(true, Ordering::Relaxed);
        result
    })?;
    // It ends by itself, but not with a crash.
    let ended = running.0.wait().map_err(text)?;
    let phase = control.status().phase;
    match matches!(phase, Phase::Done | Phase::Failed | Phase::Cancelled) {
        true => Ok(()),
        false if ended.success() => Err("The tracers stopped too early.".into()),
        false => Err(crash(complaints)),
    }
}

/// Tells the program when the user pauses or cancels.
fn pass_on(control: &Control, mut input: ChildStdin, is_over: &AtomicBool) {
    let mut was_paused = false;
    while !is_over.load(Ordering::Relaxed) {
        if control.is_cancelled() {
            let _ = writeln!(input, "cancel");
            return;
        }
        let is_paused = control.is_paused();
        if is_paused != was_paused {
            let _ = writeln!(input, "{}", if is_paused { "pause" } else { "resume" });
            was_paused = is_paused;
        }
        thread::sleep(GLANCE);
    }
}

fn listen(output: &mut impl BufRead, control: &Control) -> Result<(), String> {
    let mut line = String::new();
    loop {
        line.clear();
        if output.read_line(&mut line).map_err(text)? == 0 {
            return Ok(());
        }
        let news: News = serde_json::from_str(&line).map_err(text)?;
        if let Some((width, height)) = news.picture {
            let mut pixels = vec![0; width as usize * height as usize * 4];
            output.read_exact(&mut pixels).map_err(text)?;
            control.show(Picture {
                width,
                height,
                pixels,
            });
        }
        control.write(|text| {
            text.lines.extend(news.lines);
            text.live = news.live;
        });
        if let Some(new) = news.status {
            control.update(|status| *status = new);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hears_news() {
        let mut output = Vec::new();
        let mut put = |news: &News, pixels: &[u8]| {
            writeln!(output, "{}", serde_json::to_string(news).unwrap()).unwrap();
            output.extend(pixels);
        };
        let status = Status {
            phase: Phase::Encoding,
            picture: 1,
            ..Status::default()
        };
        let first = News {
            status: Some(status.clone()),
            lines: vec!["one".into(), "two".into()],
            live: "3 %".into(),
            picture: Some((1, 2)),
        };
        // A line break among the pixels must not count.
        put(&first, b"\n\n\n\n1234");
        put(&News::default(), b"");
        let control = Control::default();
        listen(&mut output.as_slice(), &control).unwrap();
        assert_eq!(control.status(), status);
        assert_eq!(control.text(0).lines, ["one", "two"]);
        assert_eq!(control.text(0).live, "");
        assert_eq!(control.picture().pixels, b"\n\n\n\n1234");
        assert!(listen(&mut &b"{\"picture\":[9,9]}\n123"[..], &control).is_err());
    }

    #[test]
    fn says_what_is_missing() {
        let job = serde_json::json!({
            "source": "a", "target": "b", "script": "", "encoder": "av1",
            "passes": [], "tracks": [], "container": {}
        });
        let control = Control::default();
        run(
            &serde_json::from_value(job).unwrap(),
            &Tools::default(),
            &control,
        );
        assert_eq!(control.status().phase, Phase::Failed);
        assert!(control.status().error.unwrap().contains("not found"));
    }
}
