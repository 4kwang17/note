//! The graph view: every live page is a dot, `[[links]]` (and, if wanted, parent → sub-page
//! edges) connect them, and a force layout spreads them out on a canvas you can pan, zoom
//! and rearrange. Hovering a page lights up its neighbours; clicking it opens the page.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use egui::text::LayoutJob;
use egui::{Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Galley, Layout, Margin, Painter, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, TextEdit, TextFormat, Ui, UiBuilder, Vec2, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Id, Page, PageLink};
use note_core::graph::{EdgeKind, ForceLayout, GraphData, build_graph, neighbours, node_radius};
use note_core::icons::emoji_prefix;
use serde::{Deserialize, Serialize};

use crate::app::State;
use crate::editor::view::truncate;
use crate::theme::{Palette, bold, font};
use crate::ui::widgets::{self, icon_button};

const MIN_ZOOM: f32 = 0.2;
const MAX_ZOOM: f32 = 4.0;
/// Fitting never zooms in past this, so a small graph doesn't balloon.
const FIT_MAX_ZOOM: f32 = 1.6;
/// Room kept around the graph when it is fitted to the canvas.
const FIT_PADDING: f32 = 48.0;
/// Zoom per point scrolled (egui's ⌘-scroll rate).
const SCROLL_ZOOM: f32 = 1.0 / 200.0;
/// Zoom step of the + and − buttons.
const BUTTON_ZOOM: f32 = 1.4;
/// Labels fade in between these zoom levels.
const LABEL_ZOOM: (f32, f32) = (0.55, 0.85);
const LABEL_CHARS: usize = 28;
/// How far outside its dot a node still catches the pointer.
const HIT_SLOP: f32 = 4.0;
/// The smallest dot drawn when zoomed far out.
const MIN_DOT: f32 = 2.0;
const FILTER_WIDTH: f32 = 200.0;
const MIN_FILTER_WIDTH: f32 = 150.0;
const CONTROL_GAP: f32 = 16.0;
const SWITCH: Vec2 = vec2(28.0, 16.0);
const SUB_PAGES: &str = "Show sub-page edges";
const ORPHANS: &str = "Hide orphans";

/// What the graph shows; remembered across runs and workspaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Options {
    tree_edges: bool,
    hide_orphans: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options { tree_edges: true, hide_orphans: false }
    }
}

impl Options {
    fn key() -> egui::Id {
        egui::Id::unique("graph-options")
    }

    fn load(ctx: &egui::Context) -> Options {
        ctx.data_mut(|d| *d.get_persisted_mut_or_default::<Options>(Self::key()))
    }

    fn save(self, ctx: &egui::Context) {
        ctx.data_mut(|d| d.insert_persisted(Self::key(), self));
    }
}

/// Where the world origin sits relative to the canvas centre, and how far it is zoomed in.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    pan: Vec2,
    zoom: f32,
}

impl Camera {
    fn to_screen(self, canvas: Rect, (x, y): (f32, f32)) -> Pos2 {
        canvas.center() + self.pan + vec2(x, y) * self.zoom
    }

    fn to_world(self, canvas: Rect, at: Pos2) -> Vec2 {
        (at - canvas.center() - self.pan) / self.zoom
    }

    /// Zoomed by `factor`, keeping the point under `at` in place.
    fn zoomed(self, canvas: Rect, at: Pos2, factor: f32) -> Camera {
        let zoom = (self.zoom * factor).clamp(MIN_ZOOM, MAX_ZOOM);
        let from_centre = at - canvas.center();
        Camera { pan: from_centre - (from_centre - self.pan) * (zoom / self.zoom), zoom }
    }

    /// A share `t` of the way to `goal`, zooming at an even pace.
    fn toward(self, goal: Camera, t: f32) -> Camera {
        Camera { pan: self.pan + (goal.pan - self.pan) * t, zoom: self.zoom * (goal.zoom / self.zoom).powf(t) }
    }

    fn near(self, other: Camera) -> bool {
        (self.pan - other.pan).length() < 0.5 && (self.zoom / other.zoom - 1.0).abs() < 1e-3
    }
}

#[derive(Clone, Copy, Debug)]
enum Drag {
    /// A node held at the pointer plus `grab` (in world units).
    Node { id: Id, grab: Vec2 },
    /// Panning since the pointer was at `origin` and the camera at `pan`.
    Pan { origin: Pos2, pan: Vec2 },
}

