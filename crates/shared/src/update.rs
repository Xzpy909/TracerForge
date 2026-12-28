//! Gets the newest tracers, and builds the programs that contain them.
//!
//! The folder of TracerForge has the code of these programs in `source`. A finished
//! build goes to `builds`, into a folder of its own, so a job that runs keeps the
//! programs that it started with.

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use crate::tools::{Tools, program, quiet, source_name};

const GITHUB: &str = "https://github.com/Xzpy909/";

/// In the folder `tools`, it says which TracerForge that is. Builds made by another
/// one don't count, because their programs may talk differently.
const STAMP: &str = "build.txt";

fn with_path(path: &Path) -> impl Fn(std::io::Error) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

fn read(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(with_path(path))
}

/// The name of the tracer in a line such as `opus-tracer = { … }`.
fn name_in(line: &str) -> Option<&str> {
    let (name, rest) = line.split_once(" = ")?;
    (name.ends_with("-tracer") && rest.starts_with('{')).then_some(name)
}

/// Where a tracer comes from, as a line: a branch (`main`), a commit (`5b92098`) or
/// a folder (`D:\…`).
fn to_line(name: &str, source: &str) -> Result<String, String> {
    let source = match source.trim() {
        "" => "main",
        source => source,
    };
    if source.contains(['\'', '"', '\n']) {
        return Err(format!("{name}: {source} has a quotation mark."));
    }
    let path = Path::new(source);
    if path.is_absolute() {
        return match path.join("Cargo.toml").is_file() {
            true => Ok(format!("{name} = {{ path = '{source}' }}")),
            false => Err(format!("{name}: there is no Cargo.toml in {source}.")),
        };
    }
    let kind = if is_commit(source) { "rev" } else { "branch" };
    Ok(format!(
        "{name} = {{ git = \"{GITHUB}{name}\", {kind} = \"{source}\" }}"
    ))
}

fn is_commit(source: &str) -> bool {
    (7..=40).contains(&source.len()) && source.chars().all(|digit| digit.is_ascii_hexdigit())
}

fn from_line(line: &str) -> Option<&str> {
    let after = |key: &str, quote: char| {
        let (_, rest) = line.split_once(&format!("{key} = {quote}"))?;
        rest.split(quote).next()
    };
    after("path", '\'')
        .or_else(|| after("rev", '"'))
        .or_else(|| after("branch", '"'))
}

/// Where each tracer comes from.
pub fn sources(folder: &Path) -> Result<Vec<(String, String)>, String> {
    let manifest = read(&folder.join("Cargo.toml"))?;
    let pairs = manifest
        .lines()
        .filter_map(|line| Some((name_in(line)?.to_owned(), from_line(line)?.to_owned())));
    Ok(pairs.collect())
}

/// The manifest with other sources.
fn with_sources(manifest: &str, wanted: &BTreeMap<String, String>) -> Result<String, String> {
    let mut result = String::new();
    for line in manifest.lines() {
        match name_in(line).and_then(|name| Some((name, wanted.get(name)?))) {
            Some((name, source)) => result += &to_line(name, source)?,
            None => result += line,
        }
        result.push('\n');
    }
    Ok(result)
}

/// The version number and the whole commit of a tracer from GitHub.
fn locked(lock: &str, name: &str) -> Option<(String, String)> {
    let mut packages = lock.split("[[package]]");
    let package = packages.find(|package| package.contains(&format!("name = \"{name}\"")))?;
    let value = |key: &str| {
        let mut lines = package.lines();
        let value = lines.find_map(|line| line.strip_prefix(&format!("{key} = \"")))?;
        value.strip_suffix('"')
    };
    let commit = value("source").and_then(|source| source.split_once('#'));
    let commit = commit.map_or("", |(_, commit)| commit);
    Some((value("version")?.to_owned(), commit.to_owned()))
}

/// The commit of a folder, with a star if something in it is not committed.
fn commit_of(folder: &str) -> String {
    let arguments = [
        "describe",
        "--always",
        "--exclude=*",
        "--abbrev=7",
        "--dirty=*",
    ];
    let mut git = quiet(Path::new("git"));
    let output = git.args(["-C", folder]).args(arguments).output();
    let output = output.ok().filter(|output| output.status.success());
    output.map_or_else(String::new, |output| {
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    })
}

/// What a build would contain: `0.1.0 · 5b92098`, or `0.1.0 · local 5b92098*`.
pub fn versions(folder: &Path) -> Result<BTreeMap<String, String>, String> {
    let lock = read(&folder.join("Cargo.lock"))?;
    let mut versions = BTreeMap::new();
    for (name, source) in sources(folder)? {
        let (number, commit) = locked(&lock, &name).unwrap_or_default();
        let commit = match Path::new(&source).is_absolute() {
            true => format!("local {}", commit_of(&source))
                .trim_end()
                .to_owned(),
            false => commit.chars().take(7).collect(),
        };
        versions.insert(name, format!("{number} · {commit}"));
    }
    Ok(versions)
}

