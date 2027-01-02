//! The window of TracerForge.

// Without this, Windows opens a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod queue;
mod release;

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use serde::{Deserialize, Serialize};
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tracerforge_shared::bars::{self, Bars};
use tracerforge_shared::job::Job;
use tracerforge_shared::preview::{Failure, Fields, Output, Preview, Screen};
use tracerforge_shared::tools::{Tools, quiet};
use tracerforge_shared::update::Places;
use tracerforge_shared::{program, update};

use crate::queue::{Plan, Queue, QueueState, WhenDone};
use crate::release::{Memo, Release, Source};

struct App {
    places: Places,
    /// What was found by itself.
    found: Mutex<Tools>,
    /// The places that the user chose.
    own: Mutex<Tools>,
    preview: Mutex<Option<Preview>>,
    queue: Arc<Queue>,
    /// The files that nobody wants to open any more.
    stopped: Mutex<HashSet<PathBuf>>,
    settings: PathBuf,
    /// Held while Cargo works, because it can only do one thing at a time.
    updating: Mutex<()>,
    /// The tracers that are being built again after an update of TracerForge.
    rebuilding: Mutex<BTreeMap<String, String>>,
    /// Where the updater keeps what it knows, and its downloads.
    memo: PathBuf,
    downloads: PathBuf,
    /// What was open before an update.
    session: PathBuf,
    /// Whether this is the first start after an update.
    is_updated: bool,
    release: Mutex<Option<Release>>,
    /// The downloaded installer.
    setup: Mutex<Option<PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl App {
    fn tools(&self) -> Tools {
        let found = lock(&self.found);
        let own = lock(&self.own);
        found.clone().with(&own)
    }

    /// Why the last tracers could not be built again after an update of TracerForge.
    fn rebuild_error(&self) -> PathBuf {
        self.places.work.join("rebuild-error.txt")
    }

    /// Asks the preview, and starts it before if necessary.
    fn ask<T>(
        &self,
        question: impl FnOnce(&mut Preview) -> Result<T, Failure>,
    ) -> Result<T, String> {
        let mut preview = lock(&self.preview);
        let text = |failure: Failure| failure.text().to_owned();
        let running = match &mut *preview {
            Some(running) => running,
            empty => empty.insert(Preview::start(&self.tools()).map_err(text)?),
        };
        let answer = question(running);
        if let Err(Failure::Process(_)) = answer {
            *preview = None;
        }
        answer.map_err(text)
    }
}

/// Runs something that takes a while without stopping the window.
async fn away<T: Send + 'static>(
    app: AppHandle,
    work: impl FnOnce(&App) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let work = move || work(&app.state::<App>());
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

/// The width and height, then the pixels.
fn picture(width: u32, height: u32, pixels: &[u8]) -> Response {
    let mut bytes = Vec::with_capacity(8 + pixels.len());
    bytes.extend(width.to_le_bytes());
    bytes.extend(height.to_le_bytes());
    bytes.extend(pixels);
    Response::new(bytes)
}

/// What is new about a file that is being opened.
#[derive(Clone, Serialize)]
struct Opening<T> {
    path: PathBuf,
    #[serde(flatten)]
    news: T,
}

#[tauri::command]
async fn open_file(app: AppHandle, path: PathBuf) -> Result<serde_json::Value, String> {
    let handle = app.clone();
    away(app, move |app| {
        lock(&app.stopped).remove(&path);
        program::describe(&app.tools(), &path, |news| {
            let path = path.clone();
            let is_wanted = !lock(&app.stopped).contains(&path);
            let _ = handle.emit("opening", Opening { path, news });
            is_wanted
        })
    })
    .await
}

/// Lets `open_file` fail.
#[tauri::command]
fn stop_opening(app: State<App>, path: PathBuf) {
    lock(&app.stopped).insert(path);
}

#[tauri::command]
async fn open_subtitles(app: AppHandle, path: String) -> Result<serde_json::Value, String> {
    away(app, move |app| {
        program::describe_subtitles(&app.tools(), Path::new(&path))
    })
    .await
}

#[tauri::command]
async fn open_sound(app: AppHandle, path: String) -> Result<serde_json::Value, String> {
    away(app, move |app| {
        program::describe_sound(&app.tools(), Path::new(&path))
    })
    .await
}

#[tauri::command]
async fn preview_open(app: AppHandle, script: String) -> Result<Vec<(u32, Output)>, String> {
    away(app, move |app| app.ask(|preview| preview.open(&script))).await
}

#[tauri::command]
async fn preview_frame(app: AppHandle, output: u32, number: usize) -> Result<Response, String> {
    let ask = move |app: &App| app.ask(|preview| preview.frame(output, number));
    let Screen {
        width,
        height,
        pixels,
    } = away(app, ask).await?;
    Ok(picture(width, height, &pixels))
}

/// What some frames of a video tell.
#[derive(Serialize)]
struct Findings {
    /// The black bars, unless all frames are dark.
    bars: Option<Bars>,
    fields: Fields,
}

/// How many places were looked at.
#[derive(Clone, Serialize)]
struct Checked {
    checked: usize,
    places: usize,
}

/// Looks for black bars and interlacing at some frames of a script, each with one
/// before and after it. It has its own process, so the preview does not wait for it.
#[tauri::command]
async fn examine(
    app: AppHandle,
    path: PathBuf,
    script: String,
    samples: Vec<usize>,
) -> Result<Findings, String> {
    let handle = app.clone();
    away(app, move |app| {
        /// Bars are the same all over a video, so some of the places do.
        const SCREENS: usize = 6;
        let text = |failure: Failure| failure.text().to_owned();
        let tell = |checked| {
            let places = samples.len();
            let news = Checked { checked, places };
            let path = path.clone();
            let _ = handle.emit("opening", Opening { path, news });
        };
        tell(0);
        let mut preview = Preview::start(&app.tools()).map_err(text)?;
        let outputs = preview.open(&script).map_err(text)?;
        let (output, _) = outputs.first().ok_or("The script has no output.")?;
        let (mut looks, mut screens) = (Vec::new(), Vec::new());
        for (place, &number) in samples.iter().enumerate() {
            looks.push(preview.look(*output, number).map_err(text)?);
            // Every part of the video has one.
            if (place + 1) * SCREENS / samples.len() > place * SCREENS / samples.len() {
                screens.push(preview.frame(*output, number).map_err(text)?);
            }
            tell(place + 1);
        }
        if samples.is_empty() {
            screens.push(preview.frame(*output, 0).map_err(text)?);
        }
        Ok(Findings {
            bars: bars::find(&screens),
            fields: preview.fields(&looks).map_err(text)?,
        })
    })
    .await
}

#[tauri::command]
fn exists(path: PathBuf) -> bool {
    path.exists()
}

/// Puts the files of each folder in its place.
#[tauri::command]
async fn files_in(app: AppHandle, paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    away(app, move |_| list_files(paths)).await
}

fn list_files(paths: Vec<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for path in paths {
        if !path.is_dir() {
            files.push(path);
            continue;
        }
        let text = |error: std::io::Error| format!("{}: {error}", path.display());
        for entry in fs::read_dir(&path).map_err(text)? {
            let file = entry.map_err(text)?.path();
            let name = file.file_name().unwrap_or_default();
            if file.is_file() && !name.to_string_lossy().starts_with('.') {
                files.push(file);
            }
        }
    }
    Ok(files)
}

#[tauri::command]
fn size_of_file(path: PathBuf) -> Option<u64> {
    std::fs::metadata(path).ok().map(|facts| facts.len())
}

#[tauri::command]
fn queue_add(
    app: State<App>,
    job: Job,
    about: serde_json::Value,
    replaces: Option<u64>,
) -> Result<u64, String> {
    app.queue.add(job, about, app.tools(), replaces)
}

/// Brings back the jobs of the last time, and what the window knows about them.
/// The programs have to be chosen before.
#[tauri::command]
fn queue_load(app: State<App>) -> Vec<(u64, serde_json::Value)> {
    app.queue.load(&app.tools());
    app.queue.abouts()
}

#[tauri::command]
fn queue_run(app: State<App>, is_running: bool) {
    app.queue.run(is_running);
}

/// Whether the window is going to add more jobs by itself.
#[tauri::command]
fn queue_expect(app: State<App>, expects_more: bool) {
    app.queue.expect(expects_more);
}

#[tauri::command]
fn queue_remove(app: State<App>, ids: Vec<u64>) {
    app.queue.remove(&ids);
}

#[tauri::command]
fn queue_restore(app: State<App>) {
    app.queue.restore();
}

#[tauri::command]
fn queue_order(app: State<App>, ids: Vec<u64>) {
    app.queue.order(&ids);
}

#[tauri::command]
fn queue_switch(app: State<App>, ids: Vec<u64>, is_on: bool) {
    app.queue.switch(&ids, is_on);
}

#[tauri::command]
fn queue_again(app: State<App>, ids: Vec<u64>) {
    app.queue.again(&ids);
}

#[tauri::command]
fn queue_stop(app: State<App>, id: u64, waits_again: bool) {
    app.queue.cancel(id, waits_again);
}

#[tauri::command]
fn queue_plan(app: State<App>, plan: Plan) {
    app.queue.plan(plan);
}

/// Does not do what was planned for the end of the jobs.
#[tauri::command]
fn queue_stay(app: State<App>) {
    app.queue.stay();
}

/// Turns the computer off, or lets it sleep.
#[tauri::command]
async fn rest_computer(app: AppHandle, how: WhenDone) -> Result<(), String> {
    away(app, move |app| {
        app.queue.stay();
        #[cfg(windows)]
        let (program, arguments): (_, &[&str]) = match how {
            WhenDone::Shutdown => ("shutdown", &["/s", "/t", "0"]),
            WhenDone::Hibernate => ("shutdown", &["/h"]),
            WhenDone::Sleep => (
                "powershell",
                &[
                    "-NoProfile",
                    "-Command",
                    "Add-Type -AssemblyName System.Windows.Forms; \
                     if (-not [Windows.Forms.Application]::SetSuspendState('Suspend', $false, $false)) { exit 1 }",
                ],
            ),
            WhenDone::Nothing | WhenDone::Close => return Ok(()),
        };
        #[cfg(not(windows))]
        let (program, arguments): (_, &[&str]) = match how {
            WhenDone::Shutdown => ("systemctl", &["poweroff"]),
            WhenDone::Hibernate => ("systemctl", &["hibernate"]),
            WhenDone::Sleep => ("systemctl", &["suspend"]),
            WhenDone::Nothing | WhenDone::Close => return Ok(()),
        };
        let output = quiet(Path::new(program)).args(arguments).output();
        let output = output.map_err(|error| format!("{program}: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&output.stderr);
        Err(format!("The computer did not do it. {}", said.trim()))
    })
    .await
}

/// Opens the folder of a file, with the file selected where that is possible.
#[tauri::command]
fn show_in_folder(path: PathBuf) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // It has its own way to read quotes.
        let mut explorer = quiet(Path::new("explorer"));
        explorer.raw_arg(format!("/select,\"{}\"", path.display()));
        explorer.spawn().map_err(|error| error.to_string())?;
    }
    #[cfg(not(windows))]
    opener::open(path.parent().unwrap_or(&path)).map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
fn queue_state(app: State<App>) -> QueueState {
    app.queue.state()
}

/// The lines of the output from a number on, and the one that still changes.
#[tauri::command]
fn job_text(app: State<App>, id: u64, from: usize) -> (Vec<String>, String) {
    let text = app
        .queue
        .control(id)
        .map(|control| control.text(from))
        .unwrap_or_default();
    (text.lines, text.live)
}

#[tauri::command]
async fn job_picture(app: AppHandle, id: u64) -> Result<Response, String> {
    away(app, move |app| {
        let shown = app
            .queue
            .control(id)
            .map(|control| control.picture())
            .unwrap_or_default();
        Ok(picture(shown.width, shown.height, &shown.pixels))
    })
    .await
}

/// The programs in use, and those that the user chose.
#[tauri::command]
fn programs(app: State<App>) -> (Tools, Tools) {
    let own = lock(&app.own).clone();
    (app.tools(), own)
}

#[tauri::command]
fn set_programs(app: State<App>, own: Tools) {
    *lock(&app.own) = own;
    // The next one starts with the new places.
    *lock(&app.preview) = None;
}

/// What the window shows about the tracers.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Tracers {
    /// Whether their code is there.
    can_update: bool,
    /// The name of each, and the branch, commit or folder that it comes from.
    sources: Vec<(String, String)>,
    /// The versions in use.
    versions: BTreeMap<String, String>,
    /// After an update of TracerForge: the versions that are being built again for it.
    rebuilding: BTreeMap<String, String>,
    /// Why that did not work.
    rebuild_error: String,
}

fn describe_tracers(app: &App) -> Result<Tracers, String> {
    let versions = program::versions(&app.tools())?;
    let sources = update::sources(&app.places.work.join("source"));
    Ok(Tracers {
        can_update: sources.is_ok(),
        sources: sources.unwrap_or_else(|_| {
            let names = versions.keys().cloned();
            names.map(|name| (name, String::new())).collect()
        }),
        versions,
        rebuilding: lock(&app.rebuilding).clone(),
        rebuild_error: fs::read_to_string(app.rebuild_error()).unwrap_or_default(),
    })
}

/// Uses new tracers from now on. A job that runs goes on with those that it started with.
fn switch(app: &App, new: &Tools) {
    let old = {
        let mut found = lock(&app.found);
        let changed = found.clone().with(new);
        std::mem::replace(&mut *found, changed)
    };
    app.queue.replace(&old, new);
    *lock(&app.preview) = None;
}

/// After an update of TracerForge: builds the tracers again that were newer than its own.
fn rebuild_tracers(handle: &AppHandle) {
    let app = handle.state::<App>();
    let _turn = lock(&app.updating);
    let _ = fs::remove_file(app.rebuild_error());
    let commits = update::own_commits(&app.places.home).unwrap_or_default();
    let carried = update::carried(&app.places, &commits, release::is_ahead);
    if !carried.is_empty() {
        let versions = carried
            .iter()
            .map(|tracer| (tracer.name.clone(), tracer.version.clone()));
        *lock(&app.rebuilding) = versions.collect();
        let _ = handle.emit("tracers", ());
        let result = update::rebuild(&app.places, &carried);
        lock(&app.rebuilding).clear();
        match result {
            Ok(new) => switch(&app, &new),
            Err(error) => {
                let _ = fs::write(app.rebuild_error(), &error);
                if update::is_temporary(&error) {
                    // The old build stays, so the next start tries again.
                    let _ = handle.emit("tracers", ());
                    return;
                }
            }
        }
        let _ = handle.emit("tracers", ());
    }
    update::clean(&app.places);
}

#[tauri::command]
async fn tracers(app: AppHandle) -> Result<Tracers, String> {
    away(app, describe_tracers).await
}

/// The versions that an update would get.
#[tauri::command]
async fn check_tracers(
    app: AppHandle,
    sources: BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    away(app, move |app| {
        let _turn = lock(&app.updating);
        update::check(&app.places, &sources)
    })
    .await
}

/// Builds the newest tracers and uses them from now on. A job that runs goes on
/// with those that it started with.
#[tauri::command]
async fn update_tracers(
    app: AppHandle,
    sources: BTreeMap<String, String>,
) -> Result<Tracers, String> {
    away(app, move |app| {
        let _turn = lock(&app.updating);
        let new = update::update(&app.places, &sources)?;
        let _ = fs::remove_file(app.rebuild_error());
        switch(app, &new);
        describe_tracers(app)
    })
    .await
}

fn write_json(path: &Path, value: &impl Serialize) -> Result<(), String> {
    let text = |error: std::io::Error| format!("{}: {error}", path.display());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(text)?;
    }
    // A crash in the middle must not leave half a file.
    let new = path.with_extension("new");
    let json = serde_json::to_vec_pretty(value).map_err(|error| error.to_string())?;
    fs::write(&new, json).map_err(text)?;
    fs::rename(&new, path).map_err(text)
}

