//! Reading files for the file browser (`ui/files.rs`): what kind each one is, and its contents as
//! something to show. PDF pages are drawn by hayro (`pdf.rs`); Word, OpenDocument and PowerPoint
//! files are zips of XML (`office.rs`); RTF is read by `rtf.rs`; spreadsheets by calamine and
//! CSV by the csv crate (`sheet.rs`); Markdown by the editor's own parser. Everything here runs
//! off the UI thread and has limits, since any file on the computer can be opened: whole files
//! are read only up to a size, zip entries only up to a size, and a reader that panics on a
//! broken file only fails that file.

pub mod office;
pub mod pdf;
pub mod rtf;
#[doc(hidden)]
pub mod samples;
pub mod sheet;

use std::io::Read;
use std::path::Path;

use egui::ColorImage;
use note_core::doc::{BlockType, NewBlock};
use note_core::import::archive::decode_text;

/// What a file is, by its name (and, for names that don't say, by its first bytes).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Pdf,
    /// Word and OpenDocument text (`.doc`, Word 97–2003, can't be read but looks like one).
    Word,
    Rtf,
    Sheet,
    Csv,
    /// PowerPoint and OpenDocument presentations.
    Deck,
    Markdown,
    Text,
    Image,
    Svg,
    Video,
    Audio,
    /// A program: never opened, from here or in another app.
    Program,
    Other,
}

const TEXT: &[&str] = &[
    "txt", "text", "log", "ini", "cfg", "conf", "toml", "yaml", "yml", "json", "jsonc", "jsonl", "ndjson", "xml", "html", "htm", "xhtml", "css", "scss", "sass", "less", "js", "mjs", "cjs", "ts", "tsx", "jsx", "rs", "py", "pyi", "rb", "go", "java", "kt", "kts", "swift", "c", "h", "cc", "cpp", "hpp", "hxx", "hh", "cxx", "cs", "m", "mm", "php", "pl", "pm", "lua", "r", "sql", "sh", "bash", "zsh", "fish", "csh", "ksh", "ps1", "psm1", "bat", "cmd", "tex", "bib", "srt", "vtt", "diff", "patch", "env", "gitignore", "gitattributes", "gitmodules", "dockerignore", "editorconfig", "dockerfile", "makefile", "cmake", "gradle", "properties", "csl", "org", "rst", "adoc", "asciidoc", "vue", "svelte", "dart", "zig", "nim", "ex", "exs", "erl", "hs", "ml", "mli", "clj", "cljs", "scala", "groovy", "nix", "tf", "hcl", "graphql", "gql", "proto", "sol", "wgsl", "glsl", "vert", "frag", "asm", "s", "jl", "el", "vim", "awk", "sed", "mdx", "lock",
];
/// Extensionless files and dotfiles that are plain text or code.
const TEXT_NAMES: &[&str] = &[
    "readme", "license", "licence", "makefile", "gnumakefile", "dockerfile", "containerfile", "changelog", "authors", "notice", "contributing", "gemfile", "rakefile", "procfile", "vagrantfile", "justfile", ".env", ".gitignore", ".gitattributes", ".gitmodules", ".dockerignore", ".editorconfig", ".bashrc", ".bash_profile", ".zshrc", ".zprofile", ".profile", ".vimrc", ".npmrc", ".yarnrc", ".prettierrc", ".eslintrc", ".clang-format",
];
const IMAGES: &[&str] = &["png", "jpg", "jpeg", "jfif", "gif", "webp", "bmp", "ico"];
const VIDEOS: &[&str] = &["mp4", "m4v", "mov", "webm", "mkv", "avi", "wmv", "mpg", "mpeg"];
const AUDIO: &[&str] = &["mp3", "wav", "flac", "ogg", "oga", "m4a", "aac", "opus", "wma"];
/// Programs, installers and packages: shown as such, never started.
const PROGRAMS: &[&str] = &["exe", "msi", "msp", "com", "scr", "cpl", "dll", "so", "dylib", "app", "appimage", "deb", "rpm", "apk", "dmg", "pkg", "jar"];
/// Files that run something when the computer opens them: scripts and shortcuts as well as
/// programs. They may be shown (as text, for scripts) but are never handed to another app.
const RUNNABLE: &[&str] = &[
    "bat", "cmd", "ps1", "psm1", "vbs", "vbe", "js", "jse", "mjs", "cjs", "wsf", "wsh", "hta", "lnk", "url", "reg", "inf", "msc", "command", "tool", "sh", "bash", "zsh", "fish", "csh", "ksh", "desktop", "run", "bin", "py", "pyw", "pyc", "pl", "rb", "scpt", "applescript", "workflow", "xpi",
];