/// The graph view's data, layout and camera. It outlives visits to the view, so the layout
/// stays where it settled.
pub struct GraphState {
    /// The links need fetching again (a server notice, or pages came or went).
    stale: bool,
    links: Vec<PageLink>,
    /// The workspace `links` belong to (`None` before the first answer).
    links_for: Option<Id>,
    /// Bumped whenever `links` change.
    links_rev: u64,
    /// The links request in flight.
    fetching: Option<u64>,
    /// A hash of the page ids: links are refetched when pages come or go.
    page_ids: Option<u64>,
    /// What `data` was built from: a hash of the pages, the links and the options.
    built: Option<(u64, u64, Options)>,
    data: GraphData,
    /// By node index: the label, the lower-case title (for the filter).
    labels: Vec<String>,
    lower: Vec<String>,
    index: HashMap<Id, usize>,
    /// The edges by node index.
    ends: Vec<(usize, usize, EdgeKind)>,
    layout: ForceLayout,
    moving: bool,
    /// Dims the pages whose title doesn't contain this.
    pub filter: String,
    camera: Camera,
    /// Where the camera is gliding to (after the zoom buttons).
    glide: Option<Camera>,
    /// Keep the whole graph in view until the user pans, zooms or drags.
    auto_fit: bool,
    /// The camera has been placed once (the first fit is not animated).
    placed: bool,
    hover: Option<Id>,
    near: HashSet<Id>,
    /// The node pressed on, and where it was grabbed (until a click or drag uses it).
    press: Option<(Id, Vec2)>,
    drag: Option<Drag>,
    /// The canvas in the last frame.
    canvas: Rect,
}

impl Default for GraphState {
    fn default() -> Self {
        GraphState {
            stale: false,
            links: Vec::new(),
            links_for: None,
            links_rev: 0,
            fetching: None,
            page_ids: None,
            built: None,
            data: GraphData::default(),
            labels: Vec::new(),
            lower: Vec::new(),
            index: HashMap::new(),
            ends: Vec::new(),
            layout: ForceLayout::new(),
            moving: false,
            filter: String::new(),
            camera: Camera { pan: Vec2::ZERO, zoom: 1.0 },
            glide: None,
            auto_fit: true,
            placed: false,
            hover: None,
            near: HashSet::new(),
            press: None,
            drag: None,
            canvas: Rect::NOTHING,
        }
    }
}

impl GraphState {
    /// The links changed on the server: fetch them again.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// The graph as drawn.
    pub fn data(&self) -> &GraphData {
        &self.data
    }

    /// Whether the layout is still settling or the camera still gliding.
    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// Where a page's node was drawn in the last frame, in screen points (for tests and
    /// tooling, like the web app's `graphNodes`).
    pub fn screen_pos(&self, id: Id) -> Option<Pos2> {
        self.layout.position(id).map(|at| self.camera.to_screen(self.canvas, at))
    }

    fn set_data(&mut self, data: GraphData) {
        self.layout.sync(&data);
        self.index = data.nodes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        self.ends = data.edges.iter().filter_map(|e| Some((*self.index.get(&e.source)?, *self.index.get(&e.target)?, e.kind))).collect();
        self.labels = data.nodes.iter().map(|n| format!("{}{}", emoji_prefix(n.icon.as_deref()), truncate(&n.title, LABEL_CHARS))).collect();
        self.lower = data.nodes.iter().map(|n| n.title.to_lowercase()).collect();
        if self.hover.is_some_and(|h| !self.index.contains_key(&h)) {
            self.hover = None;
        }
        self.near = self.hover.map(|h| neighbours(&data.edges, h)).unwrap_or_default();
        if let Some(Drag::Node { id, .. }) = self.drag
            && !self.index.contains_key(&id)
        {
            self.drag = None;
        }
        self.data = data;
    }

    fn set_hover(&mut self, hover: Option<Id>) {
        if hover != self.hover {
            self.hover = hover;
            self.near = hover.map(|h| neighbours(&self.data.edges, h)).unwrap_or_default();
        }
    }

    /// Each node's dot on screen: centre and radius.
    fn dots(&self, canvas: Rect) -> Vec<(Pos2, f32)> {
        self.data
            .nodes
            .iter()
            .map(|n| {
                let at = self.layout.position(n.id).unwrap_or_default();
                (self.camera.to_screen(canvas, at), (node_radius(n.degree) * self.camera.zoom).max(MIN_DOT))
            })
            .collect()
    }