#[tauri::command]
fn load_settings(app: State<App>) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(&app.settings).ok()?).ok()
}

#[tauri::command]
fn save_settings(app: State<App>, settings: serde_json::Value) -> Result<(), String> {
    write_json(&app.settings, &settings)
}

/// What the window shows about this version.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct About {
    version: &'static str,
    /// Without the public half of the signing key, there are no updates.
    can_look: bool,
    is_installed: bool,
    is_updated: bool,
    /// Whether an update was found before, but not installed.
    is_known: bool,
    notes: Vec<String>,
    memo: Memo,
}

#[tauri::command]
fn about(app: State<App>) -> About {
    let memo = Memo::load(&app.memo);
    About {
        version: release::VERSION,
        can_look: Source::new().is_some(),
        is_installed: release::is_installed(),
        is_updated: app.is_updated,
        is_known: release::is_newer(&memo.found, release::VERSION) && memo.found != memo.skipped,
        notes: release::own_notes(),
        memo,
    }
}

#[tauri::command]
fn save_memo(app: State<App>, memo: Memo) -> Result<(), String> {
    write_json(&app.memo, &memo)
}

/// What the window shows about an update.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct News {
    version: String,
    date: String,
    notes: Vec<String>,
    size: u64,
    /// The tracers in use that are newer than those in the update, or from an own source.
    newer_tracers: Vec<String>,
}

