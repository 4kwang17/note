//! The Import dialog: pick (or drop) files or a folder, see what they hold, choose where the
//! pages go and whose health logs are yours, then import.
//!
//! Files are read and planned here first (with the same code the server uses), so the
//! preview shows what an import will make before anything is uploaded.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use egui::{Align, Color32, ComboBox, Key, Layout, RichText, Sense, Ui, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{Id, ImportOptions, ImportResult, MAX_UPLOAD_BYTES};
use note_core::import::archive::{MAX_ARCHIVE, clean_path, unpack};
use note_core::import::{ImportSource, PlanOptions, plan_import, reads_contents};

use crate::app::{Route, State};
use crate::theme::{bold, font};

/// What a set of files holds, from planning them.
#[derive(Clone, Debug, Default)]
pub struct Summary {
    pub source: ImportSource,
    pub pages: usize,
    pub files: usize,
    pub events: usize,
    /// Health log authors and how many rows each.
    pub health: Vec<(String, usize)>,
    pub warnings: Vec<String>,
}

pub struct Preview {
    /// "Export.zip", "Vault (folder)", "3 files".
    pub name: String,
    pub size: u64,
    pub uploads: Vec<(String, Vec<u8>)>,
    pub summary: Summary,
    /// Whose health logs are the caller's (`None`: none).
    pub health_member: Option<String>,
    pub events: bool,
}

pub enum Stage {
    Choose,
    Reading(String),
    Preview(Box<Preview>),
    Importing { name: String, size: u64, since: Instant },
    Done(ImportResult),
    Failed(String),
}

pub struct ImportDialog {
    /// Import inside this page instead of at the top of the workspace.
    pub parent: Option<Id>,
    pub stage: Stage,
}

/// Opens the dialog at its first step.
pub fn open(st: &mut State, parent: Option<Id>) {
    if st.workspace.is_some() {
        st.ui.import = Some(ImportDialog { parent, stage: Stage::Choose });
    }
}

/// Opens the dialog on files the person dropped or picked.
pub fn open_with(st: &mut State, parent: Option<Id>, paths: Vec<PathBuf>) {
    if st.workspace.is_none() || paths.is_empty() {
        return;
    }
    st.ui.import = Some(ImportDialog { parent, stage: Stage::Choose });
    read(st, paths);
}

/// Whether a dropped item is for the Import dialog (rather than a file to attach to a
/// page): a folder, or notes, a table, a calendar or an archive.
pub fn importable(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    path.is_dir() || matches!(ext.as_str(), "zip" | "md" | "markdown" | "txt" | "html" | "htm" | "csv" | "tsv" | "ics")
}

/// The importer's IANA time zone.
fn time_zone() -> Option<String> {
    iana_time_zone::get_timezone().ok()
}

/// Files to upload: each one's path in the import and its bytes.
pub type Uploads = Vec<(String, Vec<u8>)>;

