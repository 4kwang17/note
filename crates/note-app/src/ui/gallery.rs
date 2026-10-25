//! The gallery: the pictures and videos in the vault's `.gallery` folder (see
//! [`State::gallery_dir`]; only a vault has one) as a grid of tiles, newest first. The folder is read
//! again every few seconds while the view is open. A picture opens large (←/→ step through
//! them, Esc closes); a video opens in the computer's own player (egui can't play one). A file
//! can be renamed from its tile's menu or from the large view (F2).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui::load::TexturePoll;
use egui::{Align, Align2, Color32, CornerRadius, Key, Layout, Pos2, Rect, RichText, Role, ScrollArea, Sense, Stroke, TextEdit, Ui, Vec2, WidgetInfo, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::is_video_name;

use crate::app::{Route, State};
use crate::theme::{Palette, bold, font};
use crate::ui::images::ImageState;
use crate::ui::sidebar::reveal;
use crate::ui::widgets;

/// Widest the grid gets, and the least room beside it.
const MAX_COLUMN: f32 = 1180.0;
const SIDE: f32 = 40.0;
/// Tiles are about this wide, as many to a row as fit.
const TILE: f32 = 180.0;
const GAP: f32 = 8.0;
/// How often the open view reads the folder again.
const RESCAN: Duration = Duration::from_secs(2);
/// How deep into folders inside the gallery folder files are looked for.
const MAX_DEPTH: usize = 4;
const PICTURES: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
/// Characters a file name can't have (on Windows; the others allow more).
const NOT_IN_NAMES: [char; 9] = ['/', '\\', ':', '*', '?', '"', '<', '>', '|'];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Image,
    Video,
}

/// A file in the gallery folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    /// Its path inside the folder, as shown.
    pub name: String,
    pub kind: Kind,
    pub modified: SystemTime,
}

/// Which of the files the grid shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Images,
    Videos,
}

impl Filter {
    const ALL: [Filter; 3] = [Filter::All, Filter::Images, Filter::Videos];

    fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Images => "Images",
            Filter::Videos => "Videos",
        }
    }

    fn keeps(self, item: &Item) -> bool {
        match self {
            Filter::All => true,
            Filter::Images => item.kind == Kind::Image,
            Filter::Videos => item.kind == Kind::Video,
        }
    }
}

#[derive(Default)]
pub struct GalleryState {
    items: Vec<Item>,
    /// When the folder was last read (`None`: never, or it should be read now).
    scanned: Option<Instant>,
    scanning: bool,
    filter: Filter,
    /// The picture open large.
    viewing: Option<PathBuf>,
    /// Pictures read from disk, with the time they were changed when read.
    pictures: HashMap<PathBuf, (SystemTime, ImageState)>,
    renaming: Option<Renaming>,
    /// Counts renames, so a reading of the folder started before one isn't taken.
    renames: u64,
}

/// A file being renamed.
struct Renaming {
    path: PathBuf,
    /// The new name, without the extension (which stays).
    stem: String,
    /// Why the last try failed.
    error: Option<String>,
    /// Just started: the name gets selected, to be typed over.
    fresh: bool,
}

impl GalleryState {
    /// Read the folder again now (the view was opened).
    pub fn invalidate(&mut self) {
        self.scanned = None;
    }

    pub fn items(&self) -> &[Item] {
        &self.items
    }

    pub fn is_loaded(&self) -> bool {
        self.scanned.is_some() && !self.scanning
    }

    /// The picture open large.
    pub fn viewing(&self) -> Option<&Path> {
        self.viewing.as_deref()
    }

    /// The file being renamed, and why the last try failed.
    pub fn renaming(&self) -> Option<(&Path, Option<&str>)> {
        self.renaming.as_ref().map(|r| (r.path.as_path(), r.error.as_deref()))
    }

