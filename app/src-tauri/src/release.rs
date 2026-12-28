//! Finds new versions of TracerForge, downloads and installs them. The window decides
//! when (`app/src/lib/updates.svelte.ts`).
//!
//! The newest release on GitHub has a file `latest.json` with a signature,
//! `latest.json.sig`. Only the owner of the signing key can make one that is accepted
//! here, and it has the checksum of the installer. Nothing about the user is sent.
//! `packaging/update/README.md` says how releases are made.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use base64::{Engine, engine::general_purpose::STANDARD};
use ring::digest::{Context, SHA256};
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::{Deserialize, Serialize};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// For people. It always leads to the newest release.
pub const PAGE: &str = "https://github.com/Xzpy909/TracerForge/releases/latest";
/// For the program.
const FILES: &str = "https://github.com/Xzpy909/TracerForge/releases/latest/download/";
const COMPARE: &str = "https://api.github.com/repos/Xzpy909/";
/// Half of the signing key, in base64. Without one, no update can be trusted, so none
/// are looked for.
const PUBLIC_KEY: &str = include_str!("../../../packaging/update/public-key.txt");
/// What is new in this version. The next update has its own list.
const NOTES: &str = include_str!(concat!(
    "../../../docs/releases/",
    env!("CARGO_PKG_VERSION"),
    ".md"
));
/// Real ones have about 2 kB.
const MOST: u64 = 1 << 20;
/// Downloads that nobody has used for so long are deleted.
const OLD: Duration = Duration::from_secs(7 * 24 * 3600);
const WRONG: &str = "The signature of the update is wrong.";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Release {
    pub version: String,
    /// Such as "2026-12-28".
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub notes: Vec<String>,
    /// The commit of each tracer in it.
    #[serde(default)]
    pub tracers: BTreeMap<String, String>,
    pub windows: Asset,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Asset {
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

fn text(error: impl ToString) -> String {
    error.to_string()
}

/// Reads a variable that only counts in debug builds. In a release, whoever can set one
/// could otherwise make the program accept any update.
fn for_tests(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|_| cfg!(debug_assertions))
}

/// Whether the installer made this copy, so that it can also replace it.
pub fn is_installed() -> bool {
    let uninstaller = std::env::current_exe().map(|exe| exe.with_file_name("uninstall.exe"));
    let is_here = cfg!(windows) && uninstaller.is_ok_and(|path| path.is_file());
    is_here || for_tests("TRACERFORGE_UPDATE_KIND").is_some_and(|kind| kind == "installed")
}

fn agent(only_https: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .user_agent(format!("TracerForge/{VERSION}"))
        .https_only(only_https)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into()
}

/// Whether a commit of a tracer has something that another one lacks. If GitHub does not
/// say it, nobody knows.
pub fn is_ahead(tracer: &str, commit: &str, of: &str) -> Option<bool> {
    #[derive(Deserialize)]
    struct Answer {
        ahead_by: u64,
    }
    let address = format!("{COMPARE}{tracer}/compare/{of}...{commit}?per_page=1");
    let mut answer = agent(true).get(address).call().ok()?;
    // It lists all files that changed.
    let answer = answer
        .body_mut()
        .with_config()
        .limit(64 << 20)
        .read_to_vec()
        .ok()?;
    let answer: Answer = serde_json::from_slice(&answer).ok()?;
    Some(answer.ahead_by > 0)
}

/// Where updates come from.
#[derive(Clone, Debug)]
pub struct Source {
    files: String,
    key: Vec<u8>,
}

impl Source {
    pub fn new() -> Option<Self> {
        let key = for_tests("TRACERFORGE_UPDATE_KEY").unwrap_or_else(|| PUBLIC_KEY.into());
        let key = STANDARD.decode(key.trim()).ok();
        let key = key.filter(|key| key.len() == 32)?;
        let files = for_tests("TRACERFORGE_UPDATE_URL").unwrap_or_else(|| FILES.into());
        Some(Source { files, key })
    }

    fn agent(&self) -> ureq::Agent {
        agent(!self.files.starts_with("http://127.0.0.1:"))
    }

    /// The newest release, even if it is not newer than this program.
    pub fn newest(&self) -> Result<Release, String> {
        let agent = self.agent();
        let get = |name: &str| {
            let mut answer = agent.get(format!("{}{name}", self.files)).call()?;
            answer.body_mut().with_config().limit(MOST).read_to_vec()
        };
        let list = get("latest.json").map_err(text)?;
        let signature = get("latest.json.sig").map_err(text)?;
        self.read(&list, &signature)
    }

    fn read(&self, list: &[u8], signature: &[u8]) -> Result<Release, String> {
        let signature = STANDARD.decode(signature.trim_ascii()).map_err(|_| WRONG)?;
        let key = UnparsedPublicKey::new(&ED25519, &self.key);
        key.verify(list, &signature).map_err(|_| WRONG)?;
        serde_json::from_slice(list).map_err(text)
    }

    /// Downloads the installer into a folder, unless it is there already. `progress`
    /// gets the part that is done.
    pub fn download(
        &self,
        asset: &Asset,
        folder: &Path,
        progress: impl Fn(f64),
    ) -> Result<PathBuf, String> {
        if asset.sha256.len() != 64 || !asset.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("The checksum of the update is not one.".into());
        }
        fs::create_dir_all(folder).map_err(text)?;
        // TracerForge can be open twice, so nothing is taken from the address, and an
        // unfinished file never has the final name.
        let path = folder.join(format!("setup-{}.exe", asset.sha256.to_ascii_lowercase()));
        if check(&path, asset).is_ok() {
            return Ok(path);
        }
        clean(folder);
        let mut part = tempfile::NamedTempFile::new_in(folder).map_err(text)?;
        let mut answer = self.agent().get(&asset.url).call().map_err(text)?;
        // One more byte shows that it is too long.
        let mut body = answer.body_mut().as_reader().take(asset.size + 1);
        let mut buffer = vec![0; 1 << 18];
        let mut done = 0;
        loop {
            let count = body.read(&mut buffer).map_err(text)?;
            if count == 0 {
                break;
            }
            part.write_all(&buffer[..count]).map_err(text)?;
            done += count as u64;
            progress(done as f64 / asset.size.max(1) as f64);
        }
        part.as_file().sync_all().map_err(text)?;
        check(part.path(), asset)?;
        // Windows cannot run a file that is still open.
        part.into_temp_path().persist(&path).map_err(text)?;
        Ok(path)
    }
}

