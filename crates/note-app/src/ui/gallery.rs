//! The gallery: every picture and video on the pages one can see in the workspace, newest
//! first, as a grid of tiles. A picture opens large (←/→ step through them, Esc closes) with
//! a way to its page; a video opens in the computer's own player (egui can't play one).

use std::sync::atomic::{AtomicU64, Ordering};

use egui::load::TexturePoll;
use egui::{Align, Align2, Color32, CornerRadius, Key, Layout, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Id, MediaItem, MediaKind};

use crate::app::State;
use crate::theme::{Palette, bold, font};
use crate::ui::images::ImageState;
use crate::ui::widgets;

/// Widest the grid gets, and the least room beside it.
const MAX_COLUMN: f32 = 1180.0;
const SIDE: f32 = 40.0;
/// Tiles are about this wide, as many to a row as fit.
const TILE: f32 = 180.0;
const GAP: f32 = 8.0;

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

    fn keeps(self, item: &MediaItem) -> bool {
        match self {
            Filter::All => true,
            Filter::Images => item.kind == MediaKind::Image,
            Filter::Videos => item.kind == MediaKind::Video,
        }
    }
}

#[derive(Default)]
pub struct GalleryState {
    items: Vec<MediaItem>,
    /// The workspace `items` belong to (`None` before the first answer).
    items_for: Option<Id>,
    /// The request in flight.
    fetching: Option<u64>,
    stale: bool,
    error: Option<String>,
    filter: Filter,
    /// The picture open large.
    viewing: Option<Id>,
}

impl GalleryState {
    /// Fetch the list again (the view was opened: pages may have changed since).
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    pub fn items(&self) -> &[MediaItem] {
        &self.items
    }

    pub fn is_loaded(&self) -> bool {
        self.items_for.is_some() && self.fetching.is_none()
    }

    /// The picture open large.
    pub fn viewing(&self) -> Option<Id> {
        self.viewing
    }

    fn shown(&self) -> Vec<&MediaItem> {
        self.items.iter().filter(|m| self.filter.keeps(m)).collect()
    }
}

enum Act {
    Filter(Filter),
    View(Id),
    Close,
    OpenPage(Id, String),
    Play(Id, String),
    Retry,
}

pub fn show(ui: &mut Ui, st: &mut State) {
    refresh(st);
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
                content(ui, st, &mut acts);
            });
        });
    });
    viewer(ui, st, &mut acts);
    for act in acts {
        apply(st, act);
    }
}

/// Fetches the list when it's missing, stale or for another workspace.
fn refresh(st: &mut State) {
    let Some(ws) = st.workspace else { return };
    let g = &mut st.ui.gallery;
    if (g.stale || g.items_for != Some(ws)) && g.fetching.is_none() {
        fetch(st, ws);
    }
}

fn fetch(st: &mut State, ws: Id) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let request = NEXT.fetch_add(1, Ordering::Relaxed);
    st.ui.gallery.stale = false;
    st.ui.gallery.fetching = Some(request);
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<Vec<MediaItem>>(&format!("/api/workspaces/{ws}/media")).await }, move |st, res| {
        let g = &mut st.ui.gallery;
        // An answer for another workspace, or overtaken by a newer request.
        if st.workspace != Some(ws) || g.fetching != Some(request) {
            return;
        }
        g.fetching = None;
        match res {
            Ok(items) => {
                g.items = items;
                g.items_for = Some(ws);
                g.error = None;
                if g.viewing.is_some_and(|v| !g.items.iter().any(|m| m.asset == v)) {
                    g.viewing = None;
                }
            }
            Err(e) => g.error = Some(e.to_string()),
        }
    });
}

fn apply(st: &mut State, act: Act) {
    match act {
        Act::Filter(f) => st.ui.gallery.filter = f,
        Act::View(asset) => st.ui.gallery.viewing = Some(asset),
        Act::Close => st.ui.gallery.viewing = None,
        Act::OpenPage(page, block) => {
            st.ui.gallery.viewing = None;
            st.open_page(page);
            // The page's body arrives later: it scrolls to the picture once drawn.
            if let Some(ed) = st.editor.as_mut().filter(|e| e.page_id == page) {
                ed.scroll_to = Some(block.clone());
                ed.selected = vec![block];
            }
        }
        Act::Play(asset, name) => st.open_in_default_app(asset, name),
        Act::Retry => st.ui.gallery.invalidate(),
    }
}