    /// A file got a new name: it keeps its place, picture and large view.
    fn moved(&mut self, from: &Path, to: PathBuf) {
        let file = to.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(item) = self.items.iter_mut().find(|m| m.path == from) {
            item.name = match item.name.rsplit_once('/') {
                Some((dir, _)) => format!("{dir}/{file}"),
                None => file,
            };
            item.path = to.clone();
        }
        self.items.sort_by(newest_first);
        if let Some(picture) = self.pictures.remove(from) {
            self.pictures.insert(to.clone(), picture);
        }
        if self.viewing.as_deref() == Some(from) {
            self.viewing = Some(to);
        }
    }

    fn shown(&self) -> Vec<&Item> {
        self.items.iter().filter(|m| self.filter.keeps(m)).collect()
    }
}

/// The pictures and videos in `dir` and the folders in it, newest first (then by name).
pub fn scan(dir: &Path) -> Vec<Item> {
    fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<Item>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else { continue };
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.starts_with('.') {
                continue;
            }
            if meta.is_dir() {
                if depth < MAX_DEPTH {
                    walk(root, &path, depth + 1, out);
                }
                continue;
            }
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            let kind = if PICTURES.contains(&ext.as_str()) {
                Kind::Image
            } else if is_video_name(&file_name) {
                Kind::Video
            } else {
                continue;
            };
            let name = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            out.push(Item { path, name, kind, modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH) });
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out.sort_by(newest_first);
    out
}

fn newest_first(a: &Item, b: &Item) -> Ordering {
    b.modified.cmp(&a.modified).then_with(|| a.name.cmp(&b.name))
}

/// Renames the file at `path` to `stem` and its extension, in the same folder, and gives its
/// new path. A name that would hide it (a leading dot) or take another file's is refused.
pub fn rename(path: &Path, stem: &str) -> Result<PathBuf, String> {
    // Windows drops dots and spaces at the end of a name.
    let stem = stem.trim().trim_end_matches(['.', ' ']);
    if stem.is_empty() {
        return Err("Type a name".into());
    }
    if stem.starts_with('.') {
        return Err("A name can't start with a dot".into());
    }
    if let Some(c) = stem.chars().find(|c| NOT_IN_NAMES.contains(c) || c.is_control()) {
        return Err(format!("A name can't have {c} in it"));
    }
    let file = match path.extension() {
        Some(ext) => format!("{stem}.{}", ext.to_string_lossy()),
        None => stem.to_owned(),
    };
    let to = path.with_file_name(&file);
    if to == path {
        return Ok(to);
    }
    // Another file has that name, unless it is this one under other capitals.
    if to.exists() && std::fs::canonicalize(&to).ok() != std::fs::canonicalize(path).ok() {
        return Err(format!("There's already a file called {file}"));
    }
    std::fs::rename(path, &to).map_err(|e| format!("Couldn't rename it: {e}"))?;
    Ok(to)
}

enum Act {
    Filter(Filter),
    View(PathBuf),
    Close,
    Open(PathBuf),
    ShowFolder(PathBuf),
    Rename(PathBuf),
    FinishRename,
    StopRenaming,
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let Some(dir) = st.gallery_dir() else {
        st.navigate(Route::Home);
        return;
    };
    refresh(st, &dir);
    ui.ctx().request_repaint_after(RESCAN);
    let p = st.palette;
    widgets::top_bar(ui, st, |ui, st| {
        ui.label(ICON_PHOTO_LIBRARY.rich_text().size(16.0).color(p.muted));
        ui.label(RichText::new("Gallery").font(font(13.5)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            widgets::connection_dot(ui, st);
        });
    });
    let mut acts = Vec::new();
    ScrollArea::vertical().id_salt("gallery-scroll").auto_shrink([false, false]).show(ui, |ui| {
        let full = ui.available_width();
        let column = (full - 2.0 * SIDE).clamp(260.0, MAX_COLUMN);
        let side = ((full - column) / 2.0).max(12.0);
        ui.horizontal(|ui| {
            ui.add_space(side);
            ui.vertical(|ui| {
                ui.set_width(column);
                content(ui, st, &dir, &mut acts);
            });
        });
    });
    viewer(ui, st, &mut acts);
    for act in acts {
        apply(st, act);
    }
}