/// The files of `paths` the import uses, named by their path relative to the folder holding
/// the picked items (a picked folder keeps its own name at the front), and what was left
/// out, in words. Notes, tables, calendars and archives are read first; other files only
/// when a page uses them and they're at most 10 MB (the server refuses larger ones), so
/// pictures, videos and the like beside the notes don't count toward the 1 GB. Hidden
/// files are left out, except that an Obsidian vault keeps a mark of its `.obsidian` folder.
pub fn collect(paths: &[PathBuf]) -> Result<(Uploads, Vec<String>), String> {
    if let [one] = paths
        && is_study_site(one)
    {
        return collect_study_site(one);
    }
    // (name, file and its size; `None` for the vault mark)
    let mut found: Vec<(String, Option<(PathBuf, u64)>)> = Vec::new();
    for path in paths {
        let base = path.parent().unwrap_or(Path::new(""));
        let mut stack = vec![path.clone()];
        while let Some(p) = stack.pop() {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            if p.is_dir() {
                if name.starts_with('.') && p != *path {
                    if name == ".obsidian" {
                        found.push((format!("{rel}/vault"), None));
                    }
                    continue;
                }
                let mut entries: Vec<PathBuf> = std::fs::read_dir(&p).map_err(|e| format!("Couldn't open {}: {e}", p.display()))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
                entries.sort();
                stack.extend(entries.into_iter().rev());
            } else if !name.starts_with('.') {
                let len = std::fs::metadata(&p).map_err(|e| format!("Couldn't read {}: {e}", p.display()))?.len();
                found.push((rel, Some((p, len))));
            }
        }
    }
    if found.is_empty() {
        return Err("There are no files to import there.".into());
    }

    let mut total = 0u64;
    let mut read = |p: &Path, len: u64| {
        total += len;
        if total > MAX_ARCHIVE {
            return Err("That's more than 1 GB of notes and the files they use. Try a smaller folder or fewer files.".to_owned());
        }
        std::fs::read(p).map_err(|e| format!("Couldn't read {}: {e}", p.display()))
    };
    // What planning reads; other files stand in empty to see which ones pages use.
    let mut uploads: Vec<(String, Vec<u8>)> = Vec::with_capacity(found.len());
    for (rel, file) in &found {
        let data = match file {
            Some((p, len)) if reads_contents(rel) => read(p, *len)?,
            _ => Vec::new(),
        };
        uploads.push((rel.clone(), data));
    }
    let files = unpack(uploads.clone()).map_err(|e| e.to_string())?;
    let used: HashSet<String> = plan_import(&files, &PlanOptions { zone: None, now: chrono::Utc::now(), vault: false }).assets.into_iter().collect();

    let (mut unused, mut large) = (Vec::new(), Vec::new());
    let mut out = Vec::with_capacity(uploads.len());
    for ((rel, file), upload) in found.iter().zip(uploads) {
        match file {
            Some((p, len)) if !reads_contents(rel) => {
                let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                if !clean_path(rel).is_some_and(|c| used.contains(&c)) {
                    unused.push(name);
                } else if *len > MAX_UPLOAD_BYTES {
                    large.push(name);
                } else {
                    out.push((rel.clone(), read(p, *len)?));
                }
            }
            _ => out.push(upload),
        }
    }
    let left_out = [(unused, "no page uses"), (large, "over 10 MB")].into_iter().filter(|(names, _)| !names.is_empty()).map(|(names, why)| left_out_line(&names, why)).collect();
    Ok((out, left_out))
}

/// Whether a folder is the study site: its units in `content/` (each with a `_unit.md`).
pub fn is_study_site(path: &Path) -> bool {
    std::fs::read_dir(path.join("content")).into_iter().flatten().flatten().any(|e| e.path().join("_unit.md").is_file())
}

/// Files under `dir` (recursively), as paths relative to it with `/`, sorted.
fn files_under(dir: &Path) -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if e.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(dir) {
                out.push((rel.to_string_lossy().replace('\\', "/"), p));
            }
        }
    }
    out.sort();
    out
}

/// The study site's lessons (`content/`) and the slide pictures they show, under the site
/// folder's name; nothing else of it (its tools and such). Its inline SVG diagrams
/// are drawn as pictures here, since the server stores no SVG (it could hold scripts).
fn collect_study_site(dir: &Path) -> Result<(Uploads, Vec<String>), String> {
    use note_core::import::study::{DIAGRAM, SLIDES_DIR};
    let root = format!("{}/", dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "study-site".into()));
    let mut fonts = resvg::usvg::fontdb::Database::new();
    fonts.load_font_data(crate::theme::GEIST.to_vec());
    fonts.load_system_fonts();
    let fonts = std::sync::Arc::new(fonts);
    let mut uploads: Uploads = Vec::new();
    let mut total = 0u64;
    for (rel, path) in files_under(&dir.join("content")).into_iter().filter(|(rel, _)| rel.ends_with(".md")) {
        let text = std::fs::read_to_string(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        let stem = rel.strip_suffix(".md").unwrap_or(&rel);
        let mut drawn = Vec::new();
        let text = draw_diagrams(&text, |k, svg| {
            let png = draw_svg(svg, &fonts)?;
            let name = format!("diagrams/{stem}-{}.png", k + 1);
            drawn.push((format!("{root}{name}"), png));
            Some(format!("{DIAGRAM}{name}"))
        });
        total += text.len() as u64;
        uploads.push((format!("{root}content/{rel}"), text.into_bytes()));
        for (name, png) in drawn {
            total += png.len() as u64;
            uploads.push((name, png));
        }
    }
    // The slides the lessons show: planning tells which.
    let slides: Vec<(String, PathBuf)> = files_under(&dir.join(SLIDES_DIR)).into_iter().map(|(rel, p)| (format!("{root}{SLIDES_DIR}/{rel}"), p)).collect();
    let mut planned = uploads.clone();
    planned.extend(slides.iter().map(|(name, _)| (name.clone(), Vec::new())));
    let files: Vec<note_core::import::ImportFile> = planned.into_iter().map(|(path, data)| note_core::import::ImportFile { path, data }).collect();
    let used: HashSet<String> = plan_import(&files, &PlanOptions::default()).assets.into_iter().collect();
    for (name, path) in slides.into_iter().filter(|(name, _)| used.contains(name)) {
        let data = std::fs::read(&path).map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        total += data.len() as u64;
        if total > MAX_ARCHIVE {
            return Err("That's more than 1 GB of lessons and pictures.".into());
        }
        uploads.push((name, data));
    }
    if uploads.is_empty() {
        return Err("There are no lessons in the study site's content folder.".into());
    }
    Ok((uploads, Vec::new()))
}

