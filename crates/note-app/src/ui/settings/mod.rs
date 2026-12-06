//! Settings: the current workspace (name and icon, members, invite links) and the account
//! (profile, appearance, server). The sections are listed on the left, or as tabs above the
//! content when the window is narrow.

mod ai;
mod appearance;
mod general;
mod invites;
mod members;
pub(crate) mod parts;
mod profile;
pub(crate) mod server;
mod voice;

use std::sync::atomic::{AtomicU64, Ordering};

use egui::{Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, ScrollArea, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{Id, Invite, Role};

use crate::app::State;
use crate::theme::{Palette, font};
use crate::ui::widgets;

/// Narrowest main area that still gets the list of sections beside the content.
const WIDE: f32 = 720.0;
const NAV_W: f32 = 210.0;
/// Widest content column.
const COLUMN: f32 = 640.0;

/// Numbers requests, so replies to superseded ones can be dropped.
static REQUESTS: AtomicU64 = AtomicU64::new(0);

fn next_request() -> u64 {
    REQUESTS.fetch_add(1, Ordering::Relaxed) + 1
}

/// A part of the settings page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Section {
    /// The workspace's name and icon; exporting, leaving or deleting it.
    #[default]
    General,
    Members,
    /// Invite links (owners only).
    Invites,
    Profile,
    Appearance,
    /// Asking AI and writing suggestions.
    Ai,
    /// Reading aloud and dictation.
    Voice,
    /// The programs that open attached PDFs, spreadsheets and decks.
    /// Which server, the signed-in account, and sharing the built-in server.
    Server,
}

impl Section {
    const WORKSPACE: [Section; 3] = [Section::General, Section::Members, Section::Invites];
    const ACCOUNT: [Section; 5] = [Section::Profile, Section::Appearance, Section::Ai, Section::Voice, Section::Server];

    pub fn label(self) -> &'static str {
        match self {
            Section::General => "General",
            Section::Members => "Members",
            Section::Invites => "Invites",
            Section::Profile => "Profile",
            Section::Appearance => "Appearance",
            Section::Ai => "AI",
            Section::Voice => "Voice",
            Section::Server => "Server & account",
        }
    }

    /// The label where the notes are: in a vault the server section is about the vault, for a
    /// guest about the hosted page.
    pub fn label_in(self, place: Place) -> &'static str {
        match (self, place) {
            (Section::Server, Place::Vault) => "Vault",
            (Section::Server, Place::Guest) => "Hosted page",
            (other, _) => other.label(),
        }
    }

    /// The label on a tab, where room is short.
    fn short_label(self, place: Place) -> &'static str {
        match (self, place) {
            (Section::Server, Place::Server) => "Server",
            (other, place) => other.label_in(place),
        }
    }

    fn icon(self) -> MaterialIcon {
        match self {
            Section::General => ICON_TUNE,
            Section::Members => ICON_GROUP,
            Section::Invites => ICON_PERSON_ADD,
            Section::Profile => ICON_ACCOUNT_CIRCLE,
            Section::Appearance => ICON_PALETTE,
            Section::Ai => ICON_AUTO_AWESOME,
            Section::Voice => ICON_RECORD_VOICE_OVER,
            Section::Server => ICON_DNS,
        }
    }
}

/// Where the notes are, which changes what some sections are about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Server,
    Vault,
    /// A page someone hosts on their Wi-Fi, joined as a guest.
    Guest,
}

fn place(st: &State) -> Place {
    if st.is_guest() {
        Place::Guest
    } else if st.is_vault() {
        Place::Vault
    } else {
        Place::Server
    }
}

#[derive(Default)]
pub struct SettingsState {
    /// The section on show (another one is shown when this one isn't available, e.g.
    /// Invites for someone who isn't an owner).
    pub section: Section,
    stale: bool,
    /// The frame this view was last drawn in, to notice coming back to it.
    last_frame: u64,
    /// Invite links of `invites_for`, newest first (owners only).
    invites: Option<Vec<Invite>>,
    invites_for: Option<Id>,
    invites_request: u64,
    /// Why the invite links couldn't be loaded.
    invites_error: Option<String>,
    general: general::Form,
    members: members::Form,
    invite_form: invites::Form,
    profile: profile::Form,
    network: server::Network,
}

impl SettingsState {
    /// Members or invites changed on the server: fetch them again.
    pub fn invalidate(&mut self) {
        self.stale = true;
    }

    /// The workspace's invite links, once loaded.
    pub fn invites(&self) -> Option<&[Invite]> {
        self.invites.as_deref()
    }
}