/// Reads the folder (off the UI thread) when it's due.
fn refresh(st: &mut State, dir: &Path) {
    let g = &mut st.ui.gallery;
    if g.scanning || g.scanned.is_some_and(|t| t.elapsed() < RESCAN) {
        return;
    }
    g.scanning = true;
    let (dir, renames) = (dir.to_owned(), g.renames);
    st.net.spawn(async move { tokio::task::spawn_blocking(move || scan(&dir)).await.unwrap_or_default() }, move |st, items| {
        let g = &mut st.ui.gallery;
        g.scanning = false;
        // A file was renamed meanwhile: the folder is read again.
        if g.renames != renames {
            return;
        }
        g.scanned = Some(Instant::now());
        if g.viewing.as_ref().is_some_and(|v| !items.iter().any(|m| m.path == *v)) {
            g.viewing = None;
        }
        if g.renaming.as_ref().is_some_and(|r| !items.iter().any(|m| m.path == r.path)) {
            g.renaming = None;
        }
        // Forget pictures that went from the folder.
        g.pictures.retain(|path, _| items.iter().any(|m| m.path == *path));
        g.items = items;
    });
}

fn apply(st: &mut State, act: Act) {
    match act {
        Act::Filter(f) => st.ui.gallery.filter = f,
        Act::View(path) => st.ui.gallery.viewing = Some(path),
        Act::Close => st.ui.gallery.viewing = None,
        Act::Open(path) => reveal(&path),
        Act::ShowFolder(dir) => {
            if let Err(e) = std::fs::create_dir_all(&dir) {
                st.error(format!("Couldn't make the folder {}: {e}", dir.display()));
                return;
            }
            reveal(&dir);
        }
        Act::Rename(path) => {
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            st.ui.gallery.renaming = Some(Renaming { path, stem, error: None, fresh: true });
        }
        Act::FinishRename => {
            let g = &mut st.ui.gallery;
            let Some(r) = g.renaming.take() else { return };
            match rename(&r.path, &r.stem) {
                Ok(to) => {
                    g.renames += 1;
                    if to != r.path {
                        g.moved(&r.path, to);
                    }
                }
                // Kept open, to put it right or give up with Esc.
                Err(error) => g.renaming = Some(Renaming { error: Some(error), ..r }),
            }
        }
        Act::StopRenaming => st.ui.gallery.renaming = None,
    }
}

/// The field for a file's new name: Enter or clicking elsewhere renames it, Esc gives up.
fn name_field(ui: &mut Ui, r: &mut Renaming, width: f32, acts: &mut Vec<Act>) {
    let id = egui::Id::unique("gallery-rename");
    let te = ui.add(TextEdit::singleline(&mut r.stem).id(id).font(font(13.5)).desired_width(width).margin(egui::Margin::symmetric(4, 2)));
    if te.lost_focus() {
        acts.push(if ui.input(|i| i.key_pressed(Key::Escape)) { Act::StopRenaming } else { Act::FinishRename });
    } else if !te.has_focus() {
        te.request_focus();
        if std::mem::take(&mut r.fresh)
            && let Some(mut state) = egui::text_edit::TextEditState::load(ui.ctx(), id)
        {
            state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(r.stem.chars().count()))));
            state.store(ui.ctx(), id);
        }
    }
}

/// The extension after the name field, and why the last try failed.
fn name_field_end(ui: &mut Ui, path: &Path, error: Option<&str>, color: Color32) {
    if let Some(ext) = path.extension() {
        ui.label(RichText::new(format!(".{}", ext.to_string_lossy())).font(font(13.5)).color(color));
    }
    if let Some(error) = error {
        ui.add_space(10.0);
        ui.label(RichText::new(error).font(font(12.5)).color(Color32::from_rgb(255, 150, 150)));
    }
}