fn content(ui: &mut Ui, st: &mut State, acts: &mut Vec<Act>) {
    let p = st.palette;
    ui.add_space(28.0);
    ui.label(RichText::new("Gallery").font(bold(28.0)).color(p.text));
    ui.label(RichText::new("Pictures and videos from your pages, newest first.").size(13.0).color(p.muted));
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

    if let Some(err) = &g.error {
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Couldn't load the gallery").font(bold(15.0)).color(p.text));
            ui.label(RichText::new(err).size(13.0).color(p.muted));
            ui.add_space(8.0);
            if ui.button("Try again").clicked() {
                acts.push(Act::Retry);
            }
        });
        return;
    }
    if g.items_for.is_none() {
        ui.add_space(24.0);
        ui.vertical_centered(|ui| ui.spinner());
        return;
    }
    let shown: Vec<MediaItem> = g.shown().into_iter().cloned().collect();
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
            ui.label(RichText::new("Images and video files you add to pages show up here.").size(13.0).color(p.muted));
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
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, chosen, label));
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

/// The tiles, square, as many to a row as fit. Only the ones in view are drawn (and their
/// pictures fetched).
fn grid(ui: &mut Ui, st: &mut State, items: &[MediaItem], acts: &mut Vec<Act>) {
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

fn page_title(st: &State, page: Id) -> String {
    st.pages.get(&page).map_or_else(|| "Untitled".to_owned(), |p| p.display_title().to_owned())
}

fn tile(ui: &mut Ui, st: &mut State, item: &MediaItem, rect: Rect, acts: &mut Vec<Act>) {
    let p = st.palette;
    let resp = ui.interact(rect, egui::Id::new(("gallery-tile", item.asset)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &item.file_name));
    let radius = CornerRadius::same(6);
    let page = page_title(st, item.page_id);
    match item.kind {
        MediaKind::Image => {
            ui.painter().rect_filled(rect, radius, p.code_bg);
            match picture(ui, st, item.asset, rect.size()) {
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
            if resp.hovered() {
                caption(ui, rect, &item.file_name, &page);
            }
            if resp.clicked() {
                acts.push(Act::View(item.asset));
            }
        }
        MediaKind::Video => {
            let fill = if p.dark { Color32::from_gray(28) } else { Color32::from_gray(48) };
            ui.painter().rect_filled(rect, radius, fill);
            let play = if resp.hovered() { Color32::WHITE } else { Color32::from_gray(210) };
            ui.painter().text(rect.center() - vec2(0.0, 10.0), Align2::CENTER_CENTER, ICON_PLAY_CIRCLE.codepoint, egui::FontId::new(48.0, ICON_PLAY_CIRCLE.font_family()), play);
            caption(ui, rect, &item.file_name, &page);
            if resp.clicked() {
                acts.push(Act::Play(item.asset, item.file_name.clone()));
            }
        }
    }
    if resp.hovered() {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
    }
    resp.on_hover_text(match item.kind {
        MediaKind::Image => format!("{} · on \u{201c}{page}\u{201d}", item.file_name),
        MediaKind::Video => format!("{} · on \u{201c}{page}\u{201d}\nClick to play", item.file_name),
    });
}

/// The file's name and its page across the foot of a tile.
fn caption(ui: &Ui, rect: Rect, name: &str, page: &str) {
    let band = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 42.0), rect.max);
    ui.painter().rect_filled(band, CornerRadius { nw: 0, ne: 0, sw: 6, se: 6 }, Color32::from_black_alpha(150));
    let width = rect.width() - 16.0;
    let name = elided(ui, name, font(12.5), Color32::WHITE, width);
    let page = elided(ui, page, font(11.5), Color32::from_gray(200), width);
    ui.painter().galley(pos2(band.left() + 8.0, band.top() + 5.0), name, Color32::WHITE);
    ui.painter().galley(pos2(band.left() + 8.0, band.top() + 22.0), page, Color32::from_gray(200));
}