/// Replaces each `<svg>…</svg>` in Markdown with a picture of it: `draw` gets its number and
/// text and returns the picture's link (`None` leaves the SVG as it was).
fn draw_diagrams(md: &str, mut draw: impl FnMut(usize, &str) -> Option<String>) -> String {
    let mut out = String::with_capacity(md.len());
    let mut rest = md;
    let mut k = 0;
    while let Some(i) = rest.find("<svg") {
        let Some(end) = rest[i..].find("</svg>").map(|j| i + j + "</svg>".len()) else { break };
        let svg = &rest[i..end];
        out.push_str(&rest[..i]);
        match draw(k, svg) {
            Some(link) => {
                let caption = attr(svg, "aria-label").unwrap_or_default();
                out.push_str(&format!("![{}]({link})", note_core::doc::markdown::escape_link_text(&caption)));
            }
            None => out.push_str(svg),
        }
        k += 1;
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// An attribute of an SVG's opening tag, with `&quot;` and the like decoded.
fn attr(svg: &str, name: &str) -> Option<String> {
    let open = &svg[..svg.find('>')?];
    let at = open.find(&format!("{name}=\""))? + name.len() + 2;
    let value = &open[at..at + open[at..].find('"')?];
    Some(value.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&"))
}

/// An SVG diagram as a PNG at twice its size, on white with a margin like the slides, its
/// `currentColor` (the site's text colour) near-black.
fn draw_svg(svg: &str, fonts: &std::sync::Arc<resvg::usvg::fontdb::Database>) -> Option<Vec<u8>> {
    use resvg::tiny_skia::{Color, Pixmap, Transform};
    let svg = svg.replace("currentColor", "#27272a");
    let opt = resvg::usvg::Options { font_family: "Geist".into(), fontdb: fonts.clone(), ..Default::default() };
    let tree = resvg::usvg::Tree::from_str(&svg, &opt).ok()?;
    let (scale, pad) = (2.0, 24.0);
    let size = tree.size();
    let (w, h) = ((size.width() * scale + 2.0 * pad).ceil() as u32, (size.height() * scale + 2.0 * pad).ceil() as u32);
    let mut pixmap = Pixmap::new(w, h)?;
    pixmap.fill(Color::WHITE);
    resvg::render(&tree, Transform::from_scale(scale, scale).post_translate(pad, pad), &mut pixmap.as_mut());
    pixmap.encode_png().ok()
}

/// "2 files no page uses were left out: a.png, b.pdf".
fn left_out_line(names: &[String], why: &str) -> String {
    let more = if names.len() > 3 { format!(" and {} more", names.len() - 3) } else { String::new() };
    let count = if names.len() == 1 { "1 file".to_owned() } else { format!("{} files", names.len()) };
    format!("{count} {why} {} left out: {}{more}", if names.len() == 1 { "was" } else { "were" }, names[..names.len().min(3)].join(", "))
}

/// What the uploads would make.
pub fn summarize(uploads: &[(String, Vec<u8>)], zone: Option<&str>) -> Result<Summary, String> {
    let files = unpack(uploads.to_vec()).map_err(|e| e.to_string())?;
    let zone = zone.and_then(note_core::import::zone);
    let plan = plan_import(&files, &PlanOptions { zone, now: chrono::Utc::now(), vault: false });
    if plan.is_empty() {
        return Err("Nothing to import was found: no notes, tables or calendar events.".into());
    }
    Ok(Summary { source: plan.source, pages: plan.pages.len(), files: plan.assets.len(), events: plan.events.len(), health: plan.health_members(), warnings: plan.warnings })
}

/// The member to suggest as "me": named like me, or the only one.
fn suggested_member(st: &State, members: &[(String, usize)]) -> Option<String> {
    let me = st.me.as_ref()?;
    let mine = [me.display_name().to_lowercase(), me.email.to_lowercase()];
    members.iter().find(|(n, _)| mine.contains(&n.trim().to_lowercase())).or(if members.len() == 1 { members.first() } else { None }).map(|(n, _)| n.clone())
}

fn display_name(paths: &[PathBuf]) -> String {
    match paths {
        [one] => {
            let name = one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if one.is_dir() { format!("{name} (folder)") } else { name }
        }
        many => format!("{} items", many.len()),
    }
}

/// Reads and plans the files in the background, then shows the preview.
fn read(st: &mut State, paths: Vec<PathBuf>) {
    let name = display_name(&paths);
    if let Some(d) = &mut st.ui.import {
        d.stage = Stage::Reading(name.clone());
    }
    let poster = st.net.poster();
    let zone = time_zone();
    std::thread::spawn(move || {
        let result = collect(&paths).and_then(|(uploads, left_out)| {
            let mut summary = summarize(&uploads, zone.as_deref())?;
            summary.warnings.extend(left_out);
            Ok((uploads, summary))
        });
        poster.post(move |st| {
            let suggested = result.as_ref().ok().and_then(|(_, s)| suggested_member(st, &s.health));
            let Some(d) = &mut st.ui.import else { return };
            if !matches!(d.stage, Stage::Reading(_)) {
                return;
            }
            d.stage = match result {
                Ok((uploads, summary)) => {
                    let size = uploads.iter().map(|(_, d)| d.len() as u64).sum();
                    let health_member = suggested;
                    let events = summary.events > 0;
                    Stage::Preview(Box::new(Preview { name, size, uploads, summary, health_member, events }))
                }
                Err(e) => Stage::Failed(e),
            };
        });
    });
}

/// Uploads the previewed files.
fn start(st: &mut State) {
    let Some(ws) = st.workspace else { return };
    let Some(d) = &mut st.ui.import else { return };
    let Stage::Preview(preview) = std::mem::replace(&mut d.stage, Stage::Choose) else { return };
    let preview = *preview;
    let options = ImportOptions { parent: d.parent, time_zone: time_zone(), health_member: Some(preview.health_member.clone().unwrap_or_default()), skip_events: !preview.events };
    d.stage = Stage::Importing { name: preview.name.clone(), size: preview.size, since: Instant::now() };
    let api = st.net.api.clone();
    let uploads = preview.uploads;
    let study = preview.summary.source == ImportSource::StudySite;
    st.net.spawn(async move { api.import(ws, uploads, &options).await }, move |st, res| {
        match res {
            Ok(r) => {
                if study {
                    study_look(st);
                }
                st.load_tree(false);
                st.ui.invalidate_all();
                if let Some(d) = &mut st.ui.import {
                    d.stage = Stage::Done(r);
                } else {
                    st.toast(result_line(&r));
                }
            }
            Err(e) => match &mut st.ui.import {
                Some(d) => d.stage = Stage::Failed(e.message),
                None => st.fail(e),
            },
        }
    });
}

/// After importing the study site: its look, unless it's on already.
fn study_look(st: &mut State) {
    if st.prefs.style == crate::theme::Style::Study {
        return;
    }
    st.prefs.style = crate::theme::Style::Study;
    if st.prefs.accent == crate::theme::Accent::Neutral {
        st.prefs.accent = crate::theme::Accent::Indigo;
    }
    st.apply_theme();
    st.prefs.save();
    st.toast("Switched to the study site's look (Settings → Appearance → Style)");
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// "48 pages, 3 files and 12 events".
fn list(parts: Vec<String>) -> String {
    match parts.len() {
        0 => "nothing".into(),
        1 => parts[0].clone(),
        n => format!("{} and {}", parts[..n - 1].join(", "), parts[n - 1]),
    }
}

/// What an import added, in a line.
pub fn result_line(r: &ImportResult) -> String {
    let mut parts = Vec::new();
    if r.pages > 0 {
        parts.push(count(r.pages, "page", "pages"));
    }
    if r.files > 0 {
        parts.push(count(r.files, "file", "files"));
    }
    if r.events > 0 {
        parts.push(count(r.events, "calendar event", "calendar events"));
    }
    if r.health > 0 {
        parts.push(count(r.health, "health log", "health logs"));
    }
    format!("Imported {}", list(parts))
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024).max(1))
    }
}

/// The sources, as tiles: icon, name, what to pick, how to get it, the picker.
struct SourceTile {
    icon: MaterialIcon,
    title: &'static str,
    detail: &'static str,
    pick: Pick,
}

#[derive(Clone, Copy)]
enum Pick {
    Files(&'static str, &'static [&'static str]),
    Folder,
    /// The study site's folder, found beside Notes or picked.
    StudySite,
}

const TILES: [SourceTile; 7] = [
    SourceTile { icon: ICON_DESCRIPTION, title: "Notes export", detail: "A workspace .zip: pages, files, calendar and health logs.", pick: Pick::Files("Export", &["zip"]) },
    SourceTile { icon: ICON_DATASET, title: "Notion", detail: "Its export .zip, as Markdown & CSV or as HTML.", pick: Pick::Files("Notion export", &["zip", "md", "csv", "html", "htm"]) },
    SourceTile { icon: ICON_FOLDER, title: "Obsidian vault or a folder", detail: "Notes, sub-folders, [[links]] and attachments.", pick: Pick::Folder },
    SourceTile { icon: ICON_ARTICLE, title: "Markdown, text or HTML", detail: "One or more .md, .txt or .html files, or a .zip of them.", pick: Pick::Files("Notes", &["md", "markdown", "txt", "html", "htm", "zip"]) },
    SourceTile { icon: ICON_TABLE_CHART, title: "CSV", detail: "A spreadsheet as a page with a table.", pick: Pick::Files("Spreadsheet", &["csv", "tsv"]) },
    SourceTile { icon: ICON_CALENDAR_MONTH, title: "Calendar (.ics)", detail: "Events from Google Calendar, Apple Calendar or Outlook.", pick: Pick::Files("Calendar", &["ics"]) },
    SourceTile { icon: ICON_SCHOOL, title: "Study site", detail: "Its lessons and quizzes, in the study site's look.", pick: Pick::StudySite },
];

fn pick(st: &mut State, how: Pick) {
    let paths: Vec<PathBuf> = match how {
        Pick::Files(label, exts) => rfd::FileDialog::new().add_filter(label, exts).pick_files().unwrap_or_default(),
        Pick::Folder => rfd::FileDialog::new().pick_folder().into_iter().collect(),
        Pick::StudySite => crate::open_with::study_site_dir().or_else(|| rfd::FileDialog::new().set_title("The study site's folder (with its content folder)").pick_folder()).into_iter().collect(),
    };
    if !paths.is_empty() {
        read(st, paths);
    }
}

fn tile(ui: &mut Ui, st: &State, t: &SourceTile) -> egui::Response {
    let p = st.palette;
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 52.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t.title));
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, p.hover);
    }
    let painter = ui.painter();
    painter.text(rect.left_center() + vec2(14.0, 0.0), egui::Align2::LEFT_CENTER, t.icon.codepoint, egui::FontId::new(22.0, t.icon.font_family()), p.muted);
    painter.text(egui::pos2(rect.left() + 48.0, rect.top() + 16.0), egui::Align2::LEFT_CENTER, t.title, bold(14.0), p.text);
    let detail = crate::editor::view::truncate(t.detail, ((width - 60.0) / 6.4) as usize);
    painter.text(egui::pos2(rect.left() + 48.0, rect.top() + 35.0), egui::Align2::LEFT_CENTER, detail, font(12.0), p.muted);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(t.detail)
}