    /// The camera that shows every node and the label under it.
    fn fit(&self, size: Vec2) -> Option<Camera> {
        let mut bounds = Rect::NOTHING;
        for n in &self.data.nodes {
            let Some((x, y)) = self.layout.position(n.id) else { continue };
            let r = node_radius(n.degree);
            bounds = bounds.union(Rect::from_min_max(pos2(x - r - 40.0, y - r), pos2(x + r + 40.0, y + r + 18.0)));
        }
        if !bounds.is_positive() || size.min_elem() <= 0.0 {
            return None;
        }
        let room = (size - Vec2::splat(2.0 * FIT_PADDING)).max(Vec2::splat(1.0));
        let zoom = (room.x / bounds.width()).min(room.y / bounds.height()).min(FIT_MAX_ZOOM).clamp(MIN_ZOOM, MAX_ZOOM);
        Some(Camera { pan: -bounds.center().to_vec2() * zoom, zoom })
    }

    /// Moves the camera toward the whole graph (while following it) or a zoom target;
    /// returns whether it is still on its way.
    fn update_camera(&mut self, canvas: Rect, dt: f32) -> bool {
        let goal = if self.auto_fit { self.fit(canvas.size()) } else { self.glide };
        let Some(goal) = goal else { return false };
        if !self.placed {
            self.placed = true;
            self.camera = goal;
        }
        self.camera = self.camera.toward(goal, 1.0 - (-dt * 14.0).exp());
        if self.camera.near(goal) {
            self.camera = goal;
            self.glide = None;
            return false;
        }
        true
    }

    fn zoom_by(&mut self, canvas: Rect, factor: f32) {
        let from = self.glide.unwrap_or(self.camera);
        self.glide = Some(from.zoomed(canvas, canvas.center(), factor));
        self.auto_fit = false;
    }

    /// Zooming, hovering, panning, dragging nodes and clicking them; returns a page to open.
    fn handle_input(&mut self, ui: &Ui, resp: &Response, canvas: Rect) -> Option<Id> {
        let dots = self.dots(canvas);
        let (hover_at, pointer, origin, pressed, primary, scroll, pinch) = ui.input(|i| {
            let ptr = &i.pointer;
            (ptr.hover_pos(), ptr.interact_pos(), ptr.press_origin(), ptr.any_pressed(), ptr.primary_pressed(), i.smooth_scroll_delta.y, i.zoom_delta())
        });

        let factor = pinch * (scroll * SCROLL_ZOOM).exp();
        if let Some(at) = hover_at.filter(|_| ui.rect_contains_pointer(canvas))
            && (factor - 1.0).abs() > 1e-6
        {
            self.camera = self.camera.zoomed(canvas, at, factor);
            self.auto_fit = false;
            self.glide = None;
        }

        if pressed && resp.is_pointer_button_down_on() {
            // Only the primary button grabs nodes; any other drag pans.
            self.press = origin.filter(|_| primary).and_then(|at| {
                let id = self.data.nodes[node_at(&dots, at)?].id;
                let (x, y) = self.layout.position(id)?;
                Some((id, vec2(x, y) - self.camera.to_world(canvas, at)))
            });
        }
        if resp.drag_started() {
            self.auto_fit = false;
            self.glide = None;
            self.drag = Some(match self.press.take() {
                Some((id, grab)) => Drag::Node { id, grab },
                None => Drag::Pan { origin: origin.or(pointer).unwrap_or(canvas.center()), pan: self.camera.pan },
            });
        }
        match (self.drag, pointer) {
            (Some(Drag::Node { id, grab }), Some(at)) if resp.dragged() => {
                let to = self.camera.to_world(canvas, at) + grab;
                self.layout.pin(id, Some((to.x, to.y)));
            }
            (Some(Drag::Pan { origin, pan }), Some(at)) if resp.dragged() => self.camera.pan = pan + (at - origin),
            (Some(drag), _) => {
                // Let go: the node rejoins the layout and settles.
                if let Drag::Node { id, .. } = drag {
                    self.layout.pin(id, None);
                }
                self.drag = None;
            }
            (None, _) => {}
        }
        let open = if resp.clicked() { self.press.take().map(|(id, _)| id) } else { None };

        let hover = match self.drag {
            Some(Drag::Node { id, .. }) => Some(id),
            Some(Drag::Pan { .. }) => None,
            None => resp.hover_pos().and_then(|at| node_at(&dots, at)).map(|i| self.data.nodes[i].id),
        };
        self.set_hover(hover);
        if self.drag.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if self.hover.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        open
    }

