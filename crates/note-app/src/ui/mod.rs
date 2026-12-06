//! Screens and shared UI state.

pub mod ask;
pub mod calendar;
pub mod code_edit;
pub mod emoji;
pub mod files;
pub mod gallery;
pub mod graph;
pub mod highlight;
pub mod health;
pub mod host;
pub mod icons;
pub mod images;
pub mod import;
pub mod page;
pub mod search;
pub mod settings;
pub mod share;
pub mod sidebar;
pub mod welcome;
pub mod voice;
pub mod widgets;

use std::collections::HashMap;
use std::time::Instant;

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, Modifiers, Ui, vec2};
use note_core::api::{Crumb, Id, Topic};

use crate::app::{Phase, Route, State, ToastKind};

/// A question before something that can't be undone.
pub struct Confirm {
    pub title: String,
    pub body: String,
    pub confirm: String,
    pub danger: bool,
    pub action: Box<dyn FnOnce(&mut State)>,
}

#[derive(Default)]
pub struct UiState {
    pub regroup_at: Option<Instant>,
    /// Focus the title of this page once it opens (new pages).
    pub focus_title: Option<Id>,
    pub search: Option<search::Search>,
    pub share: Option<share::ShareDialog>,
    pub host: Option<host::HostDialog>,
    pub import: Option<import::ImportDialog>,
    pub sidebar: sidebar::SidebarState,
    pub calendar: calendar::CalendarState,
    pub graph: graph::GraphState,
    pub health: health::HealthState,
    pub gallery: gallery::GalleryState,
    pub settings: settings::SettingsState,
    /// The Ask AI panel beside pages.
    pub ask: ask::AskPanel,
    pub images: images::ImageCache,
    pub confirm: Option<Confirm>,
    /// "Linked from" per page.
    pub backlinks: HashMap<Id, Vec<Crumb>>,
    pub backlinks_loading: Option<Id>,
    /// The page whose first focus (title or body) was already decided.
    pub autofocused: Option<Id>,
    /// The page whose `[[link]]` texts were brought up to date with the targets' titles.
    pub links_refreshed: Option<Id>,
}

impl UiState {
    pub fn on_workspace_change(&mut self) {
        self.calendar = calendar::CalendarState::default();
        self.graph = graph::GraphState::default();
        self.health = health::HealthState::default();
        self.gallery = gallery::GalleryState::default();
        self.settings = settings::SettingsState::default();
        self.backlinks.clear();
        self.search = None;
        if !matches!(self.import.as_ref().map(|d| &d.stage), Some(import::Stage::Importing { .. })) {
            self.import = None;
        }
    }

    pub fn on_route_change(&mut self, route: &Route) {
        self.search = None;
        // Pages may have changed since it was last open.
        if *route == Route::Gallery {
            self.gallery.invalidate();
        }
    }

    /// Marks data a server notice says changed.
    pub fn invalidate(&mut self, topic: &Topic) {
        match topic {
            Topic::Calendar { .. } => self.calendar.invalidate(),
            Topic::Health { .. } => {
                self.health.invalidate();
                self.calendar.invalidate();
            }
            Topic::Foods { .. } => self.health.invalidate_foods(),
            Topic::Links { .. } => {
                self.graph.invalidate();
                self.backlinks.clear();
            }
            Topic::Members { .. } => self.settings.invalidate(),
            Topic::Invites { .. } => self.settings.invalidate(),
            _ => {}
        }
    }

    pub fn invalidate_all(&mut self) {
        self.calendar.invalidate();
        self.health.invalidate();
        self.health.invalidate_foods();
        self.graph.invalidate();
        self.gallery.invalidate();
        self.settings.invalidate();
        self.backlinks.clear();
    }
}