/// "an editor", for sentences about someone's role.
fn role_phrase(role: Role) -> &'static str {
    match role {
        Role::Owner => "an owner",
        Role::Editor => "an editor",
        Role::Viewer => "a viewer",
    }
}

/// Whether a section applies to the current workspace and role.
fn available(st: &State, section: Section) -> bool {
    match section {
        // A guest's page is someone else's: its name, members and the guest's own account are theirs.
        Section::General => st.workspace.is_some() && !st.is_guest(),
        // A vault is one person's.
        Section::Members => st.workspace.is_some() && !st.is_vault() && !st.is_guest(),
        Section::Invites => st.role() == Some(Role::Owner) && !st.is_vault() && !st.is_guest(),
        Section::Profile => !st.is_guest(),
        Section::Appearance | Section::Ai | Section::Voice | Section::Server => true,
    }
}

/// The chosen section, or the nearest one that's available.
fn current(st: &State) -> Section {
    let chosen = st.ui.settings.section;
    [chosen, Section::Members, Section::General, Section::Profile].into_iter().find(|s| available(st, *s)).unwrap_or(Section::Appearance)
}

pub fn show(ui: &mut Ui, st: &mut State) {
    refresh(ui, st);
    let section = current(st);
    st.ui.settings.section = section;
    let p = st.palette;
    let label = section.label_in(place(st));
    widgets::top_bar(ui, st, |ui, _| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.label(RichText::new("Settings").font(font(13.5)).color(p.muted));
        ui.label(RichText::new("  /  ").font(font(13.5)).color(p.faint));
        ui.label(RichText::new(label).font(font(13.5)).color(p.text));
    });
    let area = ui.available_rect_before_wrap();
    ui.allocate_rect(area, Sense::hover());
    let picked = if area.width() >= WIDE { wide(ui, st, area, section) } else { narrow(ui, st, area, section) };
    if let Some(s) = picked {
        st.ui.settings.section = s;
    }
    parts::fetch_images(st);
}

/// Refetches what may have changed: after a server notice, or when coming back here.
fn refresh(ui: &Ui, st: &mut State) {
    let frame = ui.ctx().cumulative_frame_nr();
    let owner = st.role() == Some(Role::Owner);
    let ws = st.workspace;
    let s = &mut st.ui.settings;
    let returning = frame > s.last_frame + 1;
    s.last_frame = frame;
    let stale = std::mem::take(&mut s.stale) || returning;
    if returning {
        s.network = server::Network::default();
        s.members = members::Form::default();
        s.invite_form.forget_messages();
    }
    if s.invites_for != ws {
        s.invites = None;
    }
    let invites = owner && ws.is_some() && (stale || s.invites_for != ws);
    if stale {
        st.load_members();
    }
    if invites {
        load_invites(st);
    }
}

fn load_invites(st: &mut State) {
    let Some(ws) = st.workspace else { return };
    let request = next_request();
    st.ui.settings.invites_for = Some(ws);
    st.ui.settings.invites_request = request;
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<Vec<Invite>>(&format!("/api/workspaces/{ws}/invites")).await }, move |st, res| {
        if st.ui.settings.invites_request != request || st.workspace != Some(ws) {
            return;
        }
        st.ui.settings.invites_error = None;
        match res {
            Ok(list) => st.ui.settings.invites = Some(list),
            // No longer an owner: the section goes away with the role.
            Err(e) if e.status == 403 => st.ui.settings.invites = Some(Vec::new()),
            Err(e) => st.ui.settings.invites_error = parts::form_error(st, e),
        }
    });
}

/// The list of sections beside the content. Returns a section clicked.
fn wide(ui: &mut Ui, st: &mut State, area: Rect, section: Section) -> Option<Section> {
    let p = st.palette;
    let block = NAV_W + COLUMN + 2.0 * 48.0;
    let left = area.left() + ((area.width() - block) / 2.0).max(0.0).floor();
    let nav_rect = Rect::from_min_max(pos2(left, area.top()), pos2(left + NAV_W, area.bottom()));
    ui.painter().vline(nav_rect.right(), area.y_range(), Stroke::new(1.0, p.border));
    let mut nav_ui = ui.new_child(UiBuilder::new().max_rect(nav_rect.shrink2(vec2(10.0, 0.0))).layout(Layout::top_down(Align::Min)));
    let picked = nav(&mut nav_ui, st, section);
    let content = Rect::from_min_max(pos2(nav_rect.right() + 1.0, area.top()), area.max);
    let mut content_ui = ui.new_child(UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)));
    body(&mut content_ui, st, section, 48.0);
    picked
}