    fn paint(&self, painter: &Painter, canvas: Rect, p: &Palette, current: Option<Id>) {
        let dots = self.dots(canvas);
        let query = self.filter.trim().to_lowercase();
        let focus = self.hover.and_then(|h| self.index.get(&h).copied());
        let look = Look {
            filtering: !query.is_empty(),
            hits: self.lower.iter().map(|t| t.contains(&query)).collect(),
            lit: self.data.nodes.iter().enumerate().map(|(i, n)| focus.is_none_or(|f| f == i || self.near.contains(&n.id))).collect(),
            focus,
            current: current.and_then(|c| self.index.get(&c).copied()),
        };
        let view = canvas.expand(24.0);
        let card = focus.map(|f| self.focus_card(painter, f, dots[f], p));
        // Labels sit over the edges but under the dots; the hovered title tops everything.
        self.paint_edges(painter, view, &dots, &look, p);
        self.paint_labels(painter, view, &dots, &look, card.as_ref().map(|c| c.2), p);
        self.paint_nodes(painter, view, &dots, &look, p);
        if let Some((at, galley, card)) = card {
            painter.rect(card, CornerRadius::same(6), p.bg, Stroke::new(1.0, p.border), StrokeKind::Outside);
            painter.galley(at, galley, p.text);
        }
    }

    fn paint_edges(&self, painter: &Painter, view: Rect, dots: &[(Pos2, f32)], look: &Look, p: &Palette) {
        let width = self.camera.zoom.sqrt().clamp(0.7, 1.4);
        let link = p.border.lerp_to_gamma(p.faint, 0.55);
        let tree = p.border.lerp_to_gamma(p.faint, 0.25);
        for &(a, b, kind) in &self.ends {
            let (from, to) = (dots[a].0, dots[b].0);
            if !view.intersects(Rect::from_two_pos(from, to)) {
                continue;
            }
            let active = look.focus.is_some_and(|f| f == a || f == b);
            let mut alpha = if look.focus.is_some() && !active { 0.2 } else { 1.0 };
            if !(look.matches(a) && look.matches(b)) {
                alpha *= 0.35;
            }
            let color = match (active, kind) {
                (true, _) => p.accent,
                (false, EdgeKind::Link) => link,
                (false, EdgeKind::Tree) => tree,
            };
            let stroke = Stroke::new(if active { width + 0.6 } else { width }, color.gamma_multiply(alpha));
            match kind {
                EdgeKind::Link => {
                    painter.line_segment([from, to], stroke);
                }
                EdgeKind::Tree => painter.extend(Shape::dashed_line(&[from, to], stroke, 4.0, 3.0)),
            }
        }
    }

    fn paint_nodes(&self, painter: &Painter, view: Rect, dots: &[(Pos2, f32)], look: &Look, p: &Palette) {
        // Dimmed nodes first, so the lit ones sit on top, and the hovered one last.
        let tier = |i: usize| if look.focus == Some(i) { 2 } else { usize::from(look.lit[i] && look.matches(i)) };
        for pass in 0..3 {
            for (i, &(centre, r)) in dots.iter().enumerate() {
                if tier(i) != pass || !view.expand(r).contains(centre) {
                    continue;
                }
                let accent = look.focus == Some(i) || look.current == Some(i) || (look.filtering && look.hits[i]);
                let fill = if accent {
                    p.accent
                } else if look.focus.is_some() && look.lit[i] {
                    p.text
                } else {
                    p.muted
                };
                let alpha = if !look.matches(i) {
                    0.18
                } else if !look.lit[i] {
                    0.3
                } else {
                    1.0
                };
                if look.focus == Some(i) {
                    painter.circle_filled(centre, r + 6.0, p.accent.gamma_multiply(0.16));
                }
                painter.circle_filled(centre, r, fill.gamma_multiply(alpha));
                if look.current == Some(i) {
                    painter.circle_stroke(centre, r + 3.5, Stroke::new(1.5, p.accent.gamma_multiply(alpha)));
                }
            }
        }
    }