fn content(ui: &mut Ui, st: &mut State, dir: &Path, acts: &mut Vec<Act>) {
    let p = st.palette;
    ui.add_space(28.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new("Gallery").font(bold(28.0)).color(p.text));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.button(format!("{}  Open folder", ICON_FOLDER_OPEN.codepoint)).on_hover_text(dir.display().to_string()).clicked() {
                acts.push(Act::ShowFolder(dir.to_owned()));
            }
        });
    });
    ui.label(RichText::new("Pictures and videos in the vault's .gallery folder, newest first.").size(13.0).color(p.muted));
    ui.add_space(14.0);
    let g = &st.ui.gallery;
    let count = |f: Filter| g.items.iter().filter(|m| f.keeps(m)).count();
    let left = ui.cursor().left();
    let width = ui.available_width();
    let row = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let mut bottom = ui.cursor().top();
        for f in Filter::ALL {
            let resp = tab_button(ui, &format!("{}  {}", f.label(), count(f)), g.filter == f, &p);
            bottom = resp.rect.bottom();
            if resp.clicked() {
                acts.push(Act::Filter(f));
            }
        }
        bottom
    });
    ui.painter().hline(left..=left + width, row.inner, Stroke::new(1.0, p.border));
    ui.add_space(16.0);

    if g.scanned.is_none() && g.items.is_empty() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.spinner());
        return;
    }
    let shown: Vec<Item> = g.shown().into_iter().cloned().collect();
    if shown.is_empty() {
        ui.add_space(48.0);
        ui.vertical_centered(|ui| {
            ui.label(ICON_PHOTO_LIBRARY.rich_text().size(40.0).color(p.faint));
            ui.add_space(6.0);
            let what = match g.filter {
                Filter::All => "No pictures or videos yet",
                Filter::Images => "No pictures yet",
                Filter::Videos => "No videos yet",
            };
            ui.label(RichText::new(what).font(bold(16.0)).color(p.muted));
            ui.label(RichText::new("Put pictures and videos in the vault's .gallery folder (Open folder shows it) to see them here.").size(13.0).color(p.muted));
            ui.add_space(8.0);
            if ui.button("Open the folder").clicked() {
                acts.push(Act::ShowFolder(dir.to_owned()));
            }
        });
        return;
    }
    grid(ui, st, &shown, acts);
    ui.add_space(40.0);
}

fn tab_button(ui: &mut Ui, label: &str, chosen: bool, p: &Palette) -> egui::Response {
    let font_id = if chosen { bold(14.0) } else { font(14.0) };
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font_id, p.text);
    let (rect, resp) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 36.0), Sense::click());
    resp.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, label));
    let color = if chosen || resp.hovered() { p.text } else { p.muted };
    if resp.hovered() && !chosen {
        ui.painter().rect_filled(rect.shrink2(vec2(0.0, 4.0)), CornerRadius::same(6), p.hover);
    }
    ui.painter().galley_with_override_text_color(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y - galley.size().y / 2.0), galley, color);
    if chosen {
        let line = Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 2.0), pos2(rect.right() - 6.0, rect.bottom()));
        ui.painter().rect_filled(line, CornerRadius::same(1), p.text);
    }
    resp
}

/// How many tiles go in a row of `width`, and how wide each is.
fn columns(width: f32) -> (usize, f32) {
    let n = (((width + GAP) / (TILE + GAP)).floor() as usize).max(2);
    (n, (width - GAP * (n - 1) as f32) / n as f32)
}

/// Where a tile's top-left corner is in a grid of `n` columns of `side`.
fn tile_at(k: usize, n: usize, side: f32) -> Pos2 {
    pos2((k % n) as f32 * (side + GAP), (k / n) as f32 * (side + GAP))
}

/// The tiles, square, as many to a row as fit. Only the ones in view are drawn (and their
/// pictures read).
fn grid(ui: &mut Ui, st: &mut State, items: &[Item], acts: &mut Vec<Act>) {
    let (n, side) = columns(ui.available_width());
    let rows = items.len().div_ceil(n);
    let height = rows as f32 * side + rows.saturating_sub(1) as f32 * GAP;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let clip = ui.clip_rect();
    for (k, item) in items.iter().enumerate() {
        let rect = Rect::from_min_size(area.min + tile_at(k, n, side).to_vec2(), Vec2::splat(side));
        if rect.intersects(clip) {
            tile(ui, st, item, rect, acts);
        }
    }
}