/// Tabs above the content, for narrow windows. Returns a section clicked.
fn narrow(ui: &mut Ui, st: &mut State, area: Rect, section: Section) -> Option<Section> {
    let p = st.palette;
    let row = Rect::from_min_max(pos2(area.left() + 14.0, area.top()), pos2(area.right() - 14.0, area.top() + 38.0));
    let mut tabs = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Min).with_main_wrap(true)));
    tabs.spacing_mut().item_spacing = vec2(2.0, 0.0);
    let mut picked = None;
    for s in Section::WORKSPACE.into_iter().chain(Section::ACCOUNT).filter(|s| available(st, *s)) {
        if tab(&mut tabs, &p, s, s == section, place(st)).clicked() {
            picked = Some(s);
        }
    }
    let line = tabs.min_rect().bottom();
    ui.painter().hline(area.x_range(), line - 0.5, Stroke::new(1.0, p.border));
    let content = Rect::from_min_max(pos2(area.left(), line), area.max);
    let mut content_ui = ui.new_child(UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Min)));
    body(&mut content_ui, st, section, 24.0);
    picked
}

fn nav(ui: &mut Ui, st: &mut State, section: Section) -> Option<Section> {
    let p = st.palette;
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.add_space(28.0);
    let mut picked = None;
    if let Some(ws) = st.current_workspace().filter(|_| !st.is_guest()) {
        let name = crate::editor::view::truncate(&ws.name, 24);
        nav_heading(ui, &p, &name);
        for s in Section::WORKSPACE.into_iter().filter(|s| available(st, *s)) {
            if nav_row(ui, &p, s, s == section, Place::Server).clicked() {
                picked = Some(s);
            }
        }
        ui.add_space(16.0);
    }
    nav_heading(ui, &p, if st.is_vault() || st.is_guest() { "You" } else { "Account" });
    for s in Section::ACCOUNT.into_iter().filter(|s| available(st, *s)) {
        if nav_row(ui, &p, s, s == section, place(st)).clicked() {
            picked = Some(s);
        }
    }
    picked
}

fn nav_heading(ui: &mut Ui, p: &Palette, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
    ui.painter().text(pos2(rect.left() + 8.0, rect.center().y), Align2::LEFT_CENTER, text, font(12.0), p.muted);
}

/// A section in the list, like the sidebar's rows.
fn nav_row(ui: &mut Ui, p: &Palette, s: Section, active: bool, place: Place) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    let label = s.label_in(place);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, label));
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.selected);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    let icon = if (s, place) == (Section::Server, Place::Guest) { ICON_WIFI_TETHERING } else { s.icon() };
    ui.painter().text(pos2(rect.left() + 18.0, rect.center().y), Align2::CENTER_CENTER, icon.codepoint, FontId::new(18.0, icon.font_family()), p.muted);
    ui.painter().text(
        pos2(rect.left() + 36.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font(14.0),
        if active { p.text } else { p.text.gamma_multiply(0.9) },
    );
    resp
}

/// A section as a text tab, underlined when it's the one on show.
fn tab(ui: &mut Ui, p: &Palette, s: Section, active: bool, place: Place) -> egui::Response {
    let g = ui.painter().layout_no_wrap(s.short_label(place).to_owned(), font(13.5), Color32::PLACEHOLDER);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 38.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, active, s.label_in(place)));
    let color = if active || resp.hovered() { p.text } else { p.muted };
    ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - g.size().y / 2.0), g, color);
    if active {
        let bar = Rect::from_min_max(pos2(rect.left() + 6.0, rect.bottom() - 2.0), pos2(rect.right() - 6.0, rect.bottom()));
        ui.painter().rect_filled(bar, CornerRadius::same(1), p.text);
    }
    resp
}

/// The section's content in a scrolling column `pad` from the left.
fn body(ui: &mut Ui, st: &mut State, section: Section, pad: f32) {
    ScrollArea::vertical().id_salt(("settings-scroll", section)).auto_shrink([false, false]).show(ui, |ui| {
        let width = (ui.available_width() - 2.0 * pad).clamp(260.0, COLUMN);
        ui.horizontal(|ui| {
            ui.add_space(pad);
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(30.0);
                match section {
                    Section::General => general::show(ui, st),
                    Section::Members => members::show(ui, st),
                    Section::Invites => invites::show(ui, st),
                    Section::Profile => profile::show(ui, st),
                    Section::Appearance => appearance::show(ui, st),
                    Section::Ai => ai::show(ui, st),
                    Section::Voice => voice::show(ui, st),
                    Section::Server => server::show(ui, st),
                }
                ui.add_space(80.0);
            });
        });
    });
}