    /// The labels, most important first (the current page, then by degree), leaving out any
    /// that would overlap one already placed or the hovered title's card.
    fn paint_labels(&self, painter: &Painter, view: Rect, dots: &[(Pos2, f32)], look: &Look, card: Option<Rect>, p: &Palette) {
        let fade = smoothstep(LABEL_ZOOM, self.camera.zoom);
        let mut order: Vec<usize> = (0..self.labels.len()).collect();
        order.sort_by_key(|&i| (look.current != Some(i), Reverse(self.data.nodes[i].degree)));
        let mut taken: Vec<Rect> = card.into_iter().collect();
        for i in order {
            let alpha = match look.focus {
                _ if !look.matches(i) => 0.0,
                Some(f) if f == i => 0.0,
                Some(_) if look.lit[i] => 0.9,
                Some(_) => 0.0,
                None if look.filtering || look.current == Some(i) => 1.0,
                None => fade,
            };
            if alpha < 0.02 {
                continue;
            }
            let (centre, r) = dots[i];
            let galley = painter.layout_no_wrap(self.labels[i].clone(), font(11.5), p.text);
            let at = pos2(centre.x - galley.size().x / 2.0, centre.y + r + 4.0);
            let rect = Rect::from_min_size(at, galley.size());
            if !view.intersects(rect) || taken.iter().any(|t| t.intersects(rect)) {
                continue;
            }
            taken.push(rect.expand2(vec2(4.0, 1.0)));
            // A soft backdrop keeps the text readable over edges.
            painter.rect_filled(rect.expand2(vec2(3.0, 0.0)), CornerRadius::same(3), p.bg.gamma_multiply(0.75 * alpha));
            let color = if look.focus.is_some() { p.text } else { p.muted };
            painter.galley_with_override_text_color(at, galley, color.gamma_multiply(alpha));
        }
    }

    /// The hovered page's full title, where it goes, and the card under it.
    fn focus_card(&self, painter: &Painter, i: usize, (centre, r): (Pos2, f32), p: &Palette) -> (Pos2, Arc<Galley>, Rect) {
        let n = &self.data.nodes[i];
        let text = format!("{}{}", emoji_prefix(n.icon.as_deref()), truncate(&n.title, 64));
        let galley = painter.layout_no_wrap(text, bold(12.5), p.text);
        let at = pos2(centre.x - galley.size().x / 2.0, centre.y + r + 6.0);
        let card = Rect::from_min_size(at, galley.size()).expand2(vec2(7.0, 3.0));
        (at, galley, card)
    }
}

/// How a frame emphasises each node (by node index).
struct Look {
    filtering: bool,
    /// The title contains the filter (only meaningful while filtering).
    hits: Vec<bool>,
    /// The hovered node or a neighbour of it (all nodes when nothing is hovered).
    lit: Vec<bool>,
    focus: Option<usize>,
    current: Option<usize>,
}

impl Look {
    fn matches(&self, i: usize) -> bool {
        !self.filtering || self.hits[i]
    }
}

/// The node whose dot is under `at` (the nearest one, should dots touch).
fn node_at(dots: &[(Pos2, f32)], at: Pos2) -> Option<usize> {
    dots.iter()
        .enumerate()
        .map(|(i, &(centre, r))| (i, centre.distance(at), r))
        .filter(|&(_, d, r)| d <= r + HIT_SLOP)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _, _)| i)
}

fn smoothstep((lo, hi): (f32, f32), x: f32) -> f32 {
    let t = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn plural(n: usize, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}

/// Order-independent hashes of the pages: of their ids, and of everything the graph shows.
fn signatures(pages: &HashMap<Id, Page>) -> (u64, u64) {
    let mut ids = pages.len() as u64;
    let mut all = ids;
    for p in pages.values() {
        let mut h = DefaultHasher::new();
        p.id.hash(&mut h);
        ids = ids.wrapping_add(h.finish());
        (p.parent_id, &p.title, &p.icon, p.is_live()).hash(&mut h);
        all = all.wrapping_add(h.finish());
    }
    (ids, all)
}

/// The graph view: the title and its controls, then the canvas filling the rest.
pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    widgets::top_bar(ui, st, |ui, _| {
        ui.label(ICON_HUB.rich_text().size(16.0).color(p.muted));
        ui.add_space(4.0);
        ui.label(RichText::new("Graph").font(font(13.5)).color(p.text));
    });
    let area = ui.max_rect();
    let ctx = ui.ctx().clone();
    let mut options = Options::load(&ctx);
    refresh(st, options);
    if header(ui, st, &mut options) {
        options.save(&ctx);
        refresh(st, options);
    }
    let rect = Rect::from_min_max(pos2(area.left(), ui.available_rect_before_wrap().top()), area.right_bottom());
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.border));
    canvas(ui, st, rect.with_min_y(rect.top() + 1.0), options);
}

