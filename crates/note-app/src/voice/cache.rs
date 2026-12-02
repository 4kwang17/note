//! Saved speech. Only filenames and availability are needed to plan a reading.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::{ReadingSettings, Utterance};

const LIMIT: u64 = 1 << 30;
const VERSION: &str = "1";
static FILES: Mutex<()> = Mutex::new(());

/// Keep file scans and writes off the UI and network workers.
pub(super) async fn worker<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("voice cache worker")
}

pub(super) fn dir() -> PathBuf {
    crate::prefs::home().join("voice-cache")
}

pub(super) fn filename(settings: &ReadingSettings, u: &Utterance) -> String {
    let speed = format!("{:.2}", settings.speed);
    let accent = if u.lang == "en" { format!("{:.2}", settings.accent) } else { String::new() };
    let fields = [VERSION, &settings.voice, &u.lang, &speed, &accent, &u.text];
    let digest = Sha256::digest(serde_json::to_vec(&fields).expect("strings"));
    let hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    format!("{hex}.wav")
}

pub(super) fn touch(path: &Path) -> bool {
    let Ok(file) = File::options().read(true).write(true).open(path) else { return path.is_file() };
    let _ = file.set_modified(SystemTime::now());
    true
}

pub(super) fn load(path: &Path) -> io::Result<Vec<u8>> {
    let bytes = fs::read(path)?;
    touch(path);
    Ok(bytes)
}

pub(super) fn save(path: &Path, data: &[u8], cleared: &AtomicBool) -> io::Result<()> {
    let _files = FILES.lock().expect("voice cache");
    if cleared.load(Ordering::Acquire) {
        return Ok(());
    }
    let dir = path.parent().expect("voice-cache");
    fs::create_dir_all(dir)?;
    if !touch(path) {
        let temp = dir.join(format!("{}.tmp", uuid::Uuid::new_v4()));
        if let Err(e) = fs::write(&temp, data).and_then(|()| fs::rename(&temp, path)) {
            let _ = fs::remove_file(temp);
            return Err(e);
        }
    }
    prune(dir, LIMIT)?;
    Ok(())
}

/// Returns the remaining size, evicting oldest WAVs first. A zero limit clears the cache.
pub(super) fn prune(dir: &Path, limit: u64) -> io::Result<u64> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        result => result?,
    };
    let mut files = Vec::new();
    let mut bytes = 0;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        if limit == 0 && path.extension().is_some_and(|e| e == "tmp") { fs::remove_file(&path)?; }
        if path.extension().is_some_and(|e| e == "wav") {
            let meta = entry.metadata()?;
            bytes += meta.len();
            files.push((meta.modified()?, path, meta.len()));
        }
    }
    if bytes > limit || limit == 0 {
        files.sort_unstable();
        for (_, path, len) in files {
            if limit != 0 && bytes <= limit {
                break;
            }
            fs::remove_file(path)?;
            bytes -= len;
        }
    }
    Ok(bytes)
}

pub(super) fn size(clear: bool) -> io::Result<u64> {
    let _files = FILES.lock().expect("voice cache");
    prune(&dir(), if clear { 0 } else { u64::MAX })
}
