use crate::api;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const PROJECT: &str = env!("CARGO_PKG_REPOSITORY");
const INSTALLER: &str = "RosterSetup.exe";
const SIZE_LIMIT: u64 = 200 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Update {
    pub version: String,
    url: String,
    hash: String,
}

pub enum Found {
    Newest,
    Newer(Update),
    Failed,
}

pub fn check(folder: PathBuf, done: impl FnOnce(Found) + Send + 'static) {
    std::thread::spawn(move || {
        let _ = fs::remove_dir_all(update_folder(&folder));
        let url = format!("{}/releases/latest", PROJECT.replace("https://github.com/", "https://api.github.com/repos/"));
        let found = match api::get(&api::agent(Duration::from_secs(20)), &url) {
            Some(release) => read(&release),
            None => Found::Failed,
        };
        done(found);
    });
}

pub fn download(update: Update, folder: PathBuf, done: impl FnOnce(Option<PathBuf>) + Send + 'static) {
    std::thread::spawn(move || done(fetch(&update, &folder)));
}

pub fn install(installer: &Path) -> bool {
    Command::new(installer).args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]).spawn().is_ok()
}

fn update_folder(folder: &Path) -> PathBuf {
    folder.join("update")
}

fn read(release: &Value) -> Found {
    let Some(version) = release["tag_name"].as_str().map(|tag| tag.trim_start_matches('v')) else {
        return Found::Failed;
    };
    if !is_newer(version, VERSION) {
        return Found::Newest;
    }
    match installer_of(release) {
        Some((url, hash)) => Found::Newer(Update {
            version: version.to_string(),
            url,
            hash,
        }),
        None => Found::Failed,
    }
}

fn installer_of(release: &Value) -> Option<(String, String)> {
    let asset = release["assets"].as_array()?.iter().find(|asset| asset["name"] == INSTALLER)?;
    let url = asset["browser_download_url"].as_str()?;
    let hash = asset["digest"].as_str()?.strip_prefix("sha256:")?;
    let ours = url.starts_with(&format!("{PROJECT}/releases/download/"));
    ours.then(|| (url.to_string(), hash.to_lowercase()))
}

fn is_newer(version: &str, current: &str) -> bool {
    match (numbers(version), numbers(current)) {
        (Some(version), Some(current)) => version > current,
        _ => false,
    }
}

fn numbers(version: &str) -> Option<Vec<u64>> {
    let parts: Vec<u64> = version.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    (parts.len() == 3).then_some(parts)
}

fn fetch(update: &Update, folder: &Path) -> Option<PathBuf> {
    let folder = update_folder(folder);
    fs::create_dir_all(&folder).ok()?;
    let path = folder.join(INSTALLER);
    let reply = api::agent(Duration::from_secs(15 * 60)).get(&update.url).call().ok()?;
    let source = reply.into_body().into_with_config().limit(SIZE_LIMIT).reader();
    let hash = copy(source, File::create(&path).ok()?)?;
    if hash != update.hash {
        let _ = fs::remove_file(&path);
        return None;
    }
    Some(path)
}

fn copy(mut source: impl Read, mut target: impl Write) -> Option<String> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = source.read(&mut buffer).ok()?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        target.write_all(&buffer[..count]).ok()?;
    }
    Some(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, url: &str) -> Value {
        json!({ "tag_name": tag, "assets": [
            { "name": "notes.txt", "browser_download_url": "https://example.com/notes.txt" },
            { "name": INSTALLER, "browser_download_url": url, "digest": "sha256:ABC123" },
        ]})
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("1.10.0", "1.9.9"));
        assert!(is_newer("2.0.0", "1.9.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(!is_newer("0.9.0", "1.0.0"));
        assert!(!is_newer("next", "1.0.0"));
    }

    #[test]
    fn finds_the_installer() {
        let url = format!("{PROJECT}/releases/download/v99.0.0/{INSTALLER}");
        let Found::Newer(update) = read(&release("v99.0.0", &url)) else {
            panic!("no update found");
        };
        assert_eq!((update.version.as_str(), update.url, update.hash.as_str()), ("99.0.0", url.clone(), "abc123"));
        assert!(matches!(read(&release("v0.0.1", &url)), Found::Newest));
    }

    #[test]
    fn refuses_other_downloads() {
        let other = release("v99.0.0", "https://example.com/RosterSetup.exe");
        assert!(matches!(read(&other), Found::Failed));
        assert!(matches!(read(&json!({ "message": "Not Found" })), Found::Failed));
    }

    #[test]
    fn hashes_while_copying() {
        let mut copied = Vec::new();
        let hash = copy(&b"abc"[..], &mut copied).unwrap();
        assert_eq!(copied, b"abc");
        assert_eq!(hash, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
