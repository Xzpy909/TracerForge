//! Gets the newest tracers, and builds the programs that contain them.
//!
//! The folder of TracerForge has the code of these programs in `source`. A finished
//! build goes to `builds`, into a folder of its own, so a job that runs keeps the
//! programs that it started with.
//!
//! After an update of TracerForge itself, its own tracers are used. Those that were
//! newer, or came from somewhere else than `main`, are built again for it: see
//! [`carried`].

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

/// Where things are.
#[derive(Debug, Clone)]
pub struct Places {
    /// What came with this TracerForge: `source` and `tools`.
    pub home: PathBuf,
    /// Where the tracers are built. It can be the same folder. If not, it stays when
    /// TracerForge is updated.
    pub work: PathBuf,
}

impl Places {
    /// Everything in one folder.
    pub fn in_one(home: PathBuf) -> Places {
        Places {
            work: home.clone(),
            home,
        }
    }
}

/// A tracer in use that this TracerForge does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Carried {
    pub name: String,
    source: String,
    commit: String,
    pub version: String,
}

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

fn copy_folder(from: &Path, to: &Path) -> Result<(), String> {
    fs::create_dir_all(to).map_err(with_path(to))?;
    for entry in fs::read_dir(from).map_err(with_path(from))? {
        let path = entry.map_err(with_path(from))?.path();
        let target = to.join(path.file_name().unwrap_or_default());
        match path.is_dir() {
            true => copy_folder(&path, &target)?,
            false => drop(fs::copy(&path, &target).map_err(with_path(&path))?),
        }
    }
    Ok(())
}

/// Puts the code of this TracerForge where it is built. The sources that the user
/// entered stay, and so does what Cargo has built.
pub fn prepare(places: &Places) -> Result<(), String> {
    let (from, to) = (places.home.join("source"), places.work.join("source"));
    let stamp = stamp(&places.home.join("tools"));
    if from == to || !from.is_dir() || self::stamp(&to) == stamp && to.join(STAMP).exists() {
        return Ok(());
    }
    let old = sources(&to).unwrap_or_default();
    let crates = to.join("crates");
    if crates.exists() {
        fs::remove_dir_all(&crates).map_err(with_path(&crates))?;
    }
    copy_folder(&from, &to)?;
    for (name, source) in old {
        // A folder can be gone by now.
        let _ = write_sources(&to, &[(name, source)].into());
    }
    fs::write(to.join(STAMP), stamp).map_err(with_path(&to))
}

fn write_sources(folder: &Path, wanted: &BTreeMap<String, String>) -> Result<(), String> {
    let path = folder.join("Cargo.toml");
    let old = read(&path)?;
    let new = with_sources(&old, wanted)?;
    match new == old {
        true => Ok(()),
        false => fs::write(&path, &new).map_err(with_path(&path)),
    }
}

/// Finds the newest commits. Returns what a build would contain.
pub fn check(
    places: &Places,
    wanted: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, String>, String> {
    prepare(places)?;
    let folder = places.work.join("source");
    write_sources(&folder, wanted)?;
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
pub fn update(places: &Places, wanted: &BTreeMap<String, String>) -> Result<Tools, String> {
    check(places, wanted)?;
    build(places)
}

/// Empties the folder in which av1enc is built, unless it was last used for the same
/// commit or folder. `cargo install` takes the program of another commit for finished,
/// and would install the old one again.
fn start_anew(folder: &Path, source: &str) -> Result<(), String> {
    let note = folder.join("built-from.txt");
    if fs::read_to_string(&note).is_ok_and(|last| last == source) {
        return Ok(());
    }
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(with_path(folder))?;
    }
    fs::create_dir_all(folder).map_err(with_path(folder))?;
    fs::write(&note, source).map_err(with_path(&note))
}

/// The commit in a line such as `av1enc 0.2.0 "Whiplash" (465b9aa)`, if it is not the
/// expected one. Old versions don't tell it.
fn other_commit<'a>(version: &'a str, expected: &str) -> Option<&'a str> {
    let (_, commit) = version.trim().strip_suffix(')')?.rsplit_once('(')?;
    (is_commit(commit) && !expected.starts_with(commit)).then_some(commit)
}

fn build(places: &Places) -> Result<Tools, String> {
    let folder = places.work.join("source");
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
    let target = folder.join("target");
    let is_local = Path::new(source).is_absolute();
    start_anew(
        &target.join("av1enc"),
        if is_local { source } else { &commit },
    )?;
    let mut arguments = vec!["install", "--example", "av1enc", "--force"];
    arguments.extend(["--root", "target/av1enc", "--target-dir", "target/av1enc"]);
    arguments.extend(from);
    cargo(&folder, &arguments)?;
    if !is_local {
        let av1enc = target.join("av1enc/bin").join(program("av1enc"));
        let output = quiet(&av1enc).arg("--version").output();
        let output = output.map_err(with_path(&av1enc))?;
        let version = String::from_utf8_lossy(&output.stdout);
        if let Some(other) = other_commit(&version, &commit) {
            return Err(format!(
                "Cargo built av1enc from {other} instead of {commit}."
            ));
        }
    }

    let files = [
        target.join("fast").join(program("tracers")),
        target.join("fast").join(source_name()),
        target.join("av1enc/bin").join(program("av1enc")),
        // They tell what is in it.
        folder.join("Cargo.toml"),
        folder.join("Cargo.lock"),
    ];
    install(places, &files)
}

