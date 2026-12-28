//! The window of TracerForge.

// Without this, Windows opens a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod queue;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use std::{env, fs, thread};

use serde::Serialize;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tracerforge_shared::bars::{self, Bars};
use tracerforge_shared::job::Job;
use tracerforge_shared::preview::{Failure, Fields, Output, Preview, Screen};
use tracerforge_shared::tools::Tools;
use tracerforge_shared::{program, update};

use crate::queue::{Queue, QueueState};

struct App {
    home: PathBuf,
    /// What was found by itself.
    found: Mutex<Tools>,
    /// The places that the user chose.
    own: Mutex<Tools>,
    preview: Mutex<Option<Preview>>,
    queue: Arc<Queue>,
    settings: PathBuf,
    /// Held while Cargo works, because it can only do one thing at a time.
    updating: Mutex<()>,
}

impl App {
    fn tools(&self) -> Tools {
        let found = self.found.lock().unwrap_or_else(PoisonError::into_inner);
        let own = self.own.lock().unwrap_or_else(PoisonError::into_inner);
        found.clone().with(&own)
    }

    /// Asks the preview, and starts it before if necessary.
    fn ask<T>(
        &self,
        question: impl FnOnce(&mut Preview) -> Result<T, Failure>,
    ) -> Result<T, String> {
        let mut preview = self.preview.lock().unwrap_or_else(PoisonError::into_inner);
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

#[derive(Clone, Serialize)]
struct Opening {
    path: String,
    done: f64,
}

#[tauri::command]
async fn open_file(app: AppHandle, path: String) -> Result<serde_json::Value, String> {
    let handle = app.clone();
    away(app, move |app| {
        program::describe(&app.tools(), Path::new(&path), |done| {
            let path = path.clone();
            let _ = handle.emit("opening", Opening { path, done });
        })
    })
    .await
}

#[tauri::command]
async fn open_subtitles(app: AppHandle, path: String) -> Result<serde_json::Value, String> {
    away(app, move |app| {
        program::describe_subtitles(&app.tools(), Path::new(&path))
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

/// Looks for black bars and interlacing in some frames of a script. It has its
/// own process, so the preview does not wait for it.
#[tauri::command]
async fn examine(app: AppHandle, script: String) -> Result<Findings, String> {
    away(app, move |app| {
        const COUNT: usize = 6;
        let text = |failure: Failure| failure.text().to_owned();
        let mut preview = Preview::start(&app.tools()).map_err(text)?;
        let outputs = preview.open(&script).map_err(text)?;
        let (output, video) = outputs.first().ok_or("The script has no output.")?;
        let frames = (1..=COUNT).map(|part| video.frames * part / (COUNT + 1));
        let screens: Result<Vec<Screen>, Failure> = frames
            .map(|number| preview.frame(*output, number))
            .collect();
        Ok(Findings {
            bars: bars::find(&screens.map_err(text)?),
            fields: preview.fields(*output).map_err(text)?,
        })
    })
    .await
}

#[tauri::command]
fn exists(path: PathBuf) -> bool {
    path.exists()
}

#[tauri::command]
fn queue_add(app: State<App>, job: Job) -> u64 {
    app.queue.add(job, app.tools())
}

#[tauri::command]
fn queue_run(app: State<App>, is_running: bool) {
    app.queue.run(is_running);
}

#[tauri::command]
fn queue_remove(app: State<App>, id: u64) {
    app.queue.remove(id);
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
    let own = app
        .own
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    (app.tools(), own)
}

#[tauri::command]
fn set_programs(app: State<App>, own: Tools) {
    *app.own.lock().unwrap_or_else(PoisonError::into_inner) = own;
    // The next one starts with the new places.
    *app.preview.lock().unwrap_or_else(PoisonError::into_inner) = None;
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
}

fn describe_tracers(app: &App) -> Result<Tracers, String> {
    let versions = program::versions(&app.tools())?;
    let sources = update::sources(&app.home.join("source"));
    Ok(Tracers {
        can_update: sources.is_ok(),
        sources: sources.unwrap_or_else(|_| {
            let names = versions.keys().cloned();
            names.map(|name| (name, String::new())).collect()
        }),
        versions,
    })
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
        let _turn = app.updating.lock().unwrap_or_else(PoisonError::into_inner);
        update::check(&app.home, &sources)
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
        let _turn = app.updating.lock().unwrap_or_else(PoisonError::into_inner);
        let new = update::update(&app.home, &sources)?;
        let old = {
            let mut found = app.found.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = found.clone().with(&new);
            std::mem::replace(&mut *found, changed)
        };
        app.queue.replace(&old, &new);
        *app.preview.lock().unwrap_or_else(PoisonError::into_inner) = None;
        describe_tracers(app)
    })
    .await
}

#[tauri::command]
fn load_settings(app: State<App>) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(&app.settings).ok()?).ok()
}

#[tauri::command]
fn save_settings(app: State<App>, settings: serde_json::Value) -> Result<(), String> {
    let text = |error: std::io::Error| format!("{}: {error}", app.settings.display());
    if let Some(folder) = app.settings.parent() {
        fs::create_dir_all(folder).map_err(text)?;
    }
    // A crash in the middle must not leave half a file.
    let new = app.settings.with_extension("new");
    fs::write(&new, format!("{settings:#}")).map_err(text)?;
    fs::rename(&new, &app.settings).map_err(text)
}

/// The files that the program was started with.
#[tauri::command]
fn first_files() -> Vec<String> {
    let files = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .filter(|path| path.is_file());
    files
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// The folder with the filters and programs: that of the program, or for work
/// on it the one given.
fn home() -> PathBuf {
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
            let settings = app.path().app_config_dir()?.join("settings.json");
            let home = home();
            update::clean(&home);
            let mut found = Tools::find(&home);
            if let Some(build) = update::newest(&home) {
                found = found.with(&build);
            }
            app.manage(App {
                home,
                found: Mutex::new(found),
                own: Mutex::default(),
                preview: Mutex::default(),
                queue: Queue::start(),
                settings,
                updating: Mutex::default(),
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
                *app.preview.lock().unwrap_or_else(PoisonError::into_inner) = None;
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_file,
            open_subtitles,
            preview_open,
            preview_frame,
            examine,
            exists,
            queue_add,
            queue_run,
            queue_remove,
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
            first_files
        ])
        .run(tauri::generate_context!());
    if let Err(error) = app {
        eprintln!("TracerForge: {error}");
    }
}