/// Fetches the links when they are missing or stale, and (once both pages and links are in)
/// rebuilds the graph when the pages, the links or the options changed.
fn refresh(st: &mut State, options: Options) {
    let Some(ws) = st.workspace else { return };
    let (ids, all) = signatures(&st.pages);
    let g = &mut st.ui.graph;
    if g.page_ids.is_some_and(|old| old != ids) {
        g.stale = true;
    }
    g.page_ids = Some(ids);
    if (g.stale || g.links_for != Some(ws)) && g.fetching.is_none() {
        fetch_links(st, ws);
    }
    let g = &mut st.ui.graph;
    let key = (all, g.links_rev, options);
    // The first layout waits for the links, so it starts from the whole graph.
    if g.links_for == Some(ws) && st.tree_loaded && g.built != Some(key) {
        g.built = Some(key);
        let mut pages: Vec<Page> = st.pages.values().cloned().collect();
        pages.sort_by(note_core::tree::compare_pages);
        let data = build_graph(&pages, &g.links, options.tree_edges, options.hide_orphans);
        g.set_data(data);
    }
}

fn fetch_links(st: &mut State, ws: Id) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let request = NEXT.fetch_add(1, Ordering::Relaxed);
    st.ui.graph.stale = false;
    st.ui.graph.fetching = Some(request);
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<Vec<PageLink>>(&format!("/api/workspaces/{ws}/links")).await }, move |st, res| {
        let g = &mut st.ui.graph;
        // An answer for another workspace, or overtaken by a newer request.
        if st.workspace != Some(ws) || g.fetching != Some(request) {
            return;
        }
        g.fetching = None;
        g.links_for = Some(ws);
        match res {
            Ok(mut links) => {
                links.sort_by_key(|l| (l.source, l.target));
                if links != g.links {
                    g.links = links;
                    g.links_rev += 1;
                }
            }
            Err(e) => st.fail(e),
        }
    });
}

/// The title with the counts, then the filter and the switches: beside the title when they
/// fit, else on a row of their own, else on two. Returns whether the options changed.
fn header(ui: &mut Ui, st: &mut State, options: &mut Options) -> bool {
    let p = st.palette;
    let g = &mut st.ui.graph;
    let margin = if ui.available_width() < 720.0 { 20.0 } else { 32.0 };
    let width = ui.available_width() - 2.0 * margin;
    let title = title_job(g, &p);
    let title_w = ui.fonts_mut(|f| f.layout_job(title.clone())).size().x;
    let switches_w = switch_width(ui, SUB_PAGES) + CONTROL_GAP + switch_width(ui, ORPHANS);
    let one_row = title_w + 2.0 * CONTROL_GAP + FILTER_WIDTH + CONTROL_GAP + switches_w <= width;
    let room = width - CONTROL_GAP - switches_w;
    let beside = one_row || room >= MIN_FILTER_WIDTH;
    let filter_w = if one_row { FILTER_WIDTH } else if beside { room.min(FILTER_WIDTH) } else { FILTER_WIDTH.min(width) };
    let mut changed = false;
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(margin);
        ui.vertical(|ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.x = CONTROL_GAP;
            ui.horizontal(|ui| {
                ui.set_min_height(34.0);
                ui.label(title);
                if one_row {
                    ui.add_space(ui.available_width() - (filter_w + CONTROL_GAP + switches_w));
                    filter_box(ui, &mut g.filter, filter_w, &p);
                    changed = switches(ui, options, &p);
                }
            });
            if !one_row {
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    filter_box(ui, &mut g.filter, filter_w, &p);
                    if beside {
                        changed = switches(ui, options, &p);
                    }
                });
            }
            if !beside {
                ui.add_space(2.0);
                // Narrower still (half a screen), one switch under the other.
                if switches_w <= width {
                    ui.horizontal(|ui| changed = switches(ui, options, &p));
                } else {
                    changed = switches(ui, options, &p);
                }
            }
        });
    });
    ui.add_space(10.0);
    changed
}