fn tile(ui: &mut Ui, st: &mut State, item: &Item, rect: Rect, acts: &mut Vec<Act>) {
    let p = st.palette;
    let resp = ui.interact(rect, egui::Id::unique(("gallery-tile", &item.path)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, &item.name));
    // Renamed here unless it's open large.
    let renaming = st.ui.gallery.viewing.is_none() && st.ui.gallery.renaming.as_ref().is_some_and(|r| r.path == item.path);
    let radius = CornerRadius::same(6);
    match item.kind {
        Kind::Image => {
            ui.painter().rect_filled(rect, radius, p.code_bg);
            match picture(ui, st, item, rect.size()) {
                Some(Ok((texture, size))) => {
                    egui::Image::from_texture((texture, size)).uv(cover_uv(size, rect.size())).corner_radius(radius).paint_at(ui, rect);
                }
                Some(Err(())) => {
                    ui.painter().text(rect.center(), Align2::CENTER_CENTER, ICON_BROKEN_IMAGE.codepoint, egui::FontId::new(32.0, ICON_BROKEN_IMAGE.font_family()), p.faint);
                }
                None => {
                    egui::Spinner::new().paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(20.0)));
                }
            }
            if resp.hovered() && !renaming {
                caption(ui, rect, &item.name);
            }
            if resp.clicked() {
                acts.push(Act::View(item.path.clone()));
            }
        }
        Kind::Video => {
            let fill = if p.dark { Color32::from_gray(28) } else { Color32::from_gray(48) };
            ui.painter().rect_filled(rect, radius, fill);
            let play = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(210) };
            ui.painter().text(rect.center() - vec2(0.0, 8.0), Align2::CENTER_CENTER, ICON_PLAY_CIRCLE.codepoint, egui::FontId::new(48.0, ICON_PLAY_CIRCLE.font_family()), play);
            if !renaming {
                caption(ui, rect, &item.name);
            }
            if resp.clicked() {
                acts.push(Act::Open(item.path.clone()));
            }
        }
    }
    if resp.hovered() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    }
    if renaming && let Some(r) = st.ui.gallery.renaming.as_mut() {
        // The field across the foot of the tile, why it failed above it.
        let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - if r.error.is_some() { 52.0 } else { 34.0 }), rect.max);
        ui.painter().rect_filled(band, CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 }, Color32::from_black_alpha(170));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(band.shrink(5.0)).layout(Layout::bottom_up(Align::Min)));
        let ext = item.path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
        child.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let width = ui.available_width() - ui.painter().layout_no_wrap(ext, font(13.5), Color32::WHITE).size().x - 4.0;
            name_field(ui, r, width.max(40.0), acts);
            name_field_end(ui, &item.path, None, Color32::WHITE);
        });
        if let Some(error) = &r.error {
            child.label(RichText::new(error).font(font(12.0)).color(Color32::from_rgb(255, 150, 150)));
        }
    }
    resp.context_menu(|ui| {
        ui.set_min_width(160.0);
        if ui.button("Rename").clicked() {
            acts.push(Act::Rename(item.path.clone()));
            ui.close();
        }
        if ui.button("Show in folder").clicked() {
            if let Some(dir) = item.path.parent() {
                acts.push(Act::ShowFolder(dir.to_owned()));
            }
            ui.close();
        }
    });
    resp.on_hover_text(match item.kind {
        Kind::Image => item.name.clone(),
        Kind::Video => format!("{}\nClick to play", item.name),
    });
}

