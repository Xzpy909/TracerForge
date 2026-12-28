//! Finds the programs that do the work.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

use serde::{Deserialize, Serialize};

/// Where the programs are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Tools {
    /// Python, with VapourSynth.
    pub python: PathBuf,
    /// The folder with `worker.py`.
    pub filters: PathBuf,
    /// The plugin that opens videos.
    pub source: PathBuf,
    /// The program with the tracers.
    pub tracers: PathBuf,
    pub av1enc: PathBuf,
    pub x264: PathBuf,
    pub x265: PathBuf,
}

pub fn program(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

pub fn source_name() -> String {
    let (prefix, suffix) = (env::consts::DLL_PREFIX, env::consts::DLL_SUFFIX);
    format!("{prefix}tracerforge_source{suffix}")
}

/// Looks for a program in the folders where the system does.
fn in_path(name: &str) -> Option<PathBuf> {
    let folders = env::var_os("PATH")?;
    let mut places = env::split_paths(&folders).map(|folder| folder.join(program(name)));
    places.find(|place| place.is_file())
}

impl Tools {
    /// Looks in the folder of the program, then where the system does. What is
    /// not found stays empty.
    pub fn find(home: &Path) -> Tools {
        let first = |places: Vec<PathBuf>| places.into_iter().find(|place| place.exists());
        let tool = |name: &str| {
            let place = first(vec![home.join("tools").join(program(name))]);
            place.or_else(|| in_path(name)).unwrap_or_default()
        };
        let python = first(vec![
            home.join("python").join(program("python")),
            home.join("python/bin/python3"),
        ]);
        let source = first(vec![
            home.join(source_name()),
            home.join("tools").join(source_name()),
        ]);
        Tools {
            python: python.or_else(|| in_path("python3")).unwrap_or_default(),
            filters: first(vec![home.join("filters")]).unwrap_or_default(),
            source: source.unwrap_or_default(),
            tracers: tool("tracers"),
            av1enc: tool("av1enc"),
            x264: tool("x264"),
            x265: tool("x265"),
        }
    }

    /// Uses these instead, where they exist.
    pub fn with(mut self, own: &Tools) -> Tools {
        let pairs = [
            (&mut self.python, &own.python),
            (&mut self.filters, &own.filters),
            (&mut self.source, &own.source),
            (&mut self.tracers, &own.tracers),
            (&mut self.av1enc, &own.av1enc),
            (&mut self.x264, &own.x264),
            (&mut self.x265, &own.x265),
        ];
        for (found, own) in pairs {
            if !own.as_os_str().is_empty() && own.exists() {
                own.clone_into(found);
            }
        }
        self
    }

    /// The command that runs scripts.
    pub fn worker(&self) -> Result<Command, String> {
        if self.python.as_os_str().is_empty() || self.filters.as_os_str().is_empty() {
            return Err("Python with VapourSynth was not found".into());
        }
        let mut command = quiet(&self.python);
        command.arg("-u").arg(self.filters.join("worker.py"));
        command.env("TRACERFORGE_SOURCE", &self.source);
        command.env("PYTHONIOENCODING", "utf-8");
        command.env("PYTHONDONTWRITEBYTECODE", "1");
        Ok(command)
    }
}

/// A command that opens no window of its own.
pub fn quiet(program: &Path) -> Command {
    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut command = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// The media type of a file to attach.
pub fn media_type(name: &str) -> &'static str {
    let end = name
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match end.as_str() {
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "ttc" => "font/collection",
        "woff2" => "font/woff2",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "txt" | "nfo" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// Reads a file, with its name in the error.
pub fn read(path: &Path) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|error| format!("{}: {error}", path.display()))
}