/// Where the pages will go, in words.
fn destination(st: &State, parent: Option<Id>) -> String {
    match parent {
        Some(p) => format!("Inside “{}”", st.page_title(p)),
        None => format!("At the top of {}", st.current_workspace().map(|w| w.name.clone()).unwrap_or_else(|| "the workspace".into())),
    }
}

fn warnings(ui: &mut Ui, st: &State, list: &[String]) {
    if list.is_empty() {
        return;
    }
    let p = st.palette;
    ui.add_space(6.0);
    let shown = list.len().min(5);
    for w in &list[..shown] {
        ui.horizontal_wrapped(|ui| {
            ui.label(ICON_INFO.rich_text().size(14.0).color(p.muted));
            ui.label(RichText::new(w).size(12.5).color(p.muted));
        });
    }
    if list.len() > shown {
        ui.label(RichText::new(format!("…and {} more", list.len() - shown)).size(12.5).color(p.muted));
    }
}

/// Draws the dialog while it is open.
pub fn show(ui: &mut Ui, st: &mut State) {
    let Some(d) = &st.ui.import else { return };
    let parent = d.parent;
    let p = st.palette;
    enum Act {
        Close,
        Back,
        Pick(Pick),
        Start,
        Open(Id),
        Member(Option<String>),
        Events(bool),
    }
    let mut act: Option<Act> = None;
    let modal = egui::Modal::new(egui::Id::unique("import")).frame(crate::ui::widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        ui.set_width(460.0);
        let Some(d) = &st.ui.import else { return };
        let title = match parent {
            Some(_) => "Import into this page",
            None => "Import",
        };
        ui.label(RichText::new(title).font(bold(17.0)));
        ui.label(RichText::new(destination(st, parent)).color(p.muted).size(12.5));
        ui.add_space(10.0);
        match &d.stage {
            Stage::Choose => {
                for t in &TILES {
                    if tile(ui, st, t).clicked() {
                        act = Some(Act::Pick(t.pick));
                    }
                }
                ui.add_space(8.0);
                ui.label(RichText::new("You can also drop files or a folder anywhere in the window.").size(12.5).color(p.muted));
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        act = Some(Act::Close);
                    }
                });
            }
            Stage::Reading(name) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Reading {name}…"));
                });
                ui.add_space(8.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        act = Some(Act::Close);
                    }
                });
            }
            Stage::Preview(pv) => {
                let s = &pv.summary;
                crate::ui::widgets::card(ui, &p, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(format!("{} · {}", s.source.label(), pv.name)).font(bold(14.0)));
                    ui.label(RichText::new(size_text(pv.size)).size(12.0).color(p.muted));
                    ui.add_space(6.0);
                    let mut lines: Vec<(MaterialIcon, String)> = Vec::new();
                    if s.pages > 0 {
                        lines.push((ICON_DESCRIPTION, count(s.pages, "page", "pages")));
                    }
                    if s.files > 0 {
                        lines.push((ICON_ATTACH_FILE, count(s.files, "file", "files")));
                    }
                    for (icon, text) in lines {
                        ui.horizontal(|ui| {
                            ui.label(icon.rich_text().size(15.0).color(p.muted));
                            ui.label(text);
                        });
                    }
                    if s.events > 0 {
                        let mut on = pv.events;
                        ui.horizontal(|ui| {
                            ui.label(ICON_CALENDAR_MONTH.rich_text().size(15.0).color(p.muted));
                            if ui.checkbox(&mut on, format!("Add {} to the calendar", count(s.events, "event", "events"))).changed() {
                                act = Some(Act::Events(on));
                            }
                        });
                    }
                    if !s.health.is_empty() {
                        ui.horizontal(|ui| {
                            ui.label(ICON_FAVORITE.rich_text().size(15.0).color(p.muted));
                            ui.label("Health logs to import as yours:");
                            let label = match &pv.health_member {
                                Some(m) => format!("{m} ({})", s.health.iter().find(|(n, _)| n == m).map_or(0, |(_, c)| *c)),
                                None => "None".into(),
                            };
                            ComboBox::from_id_salt("import-health").selected_text(label).show_ui(ui, |ui| {
                                for (name, n) in &s.health {
                                    if ui.selectable_label(pv.health_member.as_deref() == Some(name), format!("{name} ({n})")).clicked() {
                                        act = Some(Act::Member(Some(name.clone())));
                                    }
                                }
                                if ui.selectable_label(pv.health_member.is_none(), "None").clicked() {
                                    act = Some(Act::Member(None));
                                }
                            });
                        });
                        if s.health.len() > 1 {
                            ui.label(RichText::new("Logs belong to whoever logged them, so only one person's can become yours.").size(12.0).color(p.muted));
                        }
                    }
                    warnings(ui, st, &s.warnings);
                });
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                    let go = egui::Button::new(RichText::new("Import").color(if p.accent.intensity() > 0.6 { Color32::BLACK } else { Color32::WHITE })).fill(p.accent);
                    if ui.add(go).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        act = Some(Act::Start);
                    }
                    if ui.button("Back").clicked() {
                        act = Some(Act::Back);
                    }
                });
            }
            Stage::Importing { name, size, since } => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!("Importing {name} ({})…", size_text(*size)));
                });
                if since.elapsed().as_secs() >= 5 {
                    ui.label(RichText::new("Large imports take a little while.").size(12.5).color(p.muted));
                }
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
            }
            Stage::Done(r) => {
                ui.horizontal(|ui| {
                    ui.label(ICON_CHECK_CIRCLE.rich_text().size(18.0).color(Color32::from_rgb(70, 160, 90)));
                    ui.label(RichText::new(result_line(r)).font(font(14.0)));
                });
                warnings(ui, st, &r.warnings);
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                    if let Some(first) = r.first
                        && ui.button("Open").clicked()
                    {
                        act = Some(Act::Open(first));
                    }
                    if ui.button("Done").clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                        act = Some(Act::Close);
                    }
                });
            }
            Stage::Failed(e) => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(ICON_ERROR.rich_text().size(18.0).color(p.danger));
                    ui.label(RichText::new(e).color(p.danger));
                });
                ui.add_space(12.0);
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 30.0), Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Try again").clicked() {
                        act = Some(Act::Back);
                    }
                    if ui.button("Close").clicked() {
                        act = Some(Act::Close);
                    }
                });
            }
        }
    });
    let busy = matches!(st.ui.import.as_ref().map(|d| &d.stage), Some(Stage::Importing { .. }));
    if modal.should_close() && act.is_none() && !busy {
        act = Some(Act::Close);
    }
    match act {
        None => {}
        Some(Act::Close) => {
            // A finished import still shows in the sidebar; a running one finishes as a toast.
            if busy {
                return;
            }
            st.ui.import = None;
        }
        Some(Act::Back) => {
            if let Some(d) = &mut st.ui.import {
                d.stage = Stage::Choose;
            }
        }
        Some(Act::Pick(how)) => pick(st, how),
        Some(Act::Start) => start(st),
        Some(Act::Open(id)) => {
            st.ui.import = None;
            st.open_page(id);
        }
        Some(Act::Member(m)) => {
            if let Some(ImportDialog { stage: Stage::Preview(pv), .. }) = &mut st.ui.import {
                pv.health_member = m;
            }
        }
        Some(Act::Events(on)) => {
            if let Some(ImportDialog { stage: Stage::Preview(pv), .. }) = &mut st.ui.import {
                pv.events = on;
            }
        }
    }
    let _ = Route::Home;
}