/// Runs Cargo in the folder.
fn cargo(folder: &Path, arguments: &[&str]) -> Result<(), String> {
    let mut command = quiet(Path::new("cargo"));
    command.args(arguments).args(["--color", "never"]);
    command.current_dir(folder).stdin(Stdio::null());
    // The programs must end up in `target`, whatever is usual on this computer.
    for name in ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET", "RUSTFLAGS"] {
        command.env_remove(name);
    }
    let output = command.output().map_err(|error| match error.kind() {
        ErrorKind::NotFound => {
            "Rust is needed to build the tracers. Get it from https://rustup.rs".to_owned()
        }
        _ => format!("cargo: {error}"),
    })?;
    match output.status.success() {
        true => Ok(()),
        false => Err(complaint(&String::from_utf8_lossy(&output.stderr))),
    }
}

/// The part of Cargo's output that says what is wrong.
fn complaint(output: &str) -> String {
    const LENGTH: usize = 1500;
    let lines: Vec<&str> = output.lines().collect();
    let first = lines.iter().position(|line| line.starts_with("error"));
    let first = first.unwrap_or(lines.len().saturating_sub(15));
    lines[first..].join("\n").chars().take(LENGTH).collect()
}

/// Finds the newest commits. Returns what a build would contain.
pub fn check(
    home: &Path,
    wanted: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    let folder = home.join("source");
    let path = folder.join("Cargo.toml");
    let old = read(&path)?;
    let new = with_sources(&old, wanted)?;
    if new != old {
        fs::write(&path, &new).map_err(with_path(&path))?;
    }
    // First come the tracers with a new source, because Cargo.lock doesn't know them yet.
    cargo(&folder, &["update", "--workspace"])?;
    // Only the tracers, because newer versions of other packages were never tried.
    let sources = sources(&folder)?;
    let online = sources
        .iter()
        .filter(|(_, source)| !Path::new(source).is_absolute());
    let mut arguments = vec!["update"];
    for (name, _) in online {
        arguments.extend(["--package", name]);
    }
    // Without a name, it would update everything.
    if arguments.len() > 1 {
        cargo(&folder, &arguments)?;
    }
    versions(&folder)
}

/// Gets the newest commits and builds everything that contains tracers.
pub fn update(home: &Path, wanted: &BTreeMap<String, String>) -> Result<Tools, String> {
    check(home, wanted)?;
    let folder = home.join("source");
    #[rustfmt::skip]
    cargo(&folder, &[
        "build", "--profile", "fast", "--package", "tracerforge-source",
        "--package", "tracerforge-engine", "--lib", "--bins",
    ])?;

    let sources = sources(&folder)?;
    let av1 = sources.iter().find(|(name, _)| name == "av1-tracer");
    let (name, source) = av1.ok_or("av1-tracer is missing in Cargo.toml.")?;
    let (_, commit) = locked(&read(&folder.join("Cargo.lock"))?, name).unwrap_or_default();
    let address = format!("{GITHUB}{name}");
    let from = match Path::new(source).is_absolute() {
        true => vec!["--path", source],
        false => vec!["--git", &address, "--rev", &commit],
    };
    let mut arguments = vec!["install", "--example", "av1enc", "--force"];
    arguments.extend(["--root", "target/av1enc", "--target-dir", "target/av1enc"]);
    arguments.extend(from);
    cargo(&folder, &arguments)?;

    let target = folder.join("target");
    let files = [
        target.join("fast").join(program("tracers")),
        target.join("fast").join(source_name()),
        target.join("av1enc/bin").join(program("av1enc")),
    ];
    install(home, &files)
}

fn stamp(folder: &Path) -> String {
    fs::read_to_string(folder.join(STAMP)).unwrap_or_default()
}

fn tools_in(folder: &Path) -> Tools {
    Tools {
        source: folder.join(source_name()),
        tracers: folder.join(program("tracers")),
        av1enc: folder.join(program("av1enc")),
        ..Tools::default()
    }
}

/// The finished builds with their numbers.
fn builds(home: &Path) -> Vec<(u32, PathBuf)> {
    let entries = fs::read_dir(home.join("builds"));
    let entries = entries.into_iter().flatten().flatten();
    let mut builds: Vec<_> = entries
        .filter_map(|entry| Some((entry.file_name().to_str()?.parse().ok()?, entry.path())))
        .collect();
    builds.sort();
    builds
}