/// Whether a file is the one that the signed list describes.
fn check(path: &Path, asset: &Asset) -> Result<(), String> {
    let mut file = File::open(path).map_err(text)?;
    let mut sum = Context::new(&SHA256);
    let mut buffer = vec![0; 1 << 18];
    loop {
        match file.read(&mut buffer).map_err(text)? {
            0 => break,
            count => sum.update(&buffer[..count]),
        }
    }
    let sum = sum.finish();
    let sum: String = sum
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let has_size = file.metadata().is_ok_and(|about| about.len() == asset.size);
    match has_size && sum.eq_ignore_ascii_case(&asset.sha256) {
        true => Ok(()),
        false => Err("The download is damaged.".into()),
    }
}

/// Deletes old installers and unfinished downloads.
fn clean(folder: &Path) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        let time = file.metadata().and_then(|about| about.modified());
        let age = time.map(|time| SystemTime::now().duration_since(time).unwrap_or_default());
        if age.is_ok_and(|age| age > OLD) {
            let _ = fs::remove_file(file.path());
        }
    }
}

/// Starts the installer. This program has to end then.
pub fn install(path: &Path, asset: &Asset, opens_again: bool) -> Result<(), String> {
    // The download can be from days ago.
    check(path, asset)?;
    let mut command = Command::new(path);
    command.arg("/UPDATE");
    if opens_again {
        command.arg("/RELAUNCH");
    }
    command.spawn().map_err(text)?;
    Ok(())
}

/// Where the filters, tools and Python of this version are. The installer gives each
/// version its own folder, so that nothing is replaced while another window works with it.
pub fn parts(program: &Path) -> PathBuf {
    let own = program.join("versions").join(VERSION);
    if own.is_dir() {
        own
    } else {
        program.to_owned()
    }
}

/// Deletes the versions before this one, once no window uses them.
pub fn clean_replaced(program: &Path) {
    let entries = |folder: &Path| fs::read_dir(folder).into_iter().flatten().flatten();
    let mut is_used = false;
    for file in entries(program) {
        if file.file_name().to_string_lossy().starts_with("replaced-") {
            // Windows refuses this while the program runs.
            is_used |= fs::remove_file(file.path()).is_err();
        }
    }
    // Not while an installer is at work: it has a folder with another name.
    let versions = program.join("versions");
    if is_used || !versions.join(VERSION).is_dir() {
        return;
    }
    for folder in entries(&versions) {
        let name = folder.file_name();
        let is_older = name.to_str().is_some_and(|name| is_newer(VERSION, name));
        if is_older || name.to_string_lossy().starts_with("replaced-") {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

/// The lines that start with a dash.
pub fn own_notes() -> Vec<String> {
    let lines = NOTES.lines().filter_map(|line| line.strip_prefix("- "));
    lines.map(|line| line.trim().to_owned()).collect()
}

/// The numbers of a version, and whether it is a finished one ("1.0.0-rc1" is not).
fn numbers(version: &str) -> Option<([u64; 3], bool)> {
    let (core, is_final) = match version.split_once('-') {
        Some((core, _)) => (core, false),
        None => (version, true),
    };
    let numbers = core.split('.').map(|number| number.parse().ok());
    let numbers: Vec<u64> = numbers.collect::<Option<_>>()?;
    Some((numbers.try_into().ok()?, is_final))
}

pub fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(a), Some(b)) if a > b)
}