/// Draws the whole window.
pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    ui.painter().rect_filled(ui.max_rect(), 0.0, p.bg);
    // Follow the OS theme when asked to.
    if st.prefs.theme == crate::theme::ThemePref::System {
        let dark = ui.ctx().system_theme() == Some(egui::Theme::Dark);
        if dark != st.palette.dark {
            st.apply_theme();
        }
    }
    match st.phase {
        Phase::Welcome(_) => welcome::show(ui, st),
        Phase::Opening(ref name) => {
            let text = format!("Opening {name}…");
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 30.0).max(0.0));
                ui.spinner();
                ui.add_space(10.0);
                ui.label(egui::RichText::new(text).size(13.0).color(p.muted));
            });
        }
        Phase::Loading => {
            ui.centered_and_justified(|ui| {
                ui.spinner();
            });
        }
        Phase::Ready => {
            let main = shell(ui, st);
            voice::bar(ui, st, main);
        }
    }
    toasts(ui, st);
    confirm_dialog(ui, st);
    files::quit_guard(ui, st);
}

/// "Page — Notes" in the window's title bar.
fn window_title(ui: &Ui, st: &State) {
    let title = match &st.route {
        Route::Page(id) => format!("{} — Notes", st.page_title(*id)),
        Route::Calendar => "Calendar — Notes".into(),
        Route::Graph => "Graph — Notes".into(),
        Route::Health => "Health — Notes".into(),
        Route::Gallery => "Gallery — Notes".into(),
        Route::Settings => "Settings — Notes".into(),
        Route::Home => "Notes".into(),
        Route::File(path) => format!("{} — Notes", path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())),
    };
    let id = egui::Id::unique("window-title");
    if ui.ctx().data(|d| d.get_temp::<String>(id)).as_deref() != Some(title.as_str()) {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
        ui.ctx().data_mut(|d| d.insert_temp(id, title));
    }
}

/// The window once signed in or a vault is open; returns where the main view is.
fn shell(ui: &mut Ui, st: &mut State) -> egui::Rect {
    shortcuts(ui, st);
    files::keys(ui, st);
    let (ctx, poster) = (ui.ctx().clone(), st.net.poster());
    st.files.recheck(&ctx, poster);
    window_title(ui, st);
    let p = st.palette;
    // Full, or a rail of icons (dragging the edge across the rail's width switches), or hidden
    // (⌘\ shows it again, and so does dragging its edge open).
    let frame = Frame::new().fill(p.sidebar).inner_margin(Margin::symmetric(8, 8));
    // Where the sidebar ends (files dragged from Files land on the page right of it).
    let mut sidebar_right = 0.0;
    let full_panel = egui::Panel::left("sidebar").resizable(true).default_size(st.prefs.sidebar_width).min_size(200.0).max_size(480.0).frame(frame);
    if st.prefs.sidebar_open {
        let rail = egui::Panel::left("sidebar-icons").resizable(true).exact_size(sidebar::RAIL).frame(frame);
        let was_full = !st.prefs.sidebar_icons;
        // A press on the edge starts a drag that may carry the sidebar in past the rail.
        let (pressed, down, pointer) = ui.input(|i| (i.pointer.primary_pressed().then(|| i.pointer.press_origin()).flatten(), i.pointer.primary_down(), i.pointer.latest_pos()));
        let grab = ui.style().interaction.resize_grab_radius_side + 2.0;
        if let Some(at) = pressed
            && (at.x - st.ui.sidebar.edge).abs() <= grab
        {
            st.ui.sidebar.edge_drag = Some(was_full);
        }
        if !down {
            st.ui.sidebar.edge_drag = None;
        }
        let mut full = was_full;
        let r = egui::Panel::show_switched(ui, &mut full, rail, full_panel, |ui, full| if full { sidebar::show(ui, st) } else { sidebar::rail(ui, st) });
        sidebar_right = r.response.rect.right();
        st.ui.sidebar.edge = sidebar_right;
        let w = r.response.rect.width();
        if full && !st.prefs.sidebar_icons && w >= 200.0 && (w - st.prefs.sidebar_width).abs() > 1.0 {
            st.prefs.sidebar_width = w;
        }
        // Switched by dragging the edge (the buttons change the preference themselves).
        if full != was_full {
            st.prefs.sidebar_icons = !full;
            st.prefs.save();
        }
        // Dragged on in past half the rail: hidden altogether, to come back as it was when the
        // drag started (dragging the window's edge out again opens it in the same gesture).
        if let (Some(from_full), Some(at)) = (st.ui.sidebar.edge_drag, pointer)
            && !full
            && at.x < r.response.rect.left() + sidebar::RAIL / 2.0
        {
            st.ui.sidebar.edge_drag = None;
            st.prefs.sidebar_icons = !from_full;
            sidebar::hide(st);
        }
    } else {
        let mut open = false;
        full_panel.show_collapsible(ui, &mut open, |ui| sidebar::show(ui, st));
        if open {
            st.prefs.sidebar_open = true;
            st.prefs.save();
        }
    }
    ask::show(ui, st);
    let main = egui::CentralPanel::no_frame().show(ui, |ui| match st.route.clone() {
        Route::Page(id) => page::show(ui, st, id),
        Route::Calendar => calendar::show(ui, st),
        Route::Graph => graph::show(ui, st),
        Route::Health => health::show(ui, st),
        Route::Gallery => gallery::show(ui, st),
        Route::Settings => settings::show(ui, st),
        Route::Home => home(ui, st),
        Route::File(_) => files::main(ui, st),
    });
    files::drag_ui(ui, st, sidebar_right);
    search::show(ui, st);
    share::show(ui, st);
    host::show(ui, st);
    import::show(ui, st);
    // While a file is shown, one dropped on the window is shown in its place (not imported).
    if matches!(st.route, Route::File(_)) {
        let dropped = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).find(|p| !p.as_os_str().is_empty()));
        if let Some(path) = dropped {
            st.open_path(path);
        }
    } else {
        import::drops(ui, st);
    }
    main.response.rect
}