/// Copies programs into a new build. It only gets its number when it is complete.
fn install(home: &Path, files: &[PathBuf]) -> Result<Tools, String> {
    let folder = home.join("builds");
    let new = folder.join("new");
    if new.exists() {
        fs::remove_dir_all(&new).map_err(with_path(&new))?;
    }
    fs::create_dir_all(&new).map_err(with_path(&new))?;
    for file in files {
        let target = new.join(file.file_name().unwrap_or_default());
        fs::copy(file, target).map_err(with_path(file))?;
    }
    fs::write(new.join(STAMP), stamp(&home.join("tools"))).map_err(with_path(&new))?;
    let number = builds(home).last().map_or(1, |(number, _)| number + 1);
    let finished = folder.join(number.to_string());
    fs::rename(&new, &finished).map_err(with_path(&finished))?;
    Ok(tools_in(&finished))
}

/// The programs of the newest build, if there is one for this TracerForge.
pub fn newest(home: &Path) -> Option<Tools> {
    let stamp_here = stamp(&home.join("tools"));
    let mut builds = builds(home).into_iter().rev();
    let (_, folder) = builds.find(|(_, folder)| stamp(folder) == stamp_here)?;
    Some(tools_in(&folder))
}

/// Deletes the builds that are no longer used.
pub fn clean(home: &Path) {
    let newest = newest(home);
    for (_, folder) in builds(home) {
        let tools = tools_in(&folder);
        if newest.as_ref() == Some(&tools) {
            continue;
        }
        // Windows refuses this while another window still has a job with it.
        if fs::remove_file(&tools.tracers).is_ok() || !tools.tracers.exists() {
            let _ = fs::remove_dir_all(&folder);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_sources() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(sources(&folder).unwrap().len(), 13);
        let manifest = read(&folder.join("Cargo.toml")).unwrap();
        let here = folder.join("crates/shared").canonicalize().unwrap();
        let here = here.to_str().unwrap().trim_start_matches(r"\\?\");
        let wanted = [
            ("av1-tracer", "5b92098"),
            ("mkv-tracer", "wip/seeking"),
            ("mp4-tracer", " "),
            ("opus-tracer", here),
        ];
        let wanted = wanted.map(|(name, source)| (name.to_owned(), source.to_owned()));
        let new = with_sources(&manifest, &wanted.into()).unwrap();
        let line = |name: &str| {
            new.lines()
                .find(|line| name_in(line) == Some(name))
                .unwrap()
        };
        assert_eq!(
            line("av1-tracer"),
            r#"av1-tracer = { git = "https://github.com/Xzpy909/av1-tracer", rev = "5b92098" }"#
        );
        assert_eq!(from_line(line("av1-tracer")), Some("5b92098"));
        assert_eq!(from_line(line("mkv-tracer")), Some("wip/seeking"));
        assert_eq!(from_line(line("mp4-tracer")), Some("main"));
        assert_eq!(from_line(line("opus-tracer")), Some(here));
        assert_eq!(new.lines().count(), manifest.lines().count());
        assert!(to_line("av1-tracer", "a\"b").is_err());
        assert!(to_line("av1-tracer", std::env::temp_dir().to_str().unwrap()).is_err());
    }

    #[test]
    fn reads_versions() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let versions = versions(&folder).unwrap();
        assert_eq!(versions.len(), 13);
        for version in versions.values() {
            let (number, commit) = version.split_once(" · ").unwrap();
            assert!(number.contains('.') && is_commit(commit), "{version}");
        }
    }

    #[test]
    fn finds_the_complaint() {
        let output = "   Compiling thiserror v2\nerror[E0432]: unresolved import\n --> a.rs\n";
        assert_eq!(
            complaint(output),
            "error[E0432]: unresolved import\n --> a.rs"
        );
        assert_eq!(complaint("one\ntwo"), "one\ntwo");
    }

    #[test]
    fn keeps_builds_apart() {
        let home = std::env::temp_dir().join(format!("tracerforge builds {}", std::process::id()));
        fs::create_dir_all(home.join("tools")).unwrap();
        fs::write(home.join("tools").join(STAMP), "one").unwrap();
        let file = home.join(program("tracers"));
        fs::write(&file, "").unwrap();
        assert_eq!(newest(&home), None);
        let first = install(&home, std::slice::from_ref(&file)).unwrap();
        let second = install(&home, &[file]).unwrap();
        assert!(first != second && first.tracers.exists());
        assert_eq!(newest(&home), Some(second.clone()));
        clean(&home);
        assert!(!first.tracers.exists() && second.tracers.exists());
        // Another TracerForge was unpacked over it.
        fs::write(home.join("tools").join(STAMP), "two").unwrap();
        assert_eq!(newest(&home), None);
        fs::remove_dir_all(&home).unwrap();
    }
}
