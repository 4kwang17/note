//! Reading what is imported: zip archives (zips inside them too, as Notion's large exports
//! have), loose files and folders, and text in whatever encoding it was saved in.

use std::io::Read;

use super::ImportFile;

/// Largest upload accepted, and the most it may unpack to.
pub const MAX_ARCHIVE: u64 = 1024 * 1024 * 1024;
pub const MAX_UNPACKED: u64 = 2 * 1024 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 10_000;
/// Zips inside zips are opened this deep.
const MAX_NESTING: usize = 2;

/// Why an upload couldn't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveError {
    /// Not a zip, or a damaged one.
    Unreadable(String),
    /// Over [`MAX_UNPACKED`] or [`MAX_ENTRIES`].
    TooLarge(String),
}

impl std::fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ArchiveError::Unreadable(m) | ArchiveError::TooLarge(m) => f.write_str(m),
        }
    }
}

/// A relative POSIX path without `..`, `.`, empty segments or a leading `/`; `None` for
/// anything that would leave the archive.
pub fn clean_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.split('/').any(|s| s == ".." || s == ".") || path.contains('\0') {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    if parts.first().is_some_and(|p| p.len() == 2 && p.ends_with(':')) {
        return None; // `C:/…`
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Files nobody means to import: macOS and Windows litter and hidden files and folders
/// (`.obsidian/`, `.git/`, `.trash/`…).
pub fn is_ignored(path: &str) -> bool {
    path.starts_with("__MACOSX/") || path.split('/').any(|s| s.starts_with('.') || s.eq_ignore_ascii_case("Thumbs.db") || s.eq_ignore_ascii_case("desktop.ini"))
}

fn is_zip(name: &str, data: &[u8]) -> bool {
    name.to_lowercase().ends_with(".zip") && data.starts_with(b"PK")
}

/// Running totals while unpacking.
#[derive(Default)]
struct Budget {
    bytes: u64,
    entries: usize,
}

impl Budget {
    fn take(&mut self, bytes: u64) -> Result<(), ArchiveError> {
        self.bytes += bytes;
        self.entries += 1;
        if self.bytes > MAX_UNPACKED {
            return Err(ArchiveError::TooLarge("The import unpacks to more than 2 GB".into()));
        }
        if self.entries > MAX_ENTRIES {
            return Err(ArchiveError::TooLarge("The import has more than 10,000 files".into()));
        }
        Ok(())
    }
}

/// The files of one upload, `name` being its path (a folder upload names each file by its
/// path inside the folder). A `.zip` is unpacked in its place; zips inside it too.
pub fn unpack(uploads: Vec<(String, Vec<u8>)>) -> Result<Vec<ImportFile>, ArchiveError> {
    let mut budget = Budget::default();
    let mut out = Vec::new();
    for (name, data) in uploads {
        let Some(path) = clean_path(&name) else { continue };
        add(&mut out, &mut budget, path, data, 0)?;
    }
    Ok(out)
}

fn add(out: &mut Vec<ImportFile>, budget: &mut Budget, path: String, data: Vec<u8>, depth: usize) -> Result<(), ArchiveError> {
    if !is_zip(&path, &data) || depth > MAX_NESTING {
        budget.take(data.len() as u64)?;
        out.push(ImportFile { path, data });
        return Ok(());
    }
    // The zip's files go where the zip was (Notion's `Export-…-Part-1.zip` inside the
    // download unpacks next to the others).
    let dir = path.rfind('/').map_or(String::new(), |i| format!("{}/", &path[..i]));
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(data)).map_err(|_| ArchiveError::Unreadable(format!("{} isn't a readable .zip file", file_name(&path))))?;
    if zip.len() > MAX_ENTRIES {
        return Err(ArchiveError::TooLarge("The import has more than 10,000 files".into()));
    }
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| ArchiveError::Unreadable(format!("{} is damaged", file_name(&path))))?;
        if entry.is_dir() {
            continue;
        }
        let Some(inner) = clean_path(&decode_name(entry.name_raw())) else { continue };
        let inner = format!("{dir}{inner}");
        if is_ignored(&inner) {
            continue;
        }
        let limit = MAX_UNPACKED.saturating_sub(budget.bytes) + 1;
        let mut buf = Vec::with_capacity(entry.size().min(16 * 1024 * 1024) as usize);
        entry.by_ref().take(limit).read_to_end(&mut buf).map_err(|_| ArchiveError::Unreadable(format!("{} is damaged", file_name(&path))))?;
        add(out, budget, inner, buf, depth + 1)?;
    }
    Ok(())
}