/// Nothing open: a hint, or a button to start.
fn home(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    widgets::top_bar(ui, st, |_, _| {});
    ui.add_space(120.0);
    if st.workspace.is_none() && st.tree_loaded {
        // Not in any workspace (the last one was deleted, or we were removed from it).
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new("You're not in a workspace").font(crate::theme::bold(20.0)).color(p.muted));
            ui.add_space(6.0);
            ui.label(egui::RichText::new("Create one, or join someone's with the invite link they sent you.").color(p.muted));
            ui.add_space(14.0);
            if ui.button("Create a workspace").clicked() {
                st.ui.sidebar.new_workspace = Some(String::new());
            }
            ui.add_space(4.0);
            if ui.button("Join with an invite link").clicked() {
                st.ui.sidebar.join = Some(String::new());
            }
        });
        return;
    }
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new("No page open").font(crate::theme::bold(20.0)).color(p.muted));
        ui.add_space(8.0);
        if st.can_edit_workspace() {
            if ui.button("New page").clicked() {
                st.create_page(None, true);
            }
            ui.add_space(4.0);
            if ui.button("Import…").clicked() {
                import::open(st, None);
            }
        }
        ui.add_space(4.0);
        if ui.button("Open a file…").on_hover_text("Read a PDF, document, spreadsheet or other file of this computer  ⌘O").clicked() {
            files::pick_file(st);
        }
    });
}

fn shortcuts(ui: &mut Ui, st: &mut State) {
    let cmd = Modifiers::COMMAND;
    // ⌘K over selected text is the editor's "link" command, not search.
    let text_selected = st.editor.as_ref().is_some_and(|e| e.caret.as_ref().is_some_and(|(_, a, b)| a != b));
    if matches!(st.route, Route::Page(_)) && ui.input_mut(|i| i.consume_key(cmd, Key::J)) {
        ask::toggle(st);
    }
    // Tab on selected blocks indents them (the editor takes it): egui would move the focus to
    // the first button in the sidebar instead.
    if matches!(st.route, Route::Page(_)) && st.editor.as_ref().is_some_and(|e| !e.selected.is_empty()) && ui.memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(Key::Tab)) {
        ui.memory_mut(|m| m.move_focus(egui::FocusDirection::None));
    }
    if ui.input_mut(|i| i.consume_key(cmd, Key::O)) {
        files::pick_file(st);
        return;
    }
    let (search, sidebar, new_page, back, fwd, zin, zout, zreset) = ui.input_mut(|i| {
        (
            !text_selected && i.consume_key(cmd, Key::K),
            i.consume_key(cmd, Key::Backslash),
            i.consume_key(cmd, Key::N),
            i.consume_key(cmd, Key::OpenBracket),
            i.consume_key(cmd, Key::CloseBracket),
            i.consume_key(cmd, Key::Equals) || i.consume_key(cmd, Key::Plus),
            i.consume_key(cmd, Key::Minus),
            i.consume_key(cmd, Key::Num0),
        )
    });
    if search && !st.is_guest() {
        st.ui.search = if st.ui.search.is_some() { None } else { Some(search::Search::new(st)) };
    }
    if sidebar {
        st.prefs.sidebar_open = !st.prefs.sidebar_open;
        st.prefs.save();
    }
    if new_page && st.can_edit_workspace() {
        st.create_page(None, true);
    }
    if back {
        st.go_back();
    }
    if fwd {
        st.go_forward();
    }
    if zin || zout || zreset {
        st.prefs.zoom = if zreset { 1.0 } else { (st.prefs.zoom + if zin { 0.1 } else { -0.1 }).clamp(0.6, 2.0) };
        st.prefs.save();
        ui.ctx().set_zoom_factor(st.prefs.zoom);
    }
}