/// The commit of each tracer that came with this TracerForge.
pub fn own_commits(home: &Path) -> Result<BTreeMap<String, String>, String> {
    let folder = home.join("source");
    let lock = read(&folder.join("Cargo.lock"))?;
    let commit = |name: String| Some((name.clone(), locked(&lock, &name)?.1));
    let names = sources(&folder)?.into_iter().map(|(name, _)| name);
    Ok(names.filter_map(commit).collect())
}

/// The tracers of the last build that another TracerForge, with these commits, should
/// not replace: newer ones, and those from an own source. `is_ahead` tells whether the
/// first commit has something that the second lacks. If nobody knows, the user keeps it.
pub fn carried(
    places: &Places,
    commits: &BTreeMap<String, String>,
    is_ahead: impl Fn(&str, &str, &str) -> Option<bool>,
) -> Vec<Carried> {
    let read_build = || {
        let (_, folder) = builds(&places.work).pop()?;
        let lock = read(&folder.join("Cargo.lock")).ok()?;
        Some((sources(&folder).ok()?, versions(&folder).ok()?, lock))
    };
    let Some((sources, mut versions, lock)) = read_build() else {
        return Vec::new();
    };
    let carried = sources.into_iter().filter_map(|(name, source)| {
        let theirs = commits.get(&name)?;
        let (_, commit) = locked(&lock, &name)?;
        let is_kept = Path::new(&source).is_absolute()
            || commit != *theirs
                && (source != "main" || is_ahead(&name, &commit, theirs) != Some(false));
        let version = versions.remove(&name)?;
        is_kept.then_some(Carried {
            name,
            source,
            commit,
            version,
        })
    });
    carried.collect()
}

/// Whether the last build was made by the TracerForge before this one.
pub fn is_outdated(places: &Places) -> bool {
    newest(places).is_none() && !builds(&places.work).is_empty()
}

/// Builds the tracers that were in use again, for this TracerForge.
pub fn rebuild(places: &Places, carried: &[Carried]) -> Result<Tools, String> {
    prepare(places)?;
    let folder = places.work.join("source");
    let sources = carried
        .iter()
        .map(|tracer| (tracer.name.clone(), tracer.source.clone()));
    write_sources(&folder, &sources.collect())?;
    cargo(&folder, &["update", "--workspace"])?;
    for Carried {
        name,
        source,
        commit,
        ..
    } in carried
    {
        if !Path::new(source).is_absolute() && !is_commit(source) {
            cargo(&folder, &["update", "--package", name, "--precise", commit])?;
        }
    }
    build(places)
}