/// Zip entry names: UTF-8 (the flag or not), else the Korean and Western code pages old
/// Windows tools wrote.
fn decode_name(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            let (s, _, bad) = encoding_rs::EUC_KR.decode(raw);
            if bad { encoding_rs::WINDOWS_1252.decode(raw).0.into_owned() } else { s.into_owned() }
        }
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Text of a file: UTF-8 (with or without a byte order mark), UTF-16 with a byte order mark,
/// or else EUC-KR/CP949 (what Korean Windows and Excel save), falling back to Windows-1252.
pub fn decode_text(data: &[u8]) -> String {
    if let Some(rest) = data.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8_lossy(rest).into_owned();
    }
    if data.starts_with(b"\xFF\xFE") {
        return encoding_rs::UTF_16LE.decode(data).0.into_owned();
    }
    if data.starts_with(b"\xFE\xFF") {
        return encoding_rs::UTF_16BE.decode(data).0.into_owned();
    }
    if let Ok(s) = std::str::from_utf8(data) {
        return s.to_owned();
    }
    let (s, _, bad) = encoding_rs::EUC_KR.decode(data);
    if !bad {
        return s.into_owned();
    }
    encoding_rs::WINDOWS_1252.decode(data).0.into_owned()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut w = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, data) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    #[test]
    fn paths_stay_inside() {
        assert_eq!(clean_path("a/b.md").as_deref(), Some("a/b.md"));
        assert_eq!(clean_path("a\\b.md").as_deref(), Some("a/b.md"));
        assert_eq!(clean_path("../evil.md"), None);
        assert_eq!(clean_path("a/./b.md"), None);
        assert_eq!(clean_path("/etc/passwd"), None);
        assert_eq!(clean_path("C:/x.md"), None);
        assert_eq!(clean_path("a//b.md").as_deref(), Some("a/b.md"));
        assert!(is_ignored("__MACOSX/a.md"));
        assert!(is_ignored("Vault/.obsidian/app.json"));
        assert!(!is_ignored("Vault/Note.md"));
    }

    #[test]
    fn unpacks_zips_inside_zips_in_place() {
        let inner = zip_of(&[("Page 0123456789abcdef0123456789abcdef.md", b"# Page\n"), ("../escape.md", b"x")]);
        let outer = zip_of(&[("Export-1-Part-1.zip", &inner), ("__MACOSX/._x", b"x"), ("notes/a.md", b"a")]);
        let files = unpack(vec![("download.zip".into(), outer), ("loose.md".into(), b"b".to_vec())]).unwrap();
        let paths: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["Page 0123456789abcdef0123456789abcdef.md", "notes/a.md", "loose.md"]);
    }

    #[test]
    fn refuses_garbage_and_too_many_bytes() {
        assert!(matches!(unpack(vec![("x.zip".into(), b"PK nonsense".to_vec())]), Err(ArchiveError::Unreadable(_))));
        // Not a zip at all: kept as a file.
        assert_eq!(unpack(vec![("x.zip".into(), b"hello".to_vec())]).unwrap().len(), 1);
        let mut b = Budget::default();
        assert!(b.take(MAX_UNPACKED + 1).is_err());
    }

    #[test]
    fn decodes_common_encodings() {
        assert_eq!(decode_text("\u{feff}안녕".as_bytes()), "안녕");
        let (euc, _, _) = encoding_rs::EUC_KR.encode("이름,값\n사과,3");
        assert_eq!(decode_text(&euc), "이름,값\n사과,3");
        let utf16: Vec<u8> = [0xFF, 0xFE].into_iter().chain("hi".encode_utf16().flat_map(|u| u.to_le_bytes())).collect();
        assert_eq!(decode_text(&utf16), "hi");
        assert_eq!(decode_text(b"caf\xe9 \x80"), "café €");
    }
}