fn toasts(ui: &mut Ui, st: &mut State) {
    if st.toasts.is_empty() {
        return;
    }
    let p = st.palette;
    let mut run: Option<usize> = None;
    let mut close: Option<usize> = None;
    egui::Area::new(egui::Id::unique("toasts")).order(egui::Order::Foreground).anchor(Align2::RIGHT_BOTTOM, vec2(-16.0, -16.0)).show(ui.ctx(), |ui| {
        ui.vertical(|ui| {
            for (k, t) in st.toasts.iter().enumerate() {
                let fill = if p.dark { Color32::from_rgb(45, 45, 45) } else { Color32::from_rgb(32, 32, 32) };
                Frame::new().fill(fill).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(14, 10)).show(ui, |ui| {
                    ui.set_max_width(380.0);
                    ui.horizontal(|ui| {
                        let color = if t.kind == ToastKind::Error { Color32::from_rgb(255, 130, 120) } else { Color32::from_rgb(240, 240, 240) };
                        ui.label(egui::RichText::new(&t.text).color(color));
                        if let Some((label, _)) = &t.action
                            && ui.add(egui::Button::new(egui::RichText::new(label).color(Color32::WHITE).strong()).frame(false)).clicked()
                        {
                            run = Some(k);
                        }
                        if ui.add(egui::Button::new(egui_material_icons::icons::ICON_CLOSE.rich_text().size(15.0).color(Color32::from_gray(160))).frame(false)).clicked() {
                            close = Some(k);
                        }
                    });
                });
                ui.add_space(6.0);
            }
        });
    });
    if let Some(k) = run {
        let t = st.toasts.remove(k);
        if let Some((_, action)) = t.action {
            action(st);
        }
    } else if let Some(k) = close {
        st.toasts.remove(k);
    }
}

fn confirm_dialog(ui: &mut Ui, st: &mut State) {
    let Some(c) = &st.ui.confirm else { return };
    let p = st.palette;
    let mut decided: Option<bool> = None;
    let modal = egui::Modal::new(egui::Id::unique("confirm")).frame(widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        ui.set_width(360.0);
        ui.label(egui::RichText::new(&c.title).font(crate::theme::bold(16.0)));
        ui.add_space(4.0);
        ui.label(egui::RichText::new(&c.body).color(p.muted));
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let text = egui::RichText::new(&c.confirm).color(if c.danger { Color32::WHITE } else { p.text });
                let btn = egui::Button::new(text).fill(if c.danger { p.danger } else { p.hover });
                if ui.add(btn).clicked() || ui.input(|i| i.key_pressed(Key::Enter)) {
                    decided = Some(true);
                }
                if ui.button("Cancel").clicked() {
                    decided = Some(false);
                }
            });
        });
    });
    if modal.should_close() && decided.is_none() {
        decided = Some(false);
    }
    match decided {
        Some(true) => {
            if let Some(c) = st.ui.confirm.take() {
                (c.action)(st);
            }
        }
        Some(false) => st.ui.confirm = None,
        None => {}
    }
}