/// Whether it can work another time, because only the connection was missing.
pub fn is_temporary(error: &str) -> bool {
    let signs = [
        "failed to get",
        "failed to download",
        "failed to fetch",
        "nable to update",
    ];
    signs.iter().any(|sign| error.contains(sign))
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
fn builds(work: &Path) -> Vec<(u32, PathBuf)> {
    let entries = fs::read_dir(work.join("builds"));
    let entries = entries.into_iter().flatten().flatten();
    let mut builds: Vec<_> = entries
        .filter_map(|entry| Some((entry.file_name().to_str()?.parse().ok()?, entry.path())))
        .collect();
    builds.sort();
    builds
}

/// Copies programs into a new build. It only gets its number when it is complete.
fn install(places: &Places, files: &[PathBuf]) -> Result<Tools, String> {
    let folder = places.work.join("builds");
    let new = folder.join("new");
    if new.exists() {
        fs::remove_dir_all(&new).map_err(with_path(&new))?;
    }
    fs::create_dir_all(&new).map_err(with_path(&new))?;
    for file in files {
        let target = new.join(file.file_name().unwrap_or_default());
        fs::copy(file, target).map_err(with_path(file))?;
    }
    fs::write(new.join(STAMP), stamp(&places.home.join("tools"))).map_err(with_path(&new))?;
    let number = builds(&places.work)
        .last()
        .map_or(1, |(number, _)| number + 1);
    let finished = folder.join(number.to_string());
    fs::rename(&new, &finished).map_err(with_path(&finished))?;
    Ok(tools_in(&finished))
}

/// The programs of the newest build, if there is one for this TracerForge.
pub fn newest(places: &Places) -> Option<Tools> {
    let stamp_here = stamp(&places.home.join("tools"));
    let mut builds = builds(&places.work).into_iter().rev();
    let (_, folder) = builds.find(|(_, folder)| stamp(folder) == stamp_here)?;
    Some(tools_in(&folder))
}

/// Deletes the builds that are no longer used.
pub fn clean(places: &Places) {
    let newest = newest(places);
    for (_, folder) in builds(&places.work) {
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
    fn builds_av1enc_anew_for_another_commit() {
        let folder =
            std::env::temp_dir().join(format!("tracerforge av1enc {}", std::process::id()));
        let old = folder.join("release");
        // From a TracerForge that did not write down the commit.
        fs::create_dir_all(&old).unwrap();
        start_anew(&folder, "465b9aa").unwrap();
        assert!(!old.exists());
        fs::create_dir_all(&old).unwrap();
        start_anew(&folder, "465b9aa").unwrap();
        assert!(old.exists());
        start_anew(&folder, "807c8fa").unwrap();
        assert!(!old.exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn notices_another_commit() {
        let version = "av1enc 0.2.0 \"Whiplash\" (465b9aa)\n";
        assert_eq!(other_commit(version, "465b9aad7e77"), None);
        assert_eq!(other_commit(version, "807c8fa7e21a"), Some("465b9aa"));
        assert_eq!(other_commit("av1enc 0.1.0\n", "807c8fa7e21a"), None);
        assert_eq!(other_commit("", "807c8fa7e21a"), None);
    }

    #[test]
    fn keeps_builds_apart() {
        let home = std::env::temp_dir().join(format!("tracerforge builds {}", std::process::id()));
        fs::create_dir_all(home.join("tools")).unwrap();
        fs::write(home.join("tools").join(STAMP), "one").unwrap();
        let file = home.join(program("tracers"));
        fs::write(&file, "").unwrap();
        let places = Places {
            home: home.clone(),
            work: home.join("work"),
        };
        assert_eq!(newest(&places), None);
        assert!(!is_outdated(&places));
        let first = install(&places, std::slice::from_ref(&file)).unwrap();
        let second = install(&places, &[file]).unwrap();
        assert!(first != second && first.tracers.exists());
        assert_eq!(newest(&places), Some(second.clone()));
        clean(&places);
        assert!(!first.tracers.exists() && second.tracers.exists());
        // Another TracerForge was unpacked over it.
        fs::write(home.join("tools").join(STAMP), "two").unwrap();
        assert_eq!(newest(&places), None);
        assert!(is_outdated(&places));
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn keeps_newer_tracers() {
        let folder =
            std::env::temp_dir().join(format!("tracerforge carried {}", std::process::id()));
        let places = Places {
            home: folder.join("home"),
            work: folder.join("work"),
        };
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let source = places.home.join("source");
        fs::create_dir_all(source.join("crates")).unwrap();
        fs::create_dir_all(places.home.join("tools")).unwrap();
        for name in ["Cargo.toml", "Cargo.lock"] {
            fs::copy(root.join(name), source.join(name)).unwrap();
        }
        let set_stamp = |stamp| fs::write(places.home.join("tools").join(STAMP), stamp).unwrap();
        set_stamp("one");
        prepare(&places).unwrap();
        let work = places.work.join("source");
        write_sources(&work, &[("mkv-tracer".to_owned(), "wip".to_owned())].into()).unwrap();
        install(&places, &[work.join("Cargo.toml"), work.join("Cargo.lock")]).unwrap();

        let mut commits = own_commits(&places.home).unwrap();
        assert_eq!(commits.len(), 13);
        // With the same commits, there is nothing to keep.
        assert_eq!(carried(&places, &commits, |_, _, _| Some(true)), []);
        for name in ["av1-tracer", "opus-tracer", "vpx-tracer", "mkv-tracer"] {
            commits.insert(name.into(), "0".repeat(40));
        }
        let kept = carried(&places, &commits, |name, _, _| match name {
            "av1-tracer" => Some(true),
            "opus-tracer" => Some(false),
            _ => None,
        });
        let names: Vec<_> = kept.iter().map(|tracer| tracer.name.as_str()).collect();
        assert_eq!(names, ["av1-tracer", "mkv-tracer", "vpx-tracer"]);

        // The next TracerForge has other code, but the sources stay.
        set_stamp("two");
        fs::write(source.join("crates/new.rs"), "").unwrap();
        fs::write(work.join("crates/old.rs"), "").unwrap();
        prepare(&places).unwrap();
        assert!(work.join("crates/new.rs").exists() && !work.join("crates/old.rs").exists());
        let sources: BTreeMap<_, _> = sources(&work).unwrap().into_iter().collect();
        assert_eq!((sources["mkv-tracer"].as_str(), sources.len()), ("wip", 13));
        fs::remove_dir_all(&folder).unwrap();
    }
}