/// When a new version is installed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    /// Download it, and then ask.
    #[default]
    Ask,
    /// Download it, and install it when the window is closed.
    Close,
    /// Only tell that there is one.
    Tell,
}

/// What is kept between two runs.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Memo {
    /// Whether to look for updates every day.
    pub looks: bool,
    pub when: When,
    /// When it last looked, in milliseconds since 1970.
    pub looked: u64,
    /// The newest version at that time.
    pub found: String,
    /// The user does not want this one.
    pub skipped: String,
    /// The version that ran last.
    pub seen: String,
}

impl Default for Memo {
    fn default() -> Self {
        Memo {
            looks: true,
            when: When::Ask,
            looked: 0,
            found: String::new(),
            skipped: String::new(),
            seen: String::new(),
        }
    }
}

impl Memo {
    pub fn load(file: &Path) -> Self {
        serde_json::from_slice(&fs::read(file).unwrap_or_default()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    const SETUP: &[u8] = b"not really an installer";

    fn asset(url: &str) -> Asset {
        let sum = ring::digest::digest(&SHA256, SETUP);
        let sha256 = sum
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Asset {
            url: url.into(),
            size: SETUP.len() as u64,
            sha256,
        }
    }

    /// Answers every request with the file that has its name.
    fn serve(files: Vec<(&'static str, Vec<u8>)>) -> impl FnOnce(TcpListener) {
        move |listener| {
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut request = [0; 2048];
                    let count = stream.read(&mut request).unwrap();
                    let request = String::from_utf8_lossy(&request[..count]).into_owned();
                    let path = request.split(' ').nth(1).unwrap_or_default();
                    let file = files.iter().find(|(name, _)| path == format!("/{name}"));
                    let (state, body) = match file {
                        Some((_, body)) => ("200 OK", body.as_slice()),
                        None => ("404 Not Found", &b""[..]),
                    };
                    let head = format!(
                        "HTTP/1.1 {state}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(&[head.as_bytes(), body].concat());
                }
            });
        }
    }

    #[test]
    fn takes_only_signed_updates() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let files = format!("http://{}/", listener.local_addr().unwrap());
        let Asset { url, size, sha256 } = asset(&format!("{files}setup.exe"));
        let list = serde_json::json!({
            "version": "9.0.0",
            "tracers": { "av1-tracer": "5b92098" },
            "windows": { "url": url, "size": size, "sha256": sha256 },
        });
        let list = list.to_string().into_bytes();
        let signature = STANDARD.encode(pair.sign(&list)).into_bytes();
        serve(vec![
            ("latest.json", list.clone()),
            ("latest.json.sig", signature.clone()),
            ("setup.exe", SETUP.to_vec()),
            ("other.exe", b"not really an updater!!".to_vec()),
        ])(listener);

        let key = pair.public_key().as_ref().to_vec();
        let source = Source {
            files: files.clone(),
            key,
        };
        let release = source.newest().unwrap();
        assert!(is_newer(&release.version, VERSION));
        assert_eq!(release.tracers["av1-tracer"], "5b92098");

        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).unwrap();
        let key = other.public_key().as_ref().to_vec();
        let stranger = Source {
            files: files.clone(),
            key,
        };
        assert_eq!(stranger.newest(), Err(WRONG.into()));
        let mut changed = list;
        changed[13] = b'8';
        assert_eq!(source.read(&changed, &signature), Err(WRONG.into()));

        let folder = tempfile::tempdir().unwrap();
        let path = source
            .download(&release.windows, folder.path(), |_| {})
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), SETUP);
        // Now it is there, so the address does not matter.
        let gone = asset(&format!("{files}gone.exe"));
        assert_eq!(
            source.download(&gone, folder.path(), |_| {}),
            Ok(path.clone())
        );
        fs::write(&path, "damaged").unwrap();
        assert!(install(&path, &release.windows, true).is_err());
        let other = asset(&format!("{files}other.exe"));
        assert!(source.download(&other, folder.path(), |_| {}).is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "1.0.0-rc1"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("new", "0.1.0"));
        assert!(!own_notes().is_empty());
    }

    #[test]
    fn deletes_old_versions() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path();
        assert_eq!(parts(program), program);
        let versions = program.join("versions");
        for name in [VERSION, "0.0.1", "99.0.0", "new-99.1.0", "replaced-7"] {
            fs::create_dir_all(versions.join(name).join("tools")).unwrap();
        }
        fs::write(program.join("replaced-1.exe"), "").unwrap();
        assert_eq!(parts(program), versions.join(VERSION));
        clean_replaced(program);
        assert!(!program.join("replaced-1.exe").exists());
        let left = |name: &str| versions.join(name).exists();
        assert!(left(VERSION) && left("99.0.0") && left("new-99.1.0"));
        assert!(!left("0.0.1") && !left("replaced-7"));
    }
}