/// The file's name across the foot of a tile.
fn caption(ui: &Ui, rect: Rect, name: &str) {
    let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 28.0), rect.max);
    ui.painter().rect_filled(band, CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 }, Color32::from_black_alpha(150));
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), font(12.5), Color32::WHITE);
    job.wrap = egui::text::TextWrapping { max_width: (rect.width() - 16.0).max(12.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let galley = ui.painter().layout_job(job);
    ui.painter().galley(pos2(band.left() + 8.0, band.center().y - galley.size().y / 2.0), galley, Color32::WHITE);
}

/// A picture's texture and size once read and decoded (`None` while on its way). It is read
/// again when the file changed.
fn picture(ui: &Ui, st: &mut State, item: &Item, size: Vec2) -> Option<Result<(egui::TextureId, Vec2), ()>> {
    let g = &mut st.ui.gallery;
    let bytes = match g.pictures.get(&item.path) {
        Some((when, ImageState::Ready(bytes))) if *when == item.modified => bytes.clone(),
        Some((when, ImageState::Failed)) if *when == item.modified => return Some(Err(())),
        Some((when, ImageState::Loading)) if *when == item.modified => return None,
        _ => {
            g.pictures.insert(item.path.clone(), (item.modified, ImageState::Loading));
            let (path, modified) = (item.path.clone(), item.modified);
            st.net.spawn(async move { (tokio::fs::read(&path).await, path) }, move |st, (res, path)| {
                // Only for the version of the file it was read for.
                if st.ui.gallery.pictures.get(&path).is_some_and(|(when, _)| *when == modified) {
                    let state = res.map_or(ImageState::Failed, |bytes| ImageState::Ready(Arc::from(bytes)));
                    st.ui.gallery.pictures.insert(path, (modified, state));
                }
            });
            return None;
        }
    };
    // A new address when the file changes, so its texture is made again.
    let stamp = item.modified.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let image = egui::Image::from_bytes(format!("bytes://gallery/{}?{stamp}", item.path.display()), bytes);
    match image.load_for_size(ui.ctx(), size) {
        Ok(TexturePoll::Ready { texture }) => Some(Ok((texture.id, texture.size))),
        Ok(TexturePoll::Pending { .. }) => None,
        Err(_) => Some(Err(())),
    }
}

/// The part of a picture of `size` that fills a tile of `tile` (cropped, not squeezed).
fn cover_uv(size: Vec2, tile: Vec2) -> Rect {
    let (picture, frame) = (size.x / size.y.max(1.0), tile.x / tile.y.max(1.0));
    if picture > frame {
        let w = frame / picture;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = picture / frame;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    }
}

/// `size` shrunk (or grown, up to twice) to fit in `room`, keeping its shape.
fn contain(size: Vec2, room: Vec2) -> Vec2 {
    let scale = (room.x / size.x.max(1.0)).min(room.y / size.y.max(1.0)).min(2.0);
    size * scale
}

/// The picture open large over the window, with its name and the ones beside it.
fn viewer(ui: &mut Ui, st: &mut State, acts: &mut Vec<Act>) {
    let Some(open) = st.ui.gallery.viewing.clone() else { return };
    let pictures: Vec<Item> = st.ui.gallery.shown().into_iter().filter(|m| m.kind == Kind::Image).cloned().collect();
    let Some(at) = pictures.iter().position(|m| m.path == open) else {
        acts.push(Act::Close);
        return;
    };
    let item = pictures[at].clone();
    let (prev, next) = (at.checked_sub(1).map(|k| pictures[k].path.clone()), pictures.get(at + 1).map(|m| m.path.clone()));
    // While a name is being typed, the keys are the field's.
    let renaming = st.ui.gallery.renaming.as_ref().is_some_and(|r| r.path == item.path);
    let (esc, left, right, f2) = if renaming {
        (false, false, false, false)
    } else {
        ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Escape), i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft), i.consume_key(egui::Modifiers::NONE, Key::ArrowRight), i.consume_key(egui::Modifiers::NONE, Key::F2)))
    };
    if f2 {
        acts.push(Act::Rename(item.path.clone()));
    } else if esc {
        acts.push(Act::Close);
    } else if let Some(to) = prev.clone().filter(|_| left) {
        acts.push(Act::View(to));
    } else if let Some(to) = next.clone().filter(|_| right) {
        acts.push(Act::View(to));
    }
    let screen = ui.ctx().content_rect();
    egui::Area::new(egui::Id::unique("gallery-viewer")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
        ui.set_min_size(screen.size());
        let backdrop = ui.interact(screen, egui::Id::unique("gallery-backdrop"), Sense::click());
        ui.painter().rect_filled(screen, 0.0, Color32::from_gray(16));
        if backdrop.clicked() {
            acts.push(Act::Close);
        }
        // The picture, fitted between the bars.
        let room = Rect::from_min_max(screen.min + vec2(72.0, 64.0), screen.max - vec2(72.0, 48.0));
        match picture(ui, st, &item, room.size()) {
            Some(Ok((texture, size))) => {
                let rect = Rect::from_center_size(room.center(), contain(size, room.size()));
                egui::Image::from_texture((texture, size)).corner_radius(CornerRadius::same(4)).paint_at(ui, rect);
                // A click on the picture itself doesn't close it.
                ui.interact(rect, egui::Id::unique("gallery-picture"), Sense::click());
            }
            Some(Err(())) => {
                ui.painter().text(room.center(), Align2::CENTER_CENTER, "Couldn't show this picture", font(15.0), Color32::from_gray(200));
            }
            None => egui::Spinner::new().color(Color32::WHITE).paint_at(ui, Rect::from_center_size(room.center(), Vec2::splat(28.0))),
        }

        // The top bar: the name (or the field to rename it), then "Rename", "Show in folder" and ✕.
        let bar = Rect::from_min_max(screen.min + vec2(20.0, 12.0), pos2(screen.right() - 20.0, screen.top() + 52.0));
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        match st.ui.gallery.renaming.as_mut().filter(|_| renaming) {
            Some(r) => {
                top.spacing_mut().item_spacing.x = 2.0;
                if let Some((dir, _)) = item.name.rsplit_once('/') {
                    top.label(RichText::new(format!("{dir}/")).font(font(13.5)).color(Color32::from_gray(190)));
                }
                name_field(&mut top, r, 280.0, acts);
                name_field_end(&mut top, &item.path, r.error.as_deref(), Color32::from_gray(190));
            }
            None => {
                top.label(RichText::new(&item.name).font(bold(15.0)).color(Color32::WHITE));
            }
        }
        top.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if dark_button(ui, ICON_CLOSE.codepoint, "Close  Esc").clicked() {
                acts.push(Act::Close);
            }
            if !renaming && dark_button(ui, &format!("{}  Rename", ICON_EDIT.codepoint), "Give this picture another name  F2").clicked() {
                acts.push(Act::Rename(item.path.clone()));
            }
            if dark_button(ui, &format!("{}  Show in folder", ICON_FOLDER_OPEN.codepoint), "The folder holding this picture").clicked()
                && let Some(dir) = item.path.parent()
            {
                acts.push(Act::ShowFolder(dir.to_owned()));
            }
        });

        // ‹ and › at the sides, and where this one is in the row.
        for (to, glyph, x, tip) in [(prev, ICON_CHEVRON_LEFT, screen.left() + 36.0, "Previous  ←"), (next, ICON_CHEVRON_RIGHT, screen.right() - 36.0, "Next  →")] {
            let Some(to) = to else { continue };
            let rect = Rect::from_center_size(pos2(x, room.center().y), vec2(44.0, 64.0));
            let resp = ui.interact(rect, egui::Id::unique(("gallery-step", tip)), Sense::click()).on_hover_text(tip);
            resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, tip));
            if resp.hovered() {
                ui.painter().rect_filled(rect, CornerRadius::same(8), Color32::from_white_alpha(24));
            }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph.codepoint, egui::FontId::new(36.0, glyph.font_family()), Color32::WHITE);
            if resp.clicked() {
                acts.push(Act::View(to));
            }
        }
        let position = format!("{} / {}", at + 1, pictures.len());
        ui.painter().text(pos2(screen.center().x, screen.bottom() - 24.0), Align2::CENTER_CENTER, position, font(13.0), Color32::from_gray(190));
    });
}