fn elided(ui: &Ui, text: &str, font_id: egui::FontId, color: Color32, max_width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font_id, color);
    job.wrap = egui::text::TextWrapping { max_width: max_width.max(12.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

/// A picture's texture and size once downloaded and decoded (`None` while on its way).
fn picture(ui: &Ui, st: &mut State, asset: Id, size: Vec2) -> Option<Result<(egui::TextureId, Vec2), ()>> {
    let key = asset.to_string();
    let bytes = match st.ui.images.get(&key) {
        ImageState::Ready(bytes) => bytes,
        ImageState::Failed => return Some(Err(())),
        ImageState::Loading => {
            fetch_images(st);
            return None;
        }
    };
    // The same address as the page's image block: one texture for both.
    let image = egui::Image::from_bytes(format!("bytes://asset/{key}"), bytes);
    match image.load_for_size(ui.ctx(), size) {
        Ok(TexturePoll::Ready { texture }) => Some(Ok((texture.id, texture.size))),
        Ok(TexturePoll::Pending { .. }) => None,
        Err(_) => Some(Err(())),
    }
}

/// Downloads the pictures asked for.
fn fetch_images(st: &mut State) {
    for asset in st.ui.images.take_wanted() {
        let api = st.net.api.clone();
        let a = asset.clone();
        st.net.spawn(async move { api.download(&format!("/api/assets/{a}")).await }, move |st, res| match res {
            Ok((bytes, _)) => st.ui.images.set(&asset, ImageState::Ready(std::sync::Arc::from(bytes))),
            Err(_) => st.ui.images.set(&asset, ImageState::Failed),
        });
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

/// The picture open large over the window, with its name, its page and the ones beside it.
fn viewer(ui: &mut Ui, st: &mut State, acts: &mut Vec<Act>) {
    let Some(asset) = st.ui.gallery.viewing else { return };
    let pictures: Vec<MediaItem> = st.ui.gallery.shown().into_iter().filter(|m| m.kind == MediaKind::Image).cloned().collect();
    let Some(at) = pictures.iter().position(|m| m.asset == asset) else {
        acts.push(Act::Close);
        return;
    };
    let item = pictures[at].clone();
    let (prev, next) = (at.checked_sub(1).map(|k| pictures[k].asset), pictures.get(at + 1).map(|m| m.asset));
    let (esc, left, right) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::Escape), i.consume_key(egui::Modifiers::NONE, Key::ArrowLeft), i.consume_key(egui::Modifiers::NONE, Key::ArrowRight)));
    if esc {
        acts.push(Act::Close);
    } else if let Some(to) = prev.filter(|_| left) {
        acts.push(Act::View(to));
    } else if let Some(to) = next.filter(|_| right) {
        acts.push(Act::View(to));
    }
    let page = page_title(st, item.page_id);
    let screen = ui.ctx().content_rect();
    egui::Area::new(egui::Id::new("gallery-viewer")).order(egui::Order::Foreground).fixed_pos(screen.min).show(ui.ctx(), |ui| {
        ui.set_min_size(screen.size());
        let backdrop = ui.interact(screen, egui::Id::new("gallery-backdrop"), Sense::click());
        ui.painter().rect_filled(screen, 0.0, Color32::from_gray(16));
        if backdrop.clicked() {
            acts.push(Act::Close);
        }
        // The picture, fitted between the bars.
        let room = Rect::from_min_max(screen.min + vec2(72.0, 64.0), screen.max - vec2(72.0, 48.0));
        match picture(ui, st, item.asset, room.size()) {
            Some(Ok((texture, size))) => {
                let rect = Rect::from_center_size(room.center(), contain(size, room.size()));
                egui::Image::from_texture((texture, size)).corner_radius(CornerRadius::same(4)).paint_at(ui, rect);
                // A click on the picture itself doesn't close it.
                ui.interact(rect, egui::Id::new("gallery-picture"), Sense::click());
            }
            Some(Err(())) => {
                ui.painter().text(room.center(), Align2::CENTER_CENTER, "Couldn't show this picture", font(15.0), Color32::from_gray(200));
            }
            None => egui::Spinner::new().color(Color32::WHITE).paint_at(ui, Rect::from_center_size(room.center(), Vec2::splat(28.0))),
        }

        // The top bar: name and page, then "Open page" and ✕.
        let bar = Rect::from_min_max(screen.min + vec2(20.0, 12.0), pos2(screen.right() - 20.0, screen.top() + 52.0));
        let mut top = ui.new_child(egui::UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
        top.vertical(|ui| {
            ui.label(RichText::new(&item.file_name).font(bold(15.0)).color(Color32::WHITE));
            ui.label(RichText::new(format!("on \u{201c}{page}\u{201d}")).size(12.5).color(Color32::from_gray(190)));
        });
        top.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if dark_button(ui, ICON_CLOSE.codepoint, "Close  Esc").clicked() {
                acts.push(Act::Close);
            }
            if dark_button(ui, &format!("{}  Open page", ICON_OPEN_IN_NEW.codepoint), "Go to the page showing this picture").clicked() {
                acts.push(Act::OpenPage(item.page_id, item.block_id.clone()));
            }
        });

        // ‹ and › at the sides, and where this one is in the row.
        for (to, glyph, x, tip) in [(prev, ICON_CHEVRON_LEFT, screen.left() + 36.0, "Previous  ←"), (next, ICON_CHEVRON_RIGHT, screen.right() - 36.0, "Next  →")] {
            let Some(to) = to else { continue };
            let rect = Rect::from_center_size(pos2(x, room.center().y), vec2(44.0, 64.0));
            let resp = ui.interact(rect, egui::Id::new(("gallery-step", tip)), Sense::click()).on_hover_text(tip);
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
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

/// Where a tile's top-left corner is in a grid of `n` columns of `side`.
fn tile_at(k: usize, n: usize, side: f32) -> Pos2 {
    pos2((k % n) as f32 * (side + GAP), (k / n) as f32 * (side + GAP))
}

#[cfg(test)]
mod tests {
    use super::*;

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