fn ext(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).map(str::to_lowercase).unwrap_or_default()
}

impl Kind {
    /// The kind a file name says.
    pub fn of(name: &str) -> Kind {
        let e = ext(name);
        let lower = name.to_lowercase();
        match e.as_str() {
            "pdf" => Kind::Pdf,
            "docx" | "docm" | "dotx" | "dotm" | "doc" | "odt" | "ott" => Kind::Word,
            "rtf" => Kind::Rtf,
            "xlsx" | "xlsm" | "xlsb" | "xltx" | "xltm" | "xls" | "xla" | "ods" | "ots" => Kind::Sheet,
            "csv" | "tsv" => Kind::Csv,
            "pptx" | "pptm" | "ppsx" | "ppsm" | "potx" | "ppt" | "pps" | "odp" | "otp" => Kind::Deck,
            "md" | "markdown" | "mdown" | "mkd" | "mkdn" => Kind::Markdown,
            "svg" => Kind::Svg,
            e if TEXT.contains(&e) => Kind::Text,
            e if IMAGES.contains(&e) => Kind::Image,
            e if VIDEOS.contains(&e) => Kind::Video,
            e if AUDIO.contains(&e) => Kind::Audio,
            e if PROGRAMS.contains(&e) => Kind::Program,
            _ if TEXT_NAMES.contains(&lower.as_str()) || lower.starts_with(".env.") => Kind::Text,
            _ => Kind::Other,
        }
    }

    /// What to call it ("PDF", "Spreadsheet"…).
    pub fn label(self) -> &'static str {
        match self {
            Kind::Pdf => "PDF",
            Kind::Word => "Document",
            Kind::Rtf => "Rich text",
            Kind::Sheet => "Spreadsheet",
            Kind::Csv => "Table (CSV)",
            Kind::Deck => "Slide deck",
            Kind::Markdown => "Markdown",
            Kind::Text => "Text",
            Kind::Image | Kind::Svg => "Picture",
            Kind::Video => "Video",
            Kind::Audio => "Audio",
            Kind::Program => "Program",
            Kind::Other => "File",
        }
    }
}

/// Whether the computer would run something when asked to open the file, so Notes never asks it
/// to: programs, scripts and shortcuts by their names, and (elsewhere than Windows) other files
/// marked as programs. A document marked runnable (as on many USB sticks) is still a document.
pub fn is_runnable(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let e = ext(name);
    if PROGRAMS.contains(&e.as_str()) || RUNNABLE.contains(&e.as_str()) {
        return true;
    }
    #[cfg(unix)]
    if matches!(Kind::of(name), Kind::Other | Kind::Text) {
        use std::os::unix::fs::PermissionsExt;
        return std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0);
    }
    false
}

/// Whether the start of a file is text: no NUL bytes (unless it says it's UTF-16) and hardly any
/// other control characters.
pub fn looks_like_text(head: &[u8]) -> bool {
    if head.starts_with(b"\xFF\xFE") || head.starts_with(b"\xFE\xFF") {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    let odd = head.iter().filter(|&&b| b < 0x09 || (0x0E..0x20).contains(&b) && b != 0x1B).count();
    odd * 100 <= head.len()
}

/// One stretch of text in one style.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub code: bool,
}

impl Run {
    pub fn plain(text: impl Into<String>) -> Run {
        Run { text: text.into(), ..Default::default() }
    }
}

/// The text of runs, without their styles.
pub fn plain(runs: &[Run]) -> String {
    runs.iter().map(|r| r.text.as_str()).collect()
}

/// A piece of a document, in reading order.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// Level 1 (largest) to 4.
    Heading(u8, Vec<Run>),
    Para {
        runs: Vec<Run>,
        /// How far in (list levels, indents).
        indent: u8,
        /// A list item's bullet or number ("•", "3.", "b)").
        marker: Option<String>,
        quote: bool,
    },
    Code(String),
    /// Rows of cells.
    Table(Vec<Vec<String>>),
    /// A picture: its place in the document's pictures.
    Picture(usize),
    Rule,
}

impl Part {
    pub fn para(runs: Vec<Run>) -> Part {
        Part::Para { runs, indent: 0, marker: None, quote: false }
    }
}

