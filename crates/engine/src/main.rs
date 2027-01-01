//! The program with the tracers. `tracerforge_shared::program` says how it talks.

use std::io::{self, BufRead, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use std::{env, process, thread};

use tracerforge_engine::{file, job, subtitles};
use tracerforge_shared::job::{Control, Status};
use tracerforge_shared::program::{GLANCE, News, Order, Reading};

fn main() {
    let arguments: Vec<_> = env::args_os().skip(1).collect();
    let words: Vec<_> = arguments
        .iter()
        .map(|word| word.to_str().unwrap_or(""))
        .collect();
    let result = match words[..] {
        ["versions"] => writeln!(io::stdout(), "{}", env!("TRACERS")),
        ["describe", _] => describe(Path::new(&arguments[1])),
        ["subtitles", _] => print_tracks(subtitles::describe(Path::new(&arguments[1]))),
        ["sound", _] => print_tracks(file::describe_sound(Path::new(&arguments[1]))),
        ["run"] => run(),
        _ => {
            eprintln!("tracers versions | describe FILE | subtitles FILE | sound FILE | run");
            process::exit(2);
        }
    };
    // Usually the window is gone, and nobody listens.
    if let Err(error) = result {
        eprintln!("{error}");
        process::exit(1);
    }
}

fn print(reading: &Reading) -> io::Result<()> {
    let line = serde_json::to_string(reading)?;
    writeln!(io::stdout(), "{line}")
}

fn print_tracks(tracks: Result<Vec<file::TrackInfo>, String>) -> io::Result<()> {
    print(&match tracks {
        Ok(tracks) => Reading::File(serde_json::to_value(tracks)?),
        Err(error) => Reading::Error(error),
    })
}

fn describe(path: &Path) -> io::Result<()> {
    let mut shown = Instant::now();
    let file = file::describe(path, |news| {
        // The search for frames has more to tell than anyone can read.
        if news.read.is_some() {
            if shown.elapsed() < Duration::from_millis(100) {
                return;
            }
            shown = Instant::now();
        }
        let _ = print(&Reading::News(news));
    });
    print(&match file {
        Ok(file) => Reading::File(serde_json::to_value(file)?),
        Err(error) => Reading::Error(error),
    })
}

fn run() -> io::Result<()> {
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    let Order { job, tools } = serde_json::from_str(&line)?;
    let control = Arc::new(Control::default());
    let told = control.clone();
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            match line.as_str() {
                "pause" => told.pause(true),
                "resume" => told.pause(false),
                _ => break,
            }
        }
        told.cancel();
    });
    thread::scope(|scope| {
        let work = scope.spawn(|| job::run(&job, &tools, &control));
        let result = report(&control, || work.is_finished());
        if result.is_err() {
            control.cancel();
        }
        result
    })
}

/// Prints what is new until the job is over.
fn report(control: &Control, is_over: impl Fn() -> bool) -> io::Result<()> {
    let mut output = io::stdout().lock();
    let mut known = Status::default();
    let (mut lines, mut live) = (0, String::new());
    loop {
        // Asked first, so that the last news are complete.
        let is_last = is_over();
        let status = control.status();
        let text = control.text(lines);
        let picture = (status.picture != known.picture).then(|| control.picture());
        let is_new = status != known || !text.lines.is_empty() || text.live != live;
        if is_new {
            lines += text.lines.len();
            live.clone_from(&text.live);
            let news = News {
                status: (status != known).then(|| status.clone()),
                lines: text.lines,
                live: text.live,
                picture: picture
                    .as_ref()
                    .map(|picture| (picture.width, picture.height)),
            };
            writeln!(output, "{}", serde_json::to_string(&news)?)?;
            if let Some(picture) = picture {
                output.write_all(&picture.pixels)?;
            }
            output.flush()?;
            known = status;
        }
        if is_last {
            return Ok(());
        }
        thread::sleep(GLANCE);
    }
}