/// A button for the dark viewer.
fn dark_button(ui: &mut Ui, label: &str, tip: &str) -> egui::Response {
    let text = RichText::new(label).font(font(13.5)).color(Color32::WHITE);
    ui.add(egui::Button::new(text).fill(Color32::from_white_alpha(28)).stroke(Stroke::NONE).corner_radius(CornerRadius::same(6)).min_size(vec2(32.0, 30.0))).on_hover_text(tip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_gives_pictures_and_videos_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let at = |secs: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + secs);
        let put = |rel: &str, when: SystemTime| {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"x").unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(when).unwrap();
        };
        put("old.png", at(1));
        put("Trip/new.JPG", at(3));
        put("clip.mp4", at(2));
        put("notes.txt", at(4));
        put(".hidden.png", at(5));
        let items = scan(dir.path());
        let got: Vec<(&str, Kind)> = items.iter().map(|m| (m.name.as_str(), m.kind)).collect();
        assert_eq!(got, [("Trip/new.JPG", Kind::Image), ("clip.mp4", Kind::Video), ("old.png", Kind::Image)]);
        assert!(scan(&dir.path().join("missing")).is_empty(), "no folder, no files");
    }

    #[test]
    fn renaming_keeps_the_extension_and_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let put = |rel: &str| {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, rel).unwrap();
            path
        };
        let tulips = put("Garden/tulips.PNG");
        put("Garden/rose.PNG");
        let to = rename(&tulips, "  spring tulips. ").unwrap();
        assert_eq!(to, dir.path().join("Garden/spring tulips.PNG"));
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "Garden/tulips.PNG", "the same file");
        assert!(!tulips.exists());
        assert_eq!(rename(&to, "spring tulips").unwrap(), to, "the same name: nothing to do");
        // Only the capitals changed: allowed, though the old name finds the file on some systems.
        let caps = rename(&to, "Spring Tulips").unwrap();
        assert_eq!(caps.file_name().unwrap(), "Spring Tulips.PNG");
        let names: Vec<String> = scan(dir.path()).into_iter().map(|m| m.name).collect();
        assert!(names.contains(&"Garden/Spring Tulips.PNG".to_owned()) && !names.contains(&"Garden/spring tulips.PNG".to_owned()), "{names:?}");

        assert_eq!(rename(&caps, "rose").unwrap_err(), "There's already a file called rose.PNG");
        assert_eq!(std::fs::read_to_string(dir.path().join("Garden/rose.PNG")).unwrap(), "Garden/rose.PNG", "not overwritten");
        assert_eq!(rename(&caps, "  ").unwrap_err(), "Type a name");
        assert_eq!(rename(&caps, ".secret").unwrap_err(), "A name can't start with a dot");
        assert_eq!(rename(&caps, "a/b").unwrap_err(), "A name can't have / in it");
        assert_eq!(rename(&caps, "what?").unwrap_err(), "A name can't have ? in it");
        assert!(caps.exists(), "refused names leave it as it was");
    }

    #[test]
    fn rows_hold_as_many_tiles_as_fit() {
        assert_eq!(columns(1000.0).0, 5);
        let (n, side) = columns(1000.0);
        assert!((n as f32 * side + (n - 1) as f32 * GAP - 1000.0).abs() < 0.01, "they fill the row");
        assert_eq!(columns(200.0).0, 2, "never fewer than two");
        assert_eq!(tile_at(6, 5, 100.0), pos2(108.0, 108.0));
    }

    #[test]
    fn tiles_crop_pictures_to_fill_them() {
        // A wide picture in a square: its middle half.
        assert_eq!(cover_uv(vec2(200.0, 100.0), vec2(50.0, 50.0)), Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)));
        // A tall one: its middle half, top to bottom.
        assert_eq!(cover_uv(vec2(100.0, 200.0), vec2(50.0, 50.0)), Rect::from_min_max(pos2(0.0, 0.25), pos2(1.0, 0.75)));
        assert_eq!(cover_uv(vec2(80.0, 80.0), vec2(50.0, 50.0)), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)));
    }

    #[test]
    fn the_viewer_fits_pictures_in_the_window() {
        assert_eq!(contain(vec2(2000.0, 1000.0), vec2(1000.0, 800.0)), vec2(1000.0, 500.0));
        assert_eq!(contain(vec2(100.0, 50.0), vec2(1000.0, 800.0)), vec2(200.0, 100.0), "small ones grow at most twice");
    }
}