/// What a drop would do, for the files dragged over the window (`None`: not known yet; Wayland
/// tells only when they land). Notes, tables, calendars and folders import; the rest, and files
/// not known yet, go into the page being edited.
fn drop_hint(hovered: &[Option<PathBuf>], page: bool, can_import: bool) -> Option<&'static str> {
    if hovered.is_empty() {
        return None;
    }
    let imports = hovered.iter().flatten().any(|p| importable(p));
    if page && !imports {
        return Some("Drop to add to this page");
    }
    (can_import && (imports || hovered.iter().any(Option::is_none))).then_some("Drop to import")
}

/// Files dragged over the window: a hint while hovering, the dialog when dropped.
pub fn drops(ui: &mut Ui, st: &mut State) {
    let (hovered, dropped) = ui.input(|i| {
        let hovered: Vec<Option<PathBuf>> = i.raw.hovered_files.iter().map(|f| f.path.clone()).collect();
        (hovered, i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| importable(p)).collect::<Vec<_>>())
    });
    let can = st.can_edit_workspace() && !matches!(st.ui.import.as_ref().map(|d| &d.stage), Some(Stage::Importing { .. } | Stage::Reading(_)));
    let page = matches!(st.route, Route::Page(id) if st.access(id).is_some_and(|a| a.can_edit()) && st.editor.as_ref().is_some_and(|e| e.page_id == id));
    if let Some(hint) = drop_hint(&hovered, page, can) {
        let p = st.palette;
        let rect = ui.ctx().content_rect();
        let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop-hint")));
        painter.rect_filled(rect, 0.0, if p.dark { Color32::from_black_alpha(225) } else { Color32::from_white_alpha(235) });
        painter.rect_stroke(rect.shrink(12.0), 12.0, egui::Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
        painter.text(rect.center(), egui::Align2::CENTER_CENTER, hint, bold(22.0), p.text);
    }
    if !dropped.is_empty() && can {
        let parent = match st.ui.import.as_ref() {
            Some(d) => d.parent,
            None => None,
        };
        open_with(st, parent, dropped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hint_says_what_a_drop_will_do() {
        let file = |name: &str| Some(PathBuf::from(name));
        assert_eq!(drop_hint(&[], true, true), None);
        assert_eq!(drop_hint(&[file("paper.pdf")], true, true), Some("Drop to add to this page"));
        assert_eq!(drop_hint(&[file("paper.pdf")], false, true), None, "no page to add it to");
        assert_eq!(drop_hint(&[file("notes.md")], true, true), Some("Drop to import"));
        assert_eq!(drop_hint(&[file("notes.md")], true, false), None);
        assert_eq!(drop_hint(&[None], true, true), Some("Drop to add to this page"));
        assert_eq!(drop_hint(&[None], false, true), Some("Drop to import"));
        assert_eq!(drop_hint(&[None], false, false), None);
    }

    #[test]
    fn collects_a_folder_with_its_name_and_a_vault_mark() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("Vault");
        std::fs::create_dir_all(vault.join(".obsidian")).unwrap();
        std::fs::create_dir_all(vault.join("Notes")).unwrap();
        std::fs::write(vault.join(".obsidian/app.json"), "{}").unwrap();
        std::fs::write(vault.join(".DS_Store"), "x").unwrap();
        std::fs::write(vault.join("Inbox.md"), "See [[Idea]]").unwrap();
        std::fs::write(vault.join("Notes/Idea.md"), "# Idea").unwrap();
        let (files, left_out) = collect(&[vault]).unwrap();
        assert!(left_out.is_empty());
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Vault/.obsidian/vault", "Vault/Inbox.md", "Vault/Notes/Idea.md"]);
        let s = summarize(&files, Some("Asia/Seoul")).unwrap();
        assert_eq!((s.source, s.pages), (ImportSource::Obsidian, 4));
        assert!(collect(&[dir.path().join("missing")]).is_err());
    }

    #[test]
    fn reads_only_the_files_pages_use() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("Notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(notes.join("Trip.md"), "![](photo.png)

![](big.png)").unwrap();
        std::fs::write(notes.join("photo.png"), b"PNG").unwrap();
        // Sparse: sizes without the bytes. Neither is read.
        std::fs::File::create(notes.join("big.png")).unwrap().set_len(MAX_UPLOAD_BYTES + 1).unwrap();
        std::fs::File::create(notes.join("backup.iso")).unwrap().set_len(MAX_ARCHIVE + 1).unwrap();
        let (files, left_out) = collect(&[notes]).unwrap();
        let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, ["Notes/Trip.md", "Notes/photo.png"]);
        assert_eq!(files[1].1, b"PNG");
        assert_eq!(left_out, ["1 file no page uses was left out: backup.iso", "1 file over 10 MB was left out: big.png"]);
    }

    #[test]
    fn lines() {
        let r = ImportResult { pages: 3, files: 1, events: 0, health: 2, first: None, warnings: Vec::new() };
        assert_eq!(result_line(&r), "Imported 3 pages, 1 file and 2 health logs");
        assert_eq!(size_text(1500), "2 KB");
        assert_eq!(size_text(5 * 1024 * 1024), "5.0 MB");
    }
}
