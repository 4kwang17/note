//! Reading and writing a vault's files.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use note_core::import::archive::is_ignored;

/// What a file looked like when last seen, to read only files that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

impl Seen {
    pub fn of(meta: &std::fs::Metadata) -> Seen {
        Seen { modified: meta.modified().ok(), len: meta.len() }
    }
}

/// A file seen, as kept between runs: path, modified time (seconds and nanoseconds since
/// 1970) and length.
type SavedSeen<P> = (P, Option<(u64, u32)>, u64);

/// Files seen, as kept between runs ([`SavedSeen`]).
pub fn save_seen(seen: &HashMap<String, Seen>) -> Vec<u8> {
    let rows: Vec<SavedSeen<&str>> = seen
        .iter()
        .map(|(path, s)| (path.as_str(), s.modified.and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| (d.as_secs(), d.subsec_nanos())), s.len))
        .collect();
    serde_json::to_vec(&rows).unwrap_or_default()
}

/// What [`save_seen`] kept.
pub fn load_seen(data: &[u8]) -> Option<HashMap<String, Seen>> {
    let rows: Vec<SavedSeen<String>> = serde_json::from_slice(data).ok()?;
    Some(rows.into_iter().map(|(path, m, len)| (path, Seen { modified: m.map(|(s, n)| SystemTime::UNIX_EPOCH + std::time::Duration::new(s, n)), len })).collect())
}

/// The vault's files by POSIX path relative to its root: everything but hidden files and
/// folders (`.notes`, `.trash`, `.obsidian`…), which [`walk_meta`] reads instead (or, for the
/// gallery's `.gallery`, the app itself).
pub fn walk(root: &Path) -> io::Result<HashMap<String, Seen>> {
    let mut out = HashMap::new();
    walk_into(root, "", &mut out, &|rel| !is_ignored(rel))?;
    Ok(out)
}

/// The sidecars and other files under `.notes/`.
pub fn walk_meta(root: &Path) -> io::Result<HashMap<String, Seen>> {
    let mut out = HashMap::new();
    let meta = root.join(note_core::vault::META_DIR);
    if meta.is_dir() {
        walk_into(&meta, &format!("{}/", note_core::vault::META_DIR), &mut out, &|rel| !rel.ends_with(TMP_SUFFIX) && !rel.contains("/avatars/"))?;
    }
    Ok(out)
}

fn walk_into(dir: &Path, prefix: &str, out: &mut HashMap<String, Seen>, keep: &dyn Fn(&str) -> bool) -> io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        let rel = format!("{prefix}{name}");
        if !keep(&rel) {
            continue;
        }
        // Links are not followed: they may lead out of the vault or around in circles.
        let kind = entry.file_type()?;
        if kind.is_dir() {
            walk_into(&entry.path(), &format!("{rel}/"), out, keep)?;
        } else if kind.is_file() {
            out.insert(rel, Seen::of(&entry.metadata()?));
        }
    }
    Ok(())
}

const TMP_SUFFIX: &str = ".notes-tmp";

pub fn abs(root: &Path, rel: &str) -> PathBuf {
    rel.split('/').fold(root.to_path_buf(), |p, part| p.join(part))
}

/// Writes a file whole: to a hidden file beside it first, then moved into place, so other
/// apps never read half of it. Returns how it then looks.
pub fn write(root: &Path, rel: &str, data: &[u8]) -> io::Result<Seen> {
    let path = abs(root, rel);
    let dir = path.parent().unwrap_or(root);
    std::fs::create_dir_all(dir)?;
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("file");
    let tmp = dir.join(format!(".{name}{TMP_SUFFIX}"));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, &path)?;
    Ok(Seen::of(&std::fs::metadata(&path)?))
}

/// Moves a file, making the target's folder. Returns false when there was nothing to move.
pub fn rename(root: &Path, from: &str, to: &str) -> io::Result<bool> {
    let (src, dst) = (abs(root, from), abs(root, to));
    if !src.exists() {
        return Ok(false);
    }
    if let Some(dir) = dst.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::rename(&src, &dst)?;
    Ok(true)
}

/// Deletes a file; one that is already gone is fine.
pub fn remove(root: &Path, rel: &str) -> io::Result<()> {
    match std::fs::remove_file(abs(root, rel)) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Removes `rel_dir` and the folders above it while they are empty (never the root).
pub fn prune(root: &Path, rel_dir: &str) {
    let mut dir = rel_dir.trim_end_matches('/').to_owned();
    while !dir.is_empty() {
        let path = abs(root, &dir);
        // Only empty folders: `remove_dir` refuses others. A `.DS_Store` doesn't count.
        let _ = std::fs::remove_file(path.join(".DS_Store"));
        if std::fs::remove_dir(&path).is_err() {
            break;
        }
        dir = dir.rfind('/').map_or(String::new(), |i| dir[..i].to_owned());
    }
}

/// `rel`, or `rel` with ` (2)`, ` (3)`… before its extension when that is taken.
pub fn free_path(root: &Path, rel: &str) -> String {
    if !abs(root, rel).exists() {
        return rel.to_owned();
    }
    let (stem, ext) = match rel.rfind('.') {
        Some(dot) if dot > rel.rfind('/').map_or(0, |s| s + 1) => rel.split_at(dot),
        _ => (rel, ""),
    };
    (2..).map(|n| format!("{stem} ({n}){ext}")).find(|p| !abs(root, p).exists()).unwrap_or_else(|| rel.to_owned())
}

/// `base`, or `base (2)`, `base (3)`… when its file or its folder is taken.
pub fn free_base(root: &Path, base: &str) -> String {
    let taken = |b: &str| abs(root, &format!("{b}.md")).exists() || abs(root, b).exists();
    if !taken(base) {
        return base.to_owned();
    }
    (2..).map(|n| format!("{base} ({n})")).find(|b| !taken(b)).unwrap_or_else(|| base.to_owned())
}

pub fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_moves_and_prunes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        write(root, "a/b/Page.md", b"hi").unwrap();
        std::fs::create_dir_all(root.join(".notes/pages")).unwrap();
        std::fs::write(root.join(".notes/pages/x.json"), "{}").unwrap();
        std::fs::write(root.join(".obsidian"), "").unwrap();
        let files = walk(root).unwrap();
        assert_eq!(files.keys().collect::<Vec<_>>(), vec!["a/b/Page.md"]);
        assert!(walk_meta(root).unwrap().contains_key(".notes/pages/x.json"));
        assert_eq!(free_path(root, "a/b/Page.md"), "a/b/Page (2).md");
        assert!(rename(root, "a/b/Page.md", "c/Page.md").unwrap());
        prune(root, "a/b");
        assert!(!root.join("a").exists() && root.join("c/Page.md").exists());
        remove(root, "c/Page.md").unwrap();
        remove(root, "c/Page.md").unwrap();
    }
}