/// A document's parts, and the files of the pictures they show.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub parts: Vec<Part>,
    pub media: Vec<Vec<u8>>,
}

impl Doc {
    /// Adds a picture's file; returns its part.
    pub fn picture(&mut self, data: Vec<u8>) -> Part {
        self.media.push(data);
        Part::Picture(self.media.len() - 1)
    }

    /// The document's text, a line per part (for tests and searching).
    pub fn text(&self) -> String {
        let mut out = Vec::new();
        for part in &self.parts {
            match part {
                Part::Heading(_, runs) | Part::Para { runs, .. } => out.push(plain(runs)),
                Part::Code(text) => out.push(text.clone()),
                Part::Table(rows) => out.extend(rows.iter().map(|r| r.join(" | "))),
                Part::Picture(_) | Part::Rule => {}
            }
        }
        out.join("\n")
    }
}

/// A slide: its title, what's on it, and the speaker's notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slide {
    pub title: String,
    pub parts: Vec<Part>,
    pub notes: Vec<String>,
    pub hidden: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    pub slides: Vec<Slide>,
    pub media: Vec<Vec<u8>>,
}

/// Largest file read whole: PDFs and office files (zips) are read in one piece.
pub const MAX_FILE: u64 = 512 * 1024 * 1024;
/// Most of a text file shown.
pub const MAX_TEXT: u64 = 16 * 1024 * 1024;
/// Largest picture file decoded.
const MAX_PICTURE: u64 = 64 * 1024 * 1024;
/// Pictures inside a document are drawn at most this wide or tall…
const DOC_PICTURE_SIDE: u32 = 1600;
/// …and only this many of them.
const MAX_DOC_PICTURES: usize = 300;

/// A file's contents, ready to show.
pub enum Loaded {
    Pdf(pdf::Document),
    Doc { parts: Vec<Part>, pictures: Vec<Option<ColorImage>> },
    Deck { slides: Vec<Slide>, pictures: Vec<Option<ColorImage>> },
    Book(sheet::Book),
    /// Text and code (`cut`: only its start was read).
    Text { file: TextFile, cut: bool },
    /// Markdown: as a page, with its source to edit.
    Markdown { parts: Vec<Part>, pictures: Vec<Option<ColorImage>>, file: TextFile, cut: bool },
    /// A picture and its own size.
    Picture(ColorImage, [usize; 2]),
    /// Video and sound play in another app.
    Media,
    Program,
    /// Not something Notes can show.
    Unknown,
    Empty,
    Failed(String),
}

/// Reads a file for showing (slow: call it off the UI thread). `max_side` is the largest
/// picture the screen takes; `ctx` is repainted as PDF pages are drawn.
pub fn load(path: &Path, max_side: usize, ctx: &egui::Context) -> Loaded {
    let path = path.to_path_buf();
    let ctx = ctx.clone();
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || load_inner(&path, max_side, &ctx))) {
        Ok(loaded) => loaded,
        Err(_) => Loaded::Failed("Notes couldn't read this file: it may be damaged.".into()),
    }
}