fn source() -> Result<Source, String> {
    Source::new().ok_or_else(|| "This copy cannot look for updates.".to_owned())
}

/// The newest release, if it is newer than this program.
#[tauri::command]
async fn look_for_update(app: AppHandle) -> Result<Option<News>, String> {
    away(app, |app| {
        let release = source()?.newest()?;
        if !release::is_newer(&release.version, release::VERSION) {
            return Ok(None);
        }
        let carried = update::carried(&app.places, &release.tracers, release::is_ahead);
        let news = News {
            version: release.version.clone(),
            date: release.date.clone(),
            notes: release.notes.clone(),
            size: release.windows.size,
            newer_tracers: carried.into_iter().map(|tracer| tracer.name).collect(),
        };
        *lock(&app.release) = Some(release);
        Ok(Some(news))
    })
    .await
}

fn asset(app: &App) -> Result<release::Asset, String> {
    let release = lock(&app.release);
    let release = release.as_ref().ok_or("There is no update.")?;
    Ok(release.windows.clone())
}

#[tauri::command]
async fn download_update(app: AppHandle) -> Result<(), String> {
    let handle = app.clone();
    away(app, move |app| {
        let shown = AtomicU64::new(0);
        let path = source()?.download(&asset(app)?, &app.downloads, |done| {
            // Each percent once, or the window has too much to do.
            let percent = (done * 100.0) as u64;
            if shown.swap(percent, Ordering::Relaxed) != percent {
                let _ = handle.emit("update", done);
            }
        })?;
        *lock(&app.setup) = Some(path);
        Ok(())
    })
    .await
}