/// "Graph" and, beside it (once built), how many pages (and matches) and connections it has.
fn title_job(g: &GraphState, p: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append("Graph", 0.0, TextFormat { font_id: bold(24.0), color: p.text, ..Default::default() });
    if g.built.is_some() {
        let query = g.filter.trim().to_lowercase();
        let pages = plural(g.data.nodes.len(), "page");
        let pages = if query.is_empty() { pages } else { format!("{} of {pages}", g.lower.iter().filter(|t| t.contains(&query)).count()) };
        job.append(&format!("{pages} · {}", plural(g.data.edges.len(), "connection")), 12.0, TextFormat { font_id: font(12.5), color: p.muted, ..Default::default() });
    }
    job
}

fn switches(ui: &mut Ui, options: &mut Options, p: &Palette) -> bool {
    let sub_pages = switch(ui, &mut options.tree_edges, SUB_PAGES, p);
    let orphans = switch(ui, &mut options.hide_orphans, ORPHANS, p);
    sub_pages || orphans
}

fn filter_box(ui: &mut Ui, filter: &mut String, width: f32, p: &Palette) {
    let id = egui::Id::unique("graph-filter");
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::click());
    if resp.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    ui.painter().rect(rect, CornerRadius::same(6), p.hover, Stroke::new(1.0, if focused { p.faint } else { p.border }), StrokeKind::Inside);
    ui.painter().text(pos2(rect.left() + 17.0, rect.center().y), Align2::CENTER_CENTER, ICON_SEARCH.codepoint, FontId::new(16.0, ICON_SEARCH.font_family()), p.muted);
    let clear = !filter.is_empty();
    let edit = Rect::from_min_max(pos2(rect.left() + 30.0, rect.top()), pos2(rect.right() - if clear { 28.0 } else { 8.0 }, rect.bottom()));
    let mut child = ui.new_child(UiBuilder::new().max_rect(edit).layout(Layout::left_to_right(Align::Center)));
    child.add(TextEdit::singleline(filter).id(id).frame(Frame::NONE.inner_margin(Margin::symmetric(0, 6))).hint_text("Filter pages…").font(font(13.5)).desired_width(edit.width()));
    if clear {
        let x = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(20.0, 20.0));
        let resp = ui.interact(x, id.with("clear"), Sense::click()).on_hover_text("Clear filter");
        if resp.hovered() {
            ui.painter().rect_filled(x, CornerRadius::same(4), p.hover);
        }
        ui.painter().text(x.center(), Align2::CENTER_CENTER, ICON_CLOSE.codepoint, FontId::new(14.0, ICON_CLOSE.font_family()), p.muted);
        if resp.clicked() {
            filter.clear();
        }
    }
}

fn switch_width(ui: &Ui, label: &str) -> f32 {
    SWITCH.x + 8.0 + ui.painter().layout_no_wrap(label.to_owned(), font(13.5), Color32::PLACEHOLDER).size().x
}

/// A small switch and its label; returns whether it was flipped.
fn switch(ui: &mut Ui, on: &mut bool, label: &str, p: &Palette) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(switch_width(ui, label), 30.0), Sense::click());
    let flipped = resp.clicked();
    if flipped {
        *on = !*on;
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, label));
    let t = ui.ctx().animate_bool_responsive(resp.id, *on);
    let track = Rect::from_min_size(pos2(rect.left(), rect.center().y - SWITCH.y / 2.0), SWITCH);
    let off = if resp.hovered() { p.faint } else { p.border.lerp_to_gamma(p.faint, 0.6) };
    ui.painter().rect_filled(track, CornerRadius::same(8), off.lerp_to_gamma(p.accent, t));
    let knob = if *on && p.accent.intensity() > 0.6 { p.bg } else { Color32::WHITE };
    let x = egui::lerp(track.left() + 8.0..=track.right() - 8.0, t);
    ui.painter().circle_filled(pos2(x, track.center().y), 6.0, knob);
    ui.painter().text(pos2(track.right() + 8.0, rect.center().y), Align2::LEFT_CENTER, label, font(13.5), p.text);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    flipped
}