fn load_inner(path: &Path, max_side: usize, ctx: &egui::Context) -> Loaded {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return Loaded::Failed(io_message(&e)),
    };
    if meta.is_dir() {
        return Loaded::Unknown;
    }
    let kind = Kind::of(&name);
    match kind {
        Kind::Program => return Loaded::Program,
        Kind::Video | Kind::Audio => return Loaded::Media,
        _ => {}
    }
    if meta.len() == 0 {
        return match kind {
            Kind::Text => Loaded::Text { file: TextFile::empty(), cut: false },
            Kind::Markdown => Loaded::Markdown { parts: Vec::new(), pictures: Vec::new(), file: TextFile::empty(), cut: false },
            _ => Loaded::Empty,
        };
    }
    let whole = |limit: u64| -> Result<Vec<u8>, Loaded> {
        if meta.len() > limit {
            return Err(Loaded::Failed(format!("This file is too large to show here ({}).", size_label(meta.len()))));
        }
        std::fs::read(path).map_err(|e| Loaded::Failed(io_message(&e)))
    };
    let data = match kind {
        Kind::Text | Kind::Markdown | Kind::Csv | Kind::Other => match read_start(path, MAX_TEXT) {
            Ok(d) => d,
            Err(e) => return Loaded::Failed(io_message(&e)),
        },
        Kind::Image | Kind::Svg => match whole(MAX_PICTURE) {
            Ok(d) => d,
            Err(l) => return l,
        },
        _ => match whole(MAX_FILE) {
            Ok(d) => d,
            Err(l) => return l,
        },
    };
    let cut = data.len() as u64 >= MAX_TEXT && meta.len() > MAX_TEXT;
    match kind {
        Kind::Pdf => match pdf::Document::open(data, ctx) {
            Ok(doc) => Loaded::Pdf(doc),
            Err(e) => Loaded::Failed(e),
        },
        Kind::Word => match office::read_document(&data) {
            Ok(doc) => doc_loaded(doc),
            Err(e) => Loaded::Failed(e),
        },
        Kind::Rtf => doc_loaded(rtf::read(&data)),
        Kind::Deck => match office::read_deck(&data) {
            Ok(deck) => Loaded::Deck { pictures: pictures(&deck.media), slides: deck.slides },
            Err(e) => Loaded::Failed(e),
        },
        Kind::Sheet => match sheet::read_workbook(data) {
            Ok(book) => Loaded::Book(book),
            Err(e) => Loaded::Failed(e),
        },
        Kind::Csv => Loaded::Book(sheet::read_csv(&decode_text(&data), &name, cut)),
        Kind::Markdown => {
            let file = TextFile::decode(&data);
            let (parts, pictures) = markdown_parts(&file.text, path.parent());
            Loaded::Markdown { parts, pictures, file, cut }
        }
        Kind::Image => match picture(&data, max_side as u32) {
            Some((image, size)) => Loaded::Picture(image, size),
            None => Loaded::Failed("Notes couldn't read this picture: it may be damaged, too large, or of a kind Notes doesn't know.".into()),
        },
        Kind::Svg => match svg(&data, max_side.min(4096) as u32) {
            Some(image) => {
                let size = image.size;
                Loaded::Picture(image, size)
            }
            None => Loaded::Failed("Notes couldn't read this picture.".into()),
        },
        Kind::Text => Loaded::Text { file: TextFile::decode(&data), cut },
        Kind::Other if looks_like_text(&data[..data.len().min(8192)]) => Loaded::Text { file: TextFile::decode(&data), cut },
        _ => Loaded::Unknown,
    }
}

/// A Markdown file's text as a page: its parts and pictures (those beside it, in `dir`).
pub fn markdown_parts(text: &str, dir: Option<&Path>) -> (Vec<Part>, Vec<Option<ColorImage>>) {
    let doc = markdown(text, dir);
    let pictures = pictures(&doc.media);
    (doc.parts, pictures)
}

/// How a text file's bytes were read, to write them back the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// UTF-8, with or without a byte order mark.
    Utf8 { bom: bool },
    /// UTF-16, with its byte order mark.
    Utf16 { big_endian: bool },
    /// An older encoding: EUC-KR (Korean), else Windows-1252.
    Legacy(&'static encoding_rs::Encoding),
}

impl Encoding {
    /// Short name for the editor's status bar ("UTF-8", "EUC-KR"…).
    pub fn label(self) -> &'static str {
        match self {
            Encoding::Utf8 { bom: false } => "UTF-8",
            Encoding::Utf8 { bom: true } => "UTF-8 BOM",
            Encoding::Utf16 { big_endian: false } => "UTF-16 LE",
            Encoding::Utf16 { big_endian: true } => "UTF-16 BE",
            Encoding::Legacy(enc) => enc.name(),
        }
    }
}

/// A text file's contents, with `\n` line breaks, and how it was written.
#[derive(Clone, Debug)]
pub struct TextFile {
    pub text: String,
    pub encoding: Encoding,
    /// Its lines end with `\r\n`.
    pub crlf: bool,
}