/// What comes back after an update.
#[derive(Serialize, Deserialize)]
struct Session {
    /// What the window wants to remember.
    window: serde_json::Value,
    /// Version 0.1.2 and older put the jobs that wait here, with their numbers. Now
    /// the queue keeps them.
    #[serde(default, skip_serializing)]
    jobs: Vec<(u64, Job)>,
}

/// Starts the installer and ends the program. With a session, it opens again.
#[tauri::command]
async fn install_update(app: AppHandle, session: Option<serde_json::Value>) -> Result<(), String> {
    let handle = app.clone();
    away(app, move |app| {
        let path = lock(&app.setup)
            .clone()
            .ok_or("The update is not here yet.")?;
        let opens_again = session.is_some();
        if let Some(window) = session {
            // Then a job cannot start any more, and be in the middle when the program ends.
            if !app.queue.rest() {
                return Err("A job is still running.".into());
            }
            let jobs = Vec::new();
            write_json(&app.session, &Session { window, jobs })?;
        }
        if let Err(error) = release::install(&path, &asset(app)?, opens_again) {
            let _ = fs::remove_file(&app.session);
            return Err(error);
        }
        Ok(())
    })
    .await?;
    if let Some(window) = handle.get_webview_window("main") {
        window.destroy().map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// What was open before an update, once.
#[tauri::command]
fn take_session(app: State<App>) -> Option<serde_json::Value> {
    let text = fs::read(&app.session).ok()?;
    let _ = fs::remove_file(&app.session);
    let Session { window, jobs } = serde_json::from_slice(&text).ok()?;
    let sources: Vec<(u64, serde_json::Value)> =
        serde_json::from_value(window["jobSources"].clone()).unwrap_or_default();
    for (old, job) in jobs {
        let source = sources.iter().find(|(id, _)| *id == old);
        let about = source.map(|(_, about)| about.clone()).unwrap_or_default();
        let _ = app.queue.add(job, about, app.tools(), None);
    }
    Some(window)
}

#[tauri::command]
fn open_release_page() -> Result<(), String> {
    opener::open_browser(release::PAGE).map_err(|error| error.to_string())
}

/// The files and folders that the program was started with.
#[tauri::command]
fn first_files() -> Vec<String> {
    let files = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.exists());
    files
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// The folder of the program, or for work on it the one given.
fn program_folder() -> PathBuf {
    if let Some(home) = env::var_os("TRACERFORGE_HOME") {
        return home.into();
    }
    let program = env::current_exe().unwrap_or_default();
    program.parent().unwrap_or(Path::new(".")).to_owned()
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let config = app.path().app_config_dir()?;
            let data = app.path().local_data_dir()?.join("TracerForge");
            let program = program_folder();
            let home = release::parts(&program);
            let places = match release::is_installed() {
                true => Places {
                    home,
                    work: data.join("tracers"),
                },
                false => Places::in_one(home),
            };
            if let Err(error) = update::prepare(&places) {
                eprintln!("TracerForge: {error}");
            }
            let is_outdated = update::is_outdated(&places);
            let mut found = Tools::find(&places.home);
            if let Some(build) = update::newest(&places) {
                found = found.with(&build);
            }
            let memo = data.join("updates.json");
            let mut known = Memo::load(&memo);
            let is_updated =
                !known.seen.is_empty() && release::is_newer(release::VERSION, &known.seen);
            if known.seen != release::VERSION {
                known.seen = release::VERSION.into();
                let _ = write_json(&memo, &known);
            }
            app.manage(App {
                places,
                found: Mutex::new(found),
                own: Mutex::default(),
                preview: Mutex::default(),
                queue: Queue::start(config.join("jobs.json"), program::run),
                settings: config.join("settings.json"),
                updating: Mutex::default(),
                rebuilding: Mutex::default(),
                memo,
                downloads: data.join("updates"),
                session: config.join("session.json"),
                is_updated,
                release: Mutex::default(),
                stopped: Mutex::default(),
                setup: Mutex::default(),
            });
            let handle = app.handle().clone();
            thread::spawn(move || {
                if is_outdated {
                    rebuild_tracers(&handle);
                } else {
                    update::clean(&handle.state::<App>().places);
                }
                release::clean_replaced(&program);
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                let app = window.state::<App>();
                app.queue.stop();
                // The encoder has to end, and its temporary files have to go.
                let start = Instant::now();
                while app.queue.is_busy() && start.elapsed() < Duration::from_secs(5) {
                    thread::sleep(Duration::from_millis(20));
                }
                *lock(&app.preview) = None;
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_file,
            stop_opening,
            open_subtitles,
            open_sound,
            preview_open,
            preview_frame,
            examine,
            exists,
            files_in,
            size_of_file,
            queue_add,
            queue_load,
            queue_run,
            queue_expect,
            queue_remove,
            queue_restore,
            queue_order,
            queue_switch,
            queue_again,
            queue_stop,
            queue_plan,
            queue_stay,
            rest_computer,
            show_in_folder,
            queue_state,
            job_text,
            job_picture,
            programs,
            set_programs,
            tracers,
            check_tracers,
            update_tracers,
            load_settings,
            save_settings,
            about,
            save_memo,
            look_for_update,
            download_update,
            install_update,
            take_session,
            open_release_page,
            first_files
        ])
        .run(tauri::generate_context!());
    if let Err(error) = app {
        eprintln!("TracerForge: {error}");
    }
}