/// The canvas: steps the layout, follows the input, draws the graph and its overlays.
fn canvas(ui: &mut Ui, st: &mut State, rect: Rect, options: Options) {
    let p = st.palette;
    let current = st.workspace.and_then(|ws| st.prefs.last_page.get(&ws).copied());
    let loading = st.workspace.is_some() && (!st.tree_loaded || st.ui.graph.links_for.is_none());
    let resp = ui.interact(rect, egui::Id::unique("graph-canvas"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Unknown, true, "Graph"));
    let dt = ui.input(|i| i.stable_dt).clamp(1.0 / 240.0, 0.1);
    let g = &mut st.ui.graph;
    g.canvas = rect;
    let settling = g.layout.step();
    let gliding = g.update_camera(rect, dt);
    let open = g.handle_input(ui, &resp, rect);
    g.paint(&ui.painter_at(rect), rect, &p, current);
    let camera_moved = overlays(ui, g, rect, &p, loading, options);
    g.moving = settling || gliding || camera_moved;
    if g.moving {
        ui.ctx().request_repaint();
    }
    if let Some(id) = open {
        st.open_page(id);
    }
}

/// Hints, the spinner and the camera buttons on top of the canvas; returns whether a button
/// sent the camera somewhere.
fn overlays(ui: &mut Ui, g: &mut GraphState, canvas: Rect, p: &Palette, loading: bool, options: Options) -> bool {
    if g.data.nodes.is_empty() {
        if loading {
            ui.put(Rect::from_center_size(canvas.center(), vec2(24.0, 24.0)), egui::Spinner::new());
        } else {
            empty_hint(&ui.painter_at(canvas), canvas, p, options);
        }
        return false;
    }
    if !loading && !g.ends.iter().any(|e| e.2 == EdgeKind::Link) {
        link_hint(&ui.painter_at(canvas), canvas, p);
    }
    camera_buttons(ui, g, canvas, p)
}

fn empty_hint(painter: &Painter, canvas: Rect, p: &Palette, options: Options) {
    let c = canvas.center();
    painter.text(c - vec2(0.0, 40.0), Align2::CENTER_CENTER, ICON_HUB.codepoint, FontId::new(44.0, ICON_HUB.font_family()), p.faint);
    painter.text(c + vec2(0.0, 6.0), Align2::CENTER_CENTER, "Link pages with [[ to see them here", bold(16.0), p.text);
    let sub = if options.hide_orphans { "Pages without links are hidden." } else { "Type [[ in a page and pick the page to link." };
    painter.text(c + vec2(0.0, 30.0), Align2::CENTER_CENTER, sub, font(13.0), p.muted);
}

/// A note at the top while no page links to another.
fn link_hint(painter: &Painter, canvas: Rect, p: &Palette) {
    let galley = painter.layout_no_wrap("Link pages with [[ to see them here".into(), font(12.5), p.muted);
    let size = galley.size() + vec2(24.0 + 20.0, 12.0);
    let pill = Rect::from_center_size(pos2(canvas.center().x, canvas.top() + 14.0 + size.y / 2.0), size);
    painter.rect(pill, CornerRadius::same(255), p.bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
    painter.text(pos2(pill.left() + 21.0, pill.center().y), Align2::CENTER_CENTER, ICON_LINK.codepoint, FontId::new(15.0, ICON_LINK.font_family()), p.muted);
    painter.galley(pos2(pill.left() + 32.0, pill.center().y - galley.size().y / 2.0), galley, p.muted);
}

/// Zoom out, zoom in and fit, in the bottom-right corner; returns whether one was clicked.
fn camera_buttons(ui: &mut Ui, g: &mut GraphState, canvas: Rect, p: &Palette) -> bool {
    let size = vec2(3.0 * 28.0 + 2.0 * 2.0 + 8.0, 36.0);
    let rect = Rect::from_min_size(canvas.right_bottom() - size - vec2(14.0, 14.0), size);
    let mut bar = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    bar.painter().rect(rect, CornerRadius::same(8), p.bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
    bar.add_space(4.0);
    bar.spacing_mut().item_spacing.x = 2.0;
    let zoom_out = camera_button(&mut bar, ICON_REMOVE, "Zoom out", p);
    let zoom_in = camera_button(&mut bar, ICON_ADD, "Zoom in", p);
    let fit = camera_button(&mut bar, ICON_FIT_SCREEN, "Fit to view", p);
    if zoom_out || zoom_in {
        g.zoom_by(canvas, if zoom_in { BUTTON_ZOOM } else { 1.0 / BUTTON_ZOOM });
    }
    if fit {
        g.auto_fit = true;
        g.glide = None;
    }
    zoom_out || zoom_in || fit
}

fn camera_button(ui: &mut Ui, icon: egui_material_icons::MaterialIcon, tip: &str, p: &Palette) -> bool {
    let resp = icon_button(ui, icon, tip, p);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    resp.clicked()
}