impl TextFile {
    /// An empty UTF-8 file, ready to be typed into.
    pub fn empty() -> TextFile {
        TextFile { text: String::new(), encoding: Encoding::Utf8 { bom: false }, crlf: false }
    }
    /// Reads text as imports do (`decode_text`), remembering the encoding and line breaks.
    pub fn decode(data: &[u8]) -> TextFile {
        let (text, encoding) = if let Some(rest) = data.strip_prefix(b"\xEF\xBB\xBF") {
            (String::from_utf8_lossy(rest).into_owned(), Encoding::Utf8 { bom: true })
        } else if data.starts_with(b"\xFF\xFE") {
            (encoding_rs::UTF_16LE.decode(data).0.into_owned(), Encoding::Utf16 { big_endian: false })
        } else if data.starts_with(b"\xFE\xFF") {
            (encoding_rs::UTF_16BE.decode(data).0.into_owned(), Encoding::Utf16 { big_endian: true })
        } else if let Ok(s) = std::str::from_utf8(data) {
            (s.to_owned(), Encoding::Utf8 { bom: false })
        } else {
            let (s, _, bad) = encoding_rs::EUC_KR.decode(data);
            if bad { (encoding_rs::WINDOWS_1252.decode(data).0.into_owned(), Encoding::Legacy(encoding_rs::WINDOWS_1252)) } else { (s.into_owned(), Encoding::Legacy(encoding_rs::EUC_KR)) }
        };
        let crlf = text.find('\n').is_some_and(|i| i > 0 && text.as_bytes()[i - 1] == b'\r');
        let text = if crlf { text.replace("\r\n", "\n") } else { text };
        TextFile { text, encoding, crlf }
    }

    /// `text` as this file's bytes: its line breaks and encoding. When the encoding can't hold
    /// some character, UTF-8 instead (and true).
    pub fn encode(&self, text: &str) -> (Vec<u8>, bool) {
        let text = text.replace("\r\n", "\n");
        let text = if self.crlf { text.replace('\n', "\r\n") } else { text };
        match self.encoding {
            Encoding::Utf8 { bom } => ([if bom { &b"\xEF\xBB\xBF"[..] } else { b"" }, text.as_bytes()].concat(), false),
            Encoding::Utf16 { big_endian } => {
                let mut out = if big_endian { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
                for unit in text.encode_utf16() {
                    out.extend(if big_endian { unit.to_be_bytes() } else { unit.to_le_bytes() });
                }
                (out, false)
            }
            Encoding::Legacy(encoding) => match encoding.encode(&text) {
                (_, _, true) => (text.into_bytes(), true),
                (bytes, _, false) => (bytes.into_owned(), false),
            },
        }
    }
}

fn doc_loaded(doc: Doc) -> Loaded {
    let pictures = pictures(&doc.media);
    Loaded::Doc { parts: doc.parts, pictures }
}

/// The start of a file, up to `limit` bytes.
fn read_start(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    std::fs::File::open(path)?.take(limit).read_to_end(&mut out)?;
    Ok(out)
}

/// What went wrong reading a file, in words.
pub fn io_message(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "This file isn't there any more.".into(),
        std::io::ErrorKind::PermissionDenied => "You don't have permission to open this file.".into(),
        _ => format!("Notes couldn't read this file: {e}"),
    }
}

/// "12 KB", "3.4 MB".
pub fn size_label(bytes: u64) -> String {
    match bytes {
        b if b < 1000 => format!("{b} bytes"),
        b if b < 1_000_000 => format!("{} KB", b.div_ceil(1000)),
        b if b < 1_000_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        b => format!("{:.1} GB", b as f64 / 1e9),
    }
}

/// The pictures of a document, each at most [`DOC_PICTURE_SIDE`] (ones that can't be read are
/// `None`, and left out).
fn pictures(media: &[Vec<u8>]) -> Vec<Option<ColorImage>> {
    media.iter().enumerate().map(|(i, data)| if i < MAX_DOC_PICTURES { picture(data, DOC_PICTURE_SIDE).map(|(image, _)| image) } else { None }).collect()
}

/// Decodes a picture, made smaller to fit `max_side`. Returns it and its own size.
pub fn picture(data: &[u8], max_side: u32) -> Option<(ColorImage, [usize; 2])> {
    if data.starts_with(b"<svg") || data.starts_with(b"<?xml") {
        let image = svg(data, max_side)?;
        let size = image.size;
        return Some((image, size));
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(1024 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    let size = [image.width() as usize, image.height() as usize];
    let max_side = max_side.max(1);
    let image = if image.width() > max_side || image.height() > max_side { image.resize(max_side, max_side, image::imageops::FilterType::Triangle) } else { image };
    let rgba = image.to_rgba8();
    Some((ColorImage::from_rgba_unmultiplied([rgba.width() as usize, rgba.height() as usize], rgba.as_raw()), size))
}

/// Draws an SVG picture at most `max_side` wide or tall (it isn't run: no scripts, no files
/// it names are read).
fn svg(data: &[u8], max_side: u32) -> Option<ColorImage> {
    use resvg::tiny_skia::{Pixmap, Transform};
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(data, &opt).ok()?;
    let size = tree.size();
    let scale = (max_side as f32 / size.width().max(size.height())).clamp(0.01, 4.0);
    let (w, h) = ((size.width() * scale).ceil().max(1.0) as u32, (size.height() * scale).ceil().max(1.0) as u32);
    let mut pixmap = Pixmap::new(w, h)?;
    resvg::render(&tree, Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(ColorImage::from_rgba_premultiplied([w as usize, h as usize], pixmap.data()))
}

/// A Markdown file's blocks as a document; pictures beside the file (by relative path) come along.
pub fn markdown(text: &str, dir: Option<&Path>) -> Doc {
    let mut doc = Doc::default();
    let blocks = note_core::doc::parse::markdown_to_blocks(text);
    add_blocks(&mut doc, &blocks, 0, dir);
    doc
}

fn runs_of(text: &note_core::rich::RichText) -> Vec<Run> {
    text.segments().map(|s| Run { text: s.text.to_owned(), bold: s.marks.bold, italic: s.marks.italic, underline: s.marks.underline || s.marks.link.is_some(), strike: s.marks.strike, code: s.marks.code || s.marks.math }).collect()
}

fn add_blocks(doc: &mut Doc, blocks: &[NewBlock], depth: u8, dir: Option<&Path>) {
    let mut number = 0;
    for b in blocks {
        number = if b.kind == BlockType::Numbered { number + 1 } else { 0 };
        let runs = runs_of(&b.text);
        let item = |marker: String| Part::Para { runs: runs.clone(), indent: depth, marker: Some(marker), quote: false };
        match b.kind {
            BlockType::Heading => doc.parts.push(Part::Heading(b.props.level.clamp(1, 4), runs)),
            BlockType::Bullet | BlockType::Toggle => doc.parts.push(item("•".into())),
            BlockType::Numbered => doc.parts.push(item(format!("{number}."))),
            BlockType::Todo => doc.parts.push(item(if b.props.checked { "☑".into() } else { "☐".into() })),
            BlockType::Quote | BlockType::Callout => doc.parts.push(Part::Para { runs, indent: depth, marker: None, quote: true }),
            BlockType::Code => doc.parts.push(Part::Code(b.text.as_str().to_owned())),
            BlockType::Equation => doc.parts.push(Part::Code(b.text.as_str().to_owned())),
            BlockType::Divider => doc.parts.push(Part::Rule),
            BlockType::Table => doc.parts.push(Part::Table(b.rows.iter().map(|r| r.iter().map(|c| c.as_str().to_owned()).collect()).collect())),
            BlockType::Image | BlockType::File => {
                let url = &b.props.url;
                let local = dir.filter(|_| !url.is_empty() && !url.contains("://") && !url.starts_with("data:")).map(|d| d.join(percent_decode(url)));
                match local.and_then(|p| std::fs::metadata(&p).ok().filter(|m| m.len() <= MAX_PICTURE).and_then(|_| std::fs::read(&p).ok())) {
                    Some(data) => {
                        let part = doc.picture(data);
                        doc.parts.push(part);
                    }
                    None => doc.parts.push(Part::para(vec![Run { text: if b.props.caption.is_empty() { url.clone() } else { b.props.caption.clone() }, italic: true, ..Default::default() }])),
                }
            }
            BlockType::Subpage | BlockType::Quiz | BlockType::Paragraph => doc.parts.push(Part::Para { runs, indent: depth, marker: None, quote: false }),
        }
        add_blocks(doc, &b.children, depth.saturating_add(1), dir);
    }
}

/// `%20` and the like in a link's path.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(b) = s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A path given to the app (on its command line): a file URL (`file:///…`, as some file
/// managers pass) becomes its path; others stay as they are.
pub fn path_of_arg(arg: &str) -> std::path::PathBuf {
    match arg.strip_prefix("file://") {
        // `file:///C:/x` on Windows; `file://host/x` names another computer, kept as it is.
        Some(rest) if rest.starts_with('/') => {
            let decoded = percent_decode(rest);
            if cfg!(windows) && decoded.get(2..3) == Some(":") { decoded[1..].into() } else { decoded.into() }
        }
        _ => arg.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_name() {
        assert_eq!(Kind::of("Lecture 3.PDF"), Kind::Pdf);
        assert_eq!(Kind::of("letter.docx"), Kind::Word);
        assert_eq!(Kind::of("old.doc"), Kind::Word);
        assert_eq!(Kind::of("budget.xlsx"), Kind::Sheet);
        assert_eq!(Kind::of("export.CSV"), Kind::Csv);
        assert_eq!(Kind::of("talk.pptx"), Kind::Deck);
        assert_eq!(Kind::of("notes.md"), Kind::Markdown);
        assert_eq!(Kind::of("main.rs"), Kind::Text);
        assert_eq!(Kind::of("README"), Kind::Text);
        assert_eq!(Kind::of(".gitignore"), Kind::Text);
        assert_eq!(Kind::of(".env"), Kind::Text);
        assert_eq!(Kind::of(".env.local"), Kind::Text);
        assert_eq!(Kind::of("app.tsx"), Kind::Text);
        assert_eq!(Kind::of("main.zig"), Kind::Text);
        assert_eq!(Kind::of("photo.JPG"), Kind::Image);
        assert_eq!(Kind::of("clip.mov"), Kind::Video);
        assert_eq!(Kind::of("setup.exe"), Kind::Program);
        assert_eq!(Kind::of("data.bin"), Kind::Other);
        assert_eq!(Kind::of("archive.tar.gz"), Kind::Other);
    }

    #[test]
    fn programs_and_scripts_are_never_handed_on() {
        for name in ["setup.exe", "install.MSI", "run.bat", "script.js", "tool.py", "go.sh", "Link.lnk", "x.desktop", "App.app"] {
            assert!(is_runnable(Path::new(name)), "{name}");
        }
        for name in ["paper.pdf", "budget.xlsx", "page.html", "picture.svg", "notes.txt"] {
            assert!(!is_runnable(Path::new(name)), "{name}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_file_marked_runnable_is_a_program_unless_it_is_a_document() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let run = |name: &str| {
            let path = dir.path().join(name);
            std::fs::write(&path, b"x").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        assert!(is_runnable(&run("tool")));
        assert!(is_runnable(&run("notes.txt")));
        // As every file on a USB stick may be.
        assert!(!is_runnable(&run("paper.pdf")));
        assert!(!is_runnable(&run("photo.png")));
    }

    #[test]
    fn text_is_told_from_binary() {
        assert!(looks_like_text(b"hello\nworld\t1\r\n"));
        assert!(looks_like_text("안녕하세요".as_bytes()));
        assert!(looks_like_text(b"\xFF\xFEh\0i\0"));
        assert!(!looks_like_text(b"PK\x03\x04\0\0\x08\0"));
        assert!(!looks_like_text(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10]));
        assert!(looks_like_text(b"\x1b[31mred\x1b[0m"), "terminal colours are text");
    }

    #[test]
    fn file_urls_become_paths() {
        assert_eq!(path_of_arg("/home/kim/a b.pdf"), std::path::PathBuf::from("/home/kim/a b.pdf"));
        if !cfg!(windows) {
            assert_eq!(path_of_arg("file:///home/kim/a%20b%20%ED%95%9C.pdf"), std::path::PathBuf::from("/home/kim/a b 한.pdf"));
        }
        assert_eq!(path_of_arg("report.pdf"), std::path::PathBuf::from("report.pdf"));
    }

    #[test]
    fn markdown_becomes_parts_with_its_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let mut png = Vec::new();
        image::RgbaImage::from_pixel(3, 2, image::Rgba([200, 0, 0, 255])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        std::fs::write(dir.path().join("red dot.png"), &png).unwrap();
        let doc = markdown("# Trip\n\nSome **bold** text.\n\n1. one\n2. two\n\n![](red%20dot.png)\n\n![missing](gone.png)\n", Some(dir.path()));
        assert_eq!(doc.parts[0], Part::Heading(1, vec![Run::plain("Trip")]));
        let Part::Para { runs, .. } = &doc.parts[1] else { panic!("{:?}", doc.parts[1]) };
        assert!(runs.iter().any(|r| r.bold && r.text == "bold"));
        assert!(matches!(&doc.parts[3], Part::Para { marker: Some(m), .. } if m == "2."));
        assert_eq!(doc.media, vec![png]);
        assert!(doc.parts.contains(&Part::Picture(0)));
        assert!(doc.text().contains("missing"), "a picture that isn't there shows its caption");
        let pics = pictures(&doc.media);
        assert_eq!(pics[0].as_ref().unwrap().size, [3, 2]);
    }

    #[test]
    fn files_load_by_kind() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let write = |name: &str, data: &[u8]| {
            let p = dir.path().join(name);
            std::fs::write(&p, data).unwrap();
            p
        };
        assert!(matches!(load(&write("a.txt", "안녕".as_bytes()), 1024, &ctx), Loaded::Text { ref file, cut: false } if file.text == "안녕"));
        // EUC-KR, as older Korean files are.
        assert!(matches!(load(&write("b.txt", &encoding_rs::EUC_KR.encode("한글").0), 1024, &ctx), Loaded::Text { ref file, .. } if file.text == "한글" && file.encoding == Encoding::Legacy(encoding_rs::EUC_KR)));
        assert!(matches!(load(&write("empty.docx", b""), 1024, &ctx), Loaded::Empty));
        assert!(matches!(load(&write("empty.txt", b""), 1024, &ctx), Loaded::Text { ref file, cut: false } if file.text.is_empty()));
        assert!(matches!(load(&write("empty.rs", b""), 1024, &ctx), Loaded::Text { ref file, cut: false } if file.text.is_empty()));
        assert!(matches!(load(&write("empty.md", b""), 1024, &ctx), Loaded::Markdown { ref file, ref parts, cut: false, .. } if file.text.is_empty() && parts.is_empty()));
        assert!(matches!(load(&write(".env", b""), 1024, &ctx), Loaded::Text { ref file, cut: false } if file.text.is_empty()));
        assert!(matches!(load(&write("noext", b"plain words"), 1024, &ctx), Loaded::Text { .. }));
        assert!(matches!(load(&write("blob.dat", &[0, 1, 2, 3]), 1024, &ctx), Loaded::Unknown));
        assert!(matches!(load(&write("setup.exe", b"MZ"), 1024, &ctx), Loaded::Program));
        assert!(matches!(load(&write("clip.mp4", b"...."), 1024, &ctx), Loaded::Media));
        assert!(matches!(load(&dir.path().join("gone.pdf"), 1024, &ctx), Loaded::Failed(ref e) if e == "This file isn't there any more."));
        assert!(matches!(load(&write("broken.docx", b"PK not really"), 1024, &ctx), Loaded::Failed(_)));
        assert!(matches!(load(&write("broken.pdf", b"%PDF-1.4 nothing"), 1024, &ctx), Loaded::Failed(_)));
        assert!(matches!(load(&write("broken.png", b"\x89PNG nothing"), 1024, &ctx), Loaded::Failed(_)));
        assert!(matches!(load(&write("old.doc", b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1 rest"), 1024, &ctx), Loaded::Failed(ref e) if e.contains("97")));
    }

    #[test]
    fn text_is_written_back_as_it_was() {
        // Encoding, byte order mark and line breaks all survive an edit.
        let cases: Vec<Vec<u8>> = vec![
            b"one\ntwo\n".to_vec(),
            b"one\r\ntwo\r\n".to_vec(),
            [&b"\xEF\xBB\xBF"[..], "한글\n".as_bytes()].concat(),
            encoding_rs::EUC_KR.encode("한글 메모\r\n").0.into_owned(),
            [vec![0xFF, 0xFE], "日本\n".encode_utf16().flat_map(u16::to_le_bytes).collect()].concat(),
            [vec![0xFE, 0xFF], "中文\n".encode_utf16().flat_map(u16::to_be_bytes).collect()].concat(),
        ];
        for data in cases {
            let file = TextFile::decode(&data);
            assert!(!file.text.contains('\r'), "{:?}", file.text);
            assert_eq!(file.encode(&file.text), (data.clone(), false), "{:?}", file.encoding);
        }
        // EUC-KR can't hold emoji: UTF-8 then, with CRLF kept.
        let file = TextFile::decode(&encoding_rs::EUC_KR.encode("한글\r\n").0);
        assert_eq!(file.encode("한글 😀\n"), ("한글 😀\r\n".as_bytes().to_vec(), true));
        assert_eq!(Encoding::Utf8 { bom: false }.label(), "UTF-8");
        assert_eq!(Encoding::Utf8 { bom: true }.label(), "UTF-8 BOM");
        assert_eq!(Encoding::Utf16 { big_endian: false }.label(), "UTF-16 LE");
        assert_eq!(Encoding::Utf16 { big_endian: true }.label(), "UTF-16 BE");
        assert_eq!(Encoding::Legacy(encoding_rs::EUC_KR).label(), "EUC-KR");
    }
}
