//! The sidebar: Utility (Calendar, Graph, Health, Gallery), the page tree in sections with drag
//! and drop (between rows, onto the Notes or Private heading for the top level, into the open
//! page's body, and from sub-page blocks of the page), the computer's Files (`ui::files`), and
//! Search and Settings pinned under them. A vault's tree is one section, Notes (its favourites on
//! top, the trash last; the vault's menu on its heading); a server's has a workspace switcher
//! above and Favorites, Public, Private, Shared with me and Trash. Shown in full, or as a rail of
//! icons whose Notes and Files pop out.

use egui::{Align, Align2, CornerRadius, Frame, Id as EguiId, Key, Layout, Margin, Rect, RichText, Sense, Stroke, TextEdit, Ui, pos2, vec2};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;
use note_core::api::{CreateWorkspace, Id, Workspace};
use note_core::position::key_between_lenient;
use note_core::tree::{DropPlacement, TreeNode, can_drag, can_drop_on_parent, can_trash_page, compute_drop, live_children, move_into_shared_target};

use crate::app::{Route, State};
use crate::theme::{Palette, bold, font};
use crate::ui::emoji::{IconPick, page_icon_popup};
use crate::ui::{Confirm, widgets};

const ROW: f32 = 28.0;
const INDENT: f32 = 14.0;

#[derive(Default)]
pub struct SidebarState {
    pub renaming: Option<(Id, String)>,
    pub drag: Option<Id>,
    /// Where the pages being dragged would land: on a row, or the Private heading (the top
    /// level). Found again each frame.
    drop: Option<(Id, DropPlacement)>,
    to_top: bool,
    /// A page let go of outside the sidebar this frame: the open page's body may take it.
    pub dropped: Option<Id>,
    pub new_workspace: Option<String>,
    pub join: Option<String>,
    pub icon_for: Option<Id>,
    /// The page row a file dragged from Files is over (it's copied in when let go). Found again
    /// each frame.
    pub file_target: Option<Id>,
    /// A file dragged from Files is over the Notes heading: a new page for it.
    pub file_to_top: bool,
    /// Where the sidebar's edge was last frame.
    pub edge: f32,
    /// A drag started on that edge, and whether the sidebar was full then (dragging it in past
    /// the rail hides it; ⌘\ brings it back as it was).
    pub edge_drag: Option<bool>,
}

/// Hides the sidebar altogether (☰ in the top bar and ⌘\ bring it back).
pub fn hide(st: &mut State) {
    st.prefs.sidebar_open = false;
    st.prefs.save();
}

pub fn show(ui: &mut Ui, st: &mut State) {
    ui.spacing_mut().item_spacing.y = 1.0;
    st.ui.sidebar.drop = None;
    st.ui.sidebar.to_top = false;
    st.ui.sidebar.dropped = None;
    st.ui.sidebar.file_target = None;
    st.ui.sidebar.file_to_top = false;
    let vault = st.is_vault();
    // A vault has no workspaces to switch between: its menu is on the Notes heading. A guest
    // has one page, someone else's.
    if st.is_guest() {
        guest_header(ui, st);
        ui.add_space(6.0);
    } else if !vault {
        workspace_switcher(ui, st);
        ui.add_space(6.0);
    }
    egui::Panel::bottom("sidebar-bottom").resizable(false).show_separator_line(false).frame(Frame::NONE.inner_margin(Margin { top: 6, ..Margin::ZERO })).show(ui, |ui| bottom_bar(ui, st));

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        utility(ui, st);
        ui.add_space(8.0);
        sections(ui, st);
        ui.add_space(40.0);
    });

    finish_drag(ui, st);
    rename_commit(ui, st);
    workspace_dialogs(ui, st);
}

/// The page tree's sections (a vault's Notes; a server's Favorites, Public, Private, Shared with
/// me and Trash): in the sidebar, or popped out of the rail.
fn sections(ui: &mut Ui, st: &mut State) {
    sections_but_files(ui, st);
    ui.add_space(10.0);
    files_section(ui, st);
}

/// The page tree's sections (in the rail's Notes, without Files).
fn sections_but_files(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let vault = st.is_vault();
    if !st.tree_loaded {
        ui.add_space(12.0);
        ui.spinner();
        return;
    }
    let favorites: Vec<Id> = st.tree.favorites.iter().copied().filter(|id| st.pages.get(id).is_some_and(|p| p.is_live())).collect();
    let groups = st.groups.clone();
    if st.is_guest() {
        // The hosted page and what's inside it, then what was put in the trash there.
        if section(ui, st, "Hosted page", None) {
            for s in &groups.shared_with_me {
                tree_row(ui, st, &s.node, 0, "hosted");
            }
            if groups.shared_with_me.is_empty() {
                ui.label(RichText::new("    It isn't there any more").size(12.5).color(p.faint));
            }
        }
        if !groups.trash.is_empty() {
            ui.add_space(12.0);
            trash_section(ui, st, &groups.trash);
        }
        return;
    }
    if !vault {
        if !favorites.is_empty() && section(ui, st, "Favorites", None) {
            for id in &favorites {
                if let Some(node) = node_of(st, *id) {
                    tree_row(ui, st, &node, 0, "fav");
                }
            }
        }
        if !groups.public_roots.is_empty() && section(ui, st, "Public", Some("Pages you shared")) {
            for n in &groups.public_roots {
                tree_row(ui, st, n, 0, "pub");
            }
        }
    }
    let can_create = st.can_edit_workspace();
    let add_private = can_create.then_some(ICON_ADD);
    let (open, heading) = section_header(ui, st, if vault { "Notes" } else { "Private" }, add_private, vault.then_some(Menu::Vault));
    top_level_drop(ui, st, heading);
    if open {
        if vault && !favorites.is_empty() {
            favorites_group(ui, st, &favorites);
        }
        for n in &groups.private_roots {
            tree_row(ui, st, n, 0, "priv");
        }
        if groups.private_roots.is_empty() {
            ui.label(RichText::new("    No pages yet").size(12.5).color(p.faint));
        }
        if can_create {
            let r = plain_row(ui, &p, ICON_ADD, "New page", false);
            if r.clicked() {
                st.create_page(None, true);
            }
        }
        if vault {
            ui.add_space(4.0);
            trash_section(ui, st, &groups.trash);
        }
    }
    if !vault {
        if !groups.shared_with_me.is_empty() && section(ui, st, "Shared with me", None) {
            for s in &groups.shared_with_me {
                let resp = tree_row(ui, st, &s.node, 0, "shared");
                if let Some(by) = &s.shared_by {
                    resp.on_hover_text(format!("Shared by {by}"));
                }
            }
        }
        ui.add_space(12.0);
        trash_section(ui, st, &groups.trash);
    }
}

/// The computer's files, under their heading.
fn files_section(ui: &mut Ui, st: &mut State) {
    if section_header(ui, st, "Files", None, Some(Menu::Files)).0 {
        crate::ui::files::tree_ui(ui, st);
    }
}

/// Calendar, Graph, Health and (in a vault) Gallery, under a heading that stays closed until
/// it's opened.
fn utility(ui: &mut Ui, st: &mut State) {
    // A guest's page has no calendar, graph or health log of its own.
    if st.is_guest() {
        return;
    }
    let open = st.prefs.utility_open;
    if heading(ui, st, "Utility", open, None, None).0 {
        st.prefs.utility_open = !open;
        st.prefs.save();
    }
    if !open {
        return;
    }
    nav_row(ui, st, ICON_CALENDAR_MONTH, "Calendar", None, st.route == Route::Calendar, |st| st.navigate(Route::Calendar));
    nav_row(ui, st, ICON_HUB, "Graph", None, st.route == Route::Graph, |st| st.navigate(Route::Graph));
    nav_row(ui, st, ICON_FAVORITE, "Health", None, st.route == Route::Health, |st| st.navigate(Route::Health));
    if st.is_vault() {
        nav_row(ui, st, ICON_PHOTO_LIBRARY, "Gallery", None, st.route == Route::Gallery, |st| st.navigate(Route::Gallery));
    }
}

/// A vault's favourite pages, at the top of Notes under a row that folds them away.
fn favorites_group(ui: &mut Ui, st: &mut State, favorites: &[Id]) {
    let p = st.palette;
    let open = !st.prefs.collapsed_sections.contains("Favorites");
    if plain_row(ui, &p, ICON_STAR, "Favorites", false).clicked() {
        if open {
            st.prefs.collapsed_sections.insert("Favorites".into());
        } else {
            st.prefs.collapsed_sections.remove("Favorites");
        }
        st.prefs.save();
    }
    if open {
        for id in favorites {
            if let Some(node) = node_of(st, *id) {
                tree_row(ui, st, &node, 1, "fav");
            }
        }
    }
}

/// Search and Settings, pinned under the sections.
fn bottom_bar(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let gear = Rect::from_min_max(pos2(rect.right() - ROW - 4.0, rect.top()), rect.max);
    let close = gear.translate(vec2(-(ROW + 6.0), 0.0));
    let fold = close.translate(vec2(-(ROW + 6.0), 0.0));
    // Search is the notes' own: a guest's page is searched in its host's Notes.
    if !st.is_guest() {
        let search = ui.interact(Rect::from_min_max(rect.min, pos2(fold.left() - 4.0, rect.bottom())), EguiId::unique("sidebar-search"), Sense::click());
        paint_row(ui, &p, &search, ICON_SEARCH, "Search", false);
        ui.painter().text(pos2(search.rect.right() - 8.0, search.rect.center().y), Align2::RIGHT_CENTER, "⌘K", font(11.5), p.faint);
        if search.clicked() {
            st.ui.search = Some(crate::ui::search::Search::new(st));
        }
    }
    if icon_at(ui, &p, fold, ICON_LEFT_PANEL_CLOSE, "Icons only", false).on_hover_text("Icons only").clicked() {
        st.prefs.sidebar_icons = true;
        st.prefs.save();
    }
    if icon_at(ui, &p, close, ICON_KEYBOARD_DOUBLE_ARROW_LEFT, "Hide sidebar", false).on_hover_text("Hide sidebar  ⌘\\").clicked() {
        hide(st);
    }
    let settings = ui.interact(gear, EguiId::unique("sidebar-settings"), Sense::click());
    settings.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Settings"));
    let active = st.route == Route::Settings;
    if active || settings.hovered() {
        ui.painter().rect_filled(gear, CornerRadius::same(5), if active { p.selected } else { p.hover });
    }
    ui.painter().text(gear.center(), Align2::CENTER_CENTER, ICON_SETTINGS.codepoint, egui::FontId::new(18.0, ICON_SETTINGS.font_family()), if active { p.text } else { p.muted });
    if settings.on_hover_text("Settings").clicked() {
        st.navigate(Route::Settings);
    }
}

fn node_of(st: &State, id: Id) -> Option<TreeNode> {
    let page = st.pages.get(&id)?.clone();
    let mut children: Vec<&note_core::api::Page> = st.pages.values().filter(|p| p.parent_id == Some(id) && p.is_live()).collect();
    children.sort_by(|a, b| note_core::tree::compare_pages(a, b));
    Some(TreeNode { page, children: children.into_iter().filter_map(|c| node_of(st, c.id)).collect() })
}

/// A collapsible section header; returns whether it's open.
fn section(ui: &mut Ui, st: &mut State, title: &str, _tip: Option<&str>) -> bool {
    section_header(ui, st, title, None, None).0
}

/// Pages being dragged: a sidebar row, or sub-page blocks of the open page.
fn dragged(st: &State) -> Option<Vec<Id>> {
    st.ui.sidebar.drag.map(|d| vec![d]).or_else(|| st.editor.as_ref().and_then(|e| e.dragged_pages()))
}

/// Whether every one of `pages` may go under `parent` (`None`: the top level).
fn may_drop(st: &State, pages: &[Id], parent: Option<Id>) -> bool {
    let me_email = st.me.as_ref().map(|m| m.email.clone()).unwrap_or_default();
    let ws = st.workspace.unwrap_or_default();
    pages.iter().all(|p| note_core::tree::can_move(&st.tree.pages, *p, parent) && can_drop_on_parent(*p, parent, &st.tree, &me_email, ws, st.can_edit_workspace()))
}

/// The Notes (or Private) heading takes dragged pages to the top level, and a file dragged from
/// Files into a new page.
fn top_level_drop(ui: &mut Ui, st: &mut State, heading: Rect) {
    if st.files.dragging.is_some() {
        if st.can_edit_workspace() && ui.ctx().pointer_latest_pos().is_some_and(|pos| heading.contains(pos)) {
            ui.painter().rect_stroke(heading, CornerRadius::same(5), Stroke::new(2.0, st.palette.selection.gamma_multiply(3.0)), egui::StrokeKind::Inside);
            st.ui.sidebar.file_to_top = true;
        }
        return;
    }
    let Some(pages) = dragged(st) else { return };
    let over = ui.ctx().pointer_interact_pos().is_some_and(|pos| heading.contains(pos));
    if over && may_drop(st, &pages, None) {
        ui.painter().rect_stroke(heading, CornerRadius::same(5), Stroke::new(2.0, st.palette.selection.gamma_multiply(3.0)), egui::StrokeKind::Inside);
        st.ui.sidebar.to_top = true;
    }
}

/// The rail's width, its frame's margins included.
pub const RAIL: f32 = 52.0;

/// The sidebar as a rail of icons: Utility's four, Notes and Files (their trees pop out over the
/// page and go once something is opened), and Search, the full sidebar and Settings at the
/// bottom.
pub fn rail(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    ui.spacing_mut().item_spacing.y = 2.0;
    st.ui.sidebar.drop = None;
    st.ui.sidebar.to_top = false;
    st.ui.sidebar.dropped = None;
    st.ui.sidebar.file_target = None;
    st.ui.sidebar.file_to_top = false;
    egui::Panel::bottom("rail-bottom").resizable(false).show_separator_line(false).frame(Frame::NONE).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        if !st.is_guest() && rail_button(ui, &p, ICON_SEARCH, "Search", false).on_hover_text("Search  ⌘K").clicked() {
            st.ui.search = Some(crate::ui::search::Search::new(st));
        }
        if rail_button(ui, &p, ICON_LEFT_PANEL_OPEN, "Full sidebar", false).on_hover_text("Full sidebar").clicked() {
            st.prefs.sidebar_icons = false;
            st.prefs.save();
        }
        if rail_button(ui, &p, ICON_KEYBOARD_DOUBLE_ARROW_LEFT, "Hide sidebar", false).on_hover_text("Hide sidebar  ⌘\\").clicked() {
            hide(st);
        }
        if rail_button(ui, &p, ICON_SETTINGS, "Settings", st.route == Route::Settings).on_hover_text("Settings").clicked() {
            st.navigate(Route::Settings);
        }
    });
    let mut utilities = vec![(ICON_CALENDAR_MONTH, "Calendar", Route::Calendar), (ICON_HUB, "Graph", Route::Graph), (ICON_FAVORITE, "Health", Route::Health)];
    if st.is_vault() {
        utilities.push((ICON_PHOTO_LIBRARY, "Gallery", Route::Gallery));
    }
    if st.is_guest() {
        utilities.clear();
    }
    for (icon, name, route) in utilities {
        if rail_button(ui, &p, icon, name, st.route == route).on_hover_text(name).clicked() {
            st.navigate(route);
        }
    }
    ui.add_space(4.0);
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 9.0), Sense::hover());
    ui.painter().hline(line.x_range().shrink(6.0), line.center().y, Stroke::new(1.0, p.border));
    let name = if st.is_vault() { "Notes" } else { "Pages" };
    let notes = rail_button(ui, &p, ICON_DESCRIPTION, name, matches!(st.route, Route::Page(_))).on_hover_text(name);
    pop_out(ui, st, &notes, sections_but_files);
    let files = rail_button(ui, &p, ICON_FOLDER, "Files", matches!(st.route, Route::File(_))).on_hover_text("Files");
    pop_out(ui, st, &files, crate::ui::files::tree_ui);
    finish_drag(ui, st);
    rename_commit(ui, st);
    workspace_dialogs(ui, st);
}

/// `contents` popped out of a rail's icon, over the page; it goes once something is opened.
fn pop_out(ui: &mut Ui, st: &mut State, icon: &egui::Response, contents: fn(&mut Ui, &mut State)) {
    let popup = egui::Popup::from_toggle_button_response(icon).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).align(egui::RectAlign::RIGHT_START).gap(14.0).width(280.0);
    let popup_id = popup.get_id();
    let before = st.route.clone();
    let max_height = (ui.ctx().content_rect().height() - icon.rect.top() - 16.0).max(200.0);
    popup.show(|ui| {
        // As tall as there's room for, once the tree needs scrolling.
        egui::ScrollArea::vertical().max_height(max_height).min_scrolled_height(max_height).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            contents(ui, st);
        });
    });
    // Something opened: the tree goes, and the page or file has the room.
    if st.route != before {
        egui::Popup::close_id(ui.ctx(), popup_id);
    }
}

/// An icon of the rail, filled while it's the open one or hovered.
fn rail_button(ui: &mut Ui, p: &Palette, icon: MaterialIcon, name: &str, active: bool) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
    icon_at(ui, p, rect, icon, name, active)
}

/// A button showing only `icon`, named `name` (for screen readers and tests), at `rect`.
fn icon_at(ui: &mut Ui, p: &Palette, rect: Rect, icon: MaterialIcon, name: &str, active: bool) -> egui::Response {
    let resp = ui.interact(rect, EguiId::unique(("icon-button", name)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    if active || resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), if active { p.selected } else { p.hover });
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(19.0, icon.font_family()), if active { p.text } else { p.muted });
    resp
}

/// A collapsible section header: whether it's open, and where it is. `menu`: the vault's menu
/// on it.
fn section_header(ui: &mut Ui, st: &mut State, title: &str, add: Option<MaterialIcon>, menu: Option<Menu>) -> (bool, Rect) {
    let open = !st.prefs.collapsed_sections.contains(title);
    let (clicked, rect) = heading(ui, st, title, open, add, menu);
    if clicked {
        if open {
            st.prefs.collapsed_sections.insert(title.to_owned());
        } else {
            st.prefs.collapsed_sections.remove(title);
        }
        st.prefs.save();
    }
    (open, rect)
}

/// A menu on a section's heading.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    /// The vault's: where it is, other vaults, importing, closing.
    Vault,
    /// Files': opening a file, hidden files.
    Files,
}

/// A section's heading: its title, a chevron (shown while it's closed, or hovered), and buttons
/// for a new page (`add`, while hovered) and a menu. Returns whether the heading itself was
/// clicked (to open or close it), and where it is.
fn heading(ui: &mut Ui, st: &mut State, title: &str, open: bool, add: Option<MaterialIcon>, menu: Option<Menu>) -> (bool, Rect) {
    let p = st.palette;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    ui.painter().text(pos2(rect.left() + 6.0, rect.center().y), Align2::LEFT_CENTER, title, font(12.0), p.muted);
    if resp.hovered() || !open {
        let glyph = if open { ICON_EXPAND_MORE } else { ICON_CHEVRON_RIGHT };
        let x = rect.left() + 12.0 + ui.painter().layout_no_wrap(title.to_owned(), font(12.0), p.muted).size().x;
        ui.painter().text(pos2(x, rect.center().y), Align2::LEFT_CENTER, glyph.codepoint, egui::FontId::new(16.0, glyph.font_family()), p.muted);
    }
    let mut on_button = false;
    let mut right = rect.right() - 14.0;
    let vault = st.vault_path();
    if let Some(menu) = menu.filter(|m| *m != Menu::Vault || vault.is_some()) {
        let (name, about) = match menu {
            Menu::Vault => ("Vault menu", "This vault: other vaults, importing, closing"),
            Menu::Files => ("Files menu", "Opening a file, hidden files"),
        };
        let r = Rect::from_center_size(pos2(right, rect.center().y), vec2(22.0, 22.0));
        let b = ui.interact(r, EguiId::unique(("section-menu", title)), Sense::click());
        b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        if b.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(4), p.hover);
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, ICON_MORE_HORIZ.codepoint, egui::FontId::new(17.0, ICON_MORE_HORIZ.font_family()), p.muted);
        let b = b.on_hover_text(about);
        on_button |= b.clicked();
        egui::Popup::menu(&b).width(260.0).show(|ui| match (menu, &vault) {
            (Menu::Vault, Some(path)) => vault_menu(ui, st, path),
            _ => crate::ui::files::menu(ui, st),
        });
        right -= 24.0;
    }
    if let Some(icon) = add
        && (resp.hovered() || ui.rect_contains_pointer(rect))
    {
        let r = Rect::from_center_size(pos2(right, rect.center().y), vec2(22.0, 22.0));
        let b = ui.interact(r, EguiId::unique(("section-add", title)), Sense::click()).on_hover_text("New page");
        if b.hovered() {
            ui.painter().rect_filled(r, CornerRadius::same(4), p.hover);
        }
        ui.painter().text(r.center(), Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(17.0, icon.font_family()), p.muted);
        if b.clicked() {
            on_button = true;
            st.create_page(None, true);
        }
    }
    (resp.clicked() && !on_button, rect)
}

fn plain_row(ui: &mut Ui, p: &Palette, icon: MaterialIcon, label: &str, active: bool) -> egui::Response {
    let (_, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    paint_row(ui, p, &resp, icon, label, active);
    resp
}

/// A row's look: its icon and label, filled while it's the open one or hovered.
fn paint_row(ui: &Ui, p: &Palette, resp: &egui::Response, icon: MaterialIcon, label: &str, active: bool) {
    let rect = resp.rect;
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.selected);
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    ui.painter().text(pos2(rect.left() + 16.0, rect.center().y), Align2::CENTER_CENTER, icon.codepoint, egui::FontId::new(18.0, icon.font_family()), p.muted);
    ui.painter().text(pos2(rect.left() + 32.0, rect.center().y), Align2::LEFT_CENTER, label, font(14.0), if active { p.text } else { p.text.gamma_multiply(0.9) });
}

fn nav_row(ui: &mut Ui, st: &mut State, icon: MaterialIcon, label: &str, shortcut: Option<&str>, active: bool, action: impl FnOnce(&mut State)) {
    let p = st.palette;
    let resp = plain_row(ui, &p, icon, label, active);
    if let Some(s) = shortcut
        && resp.hovered()
    {
        ui.painter().text(pos2(resp.rect.right() - 8.0, resp.rect.center().y), Align2::RIGHT_CENTER, s, font(11.5), p.faint);
    }
    if resp.clicked() {
        action(st);
    }
}

/// A guest's heading: the page someone hosts, who hosts it, and leaving it.
fn guest_header(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    ui.painter().text(pos2(rect.left() + 14.0, rect.center().y), Align2::CENTER_CENTER, ICON_WIFI_TETHERING.codepoint, egui::FontId::new(18.0, ICON_WIFI_TETHERING.font_family()), p.accent);
    let leave = Rect::from_min_max(pos2(rect.right() - 58.0, rect.center().y - 13.0), pos2(rect.right() - 4.0, rect.center().y + 13.0));
    let max = (leave.left() - rect.left() - 40.0).max(20.0);
    let title = parts_one_line(ui, &st.guest_title(), bold(14.0), p.text, max);
    ui.painter().galley(pos2(rect.left() + 30.0, rect.top() + 4.0), title, p.text);
    let by = parts_one_line(ui, &format!("Hosted by {}", st.guest_host()), font(12.0), p.muted, max);
    ui.painter().galley(pos2(rect.left() + 30.0, rect.top() + 24.0), by, p.muted);
    let resp = ui.interact(leave, EguiId::unique("leave-hosted"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Leave"));
    ui.painter().rect_stroke(leave, CornerRadius::same(6), Stroke::new(1.0, if resp.hovered() { p.faint } else { p.border }), egui::StrokeKind::Inside);
    ui.painter().text(leave.center(), Align2::CENTER_CENTER, "Leave", font(12.5), if resp.hovered() { p.text } else { p.muted });
    if resp.on_hover_text("Back to your own notes").clicked() {
        st.leave_hosted(None);
    }
}

/// Text cut to one line of `width`.
fn parts_one_line(ui: &Ui, text: &str, font: egui::FontId, color: egui::Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    crate::ui::settings::parts::one_line(ui, text, font, color, width)
}

fn workspace_switcher(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let ws = st.current_workspace().cloned();
    let name = ws.as_ref().map(|w| w.name.clone()).unwrap_or_else(|| "No workspace".into());
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    let icon = ws.as_ref().and_then(|w| w.icon.clone()).unwrap_or_else(|| name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default());
    let badge = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(22.0, 22.0));
    ui.painter().rect_filled(badge, CornerRadius::same(5), if p.dark { p.hover.gamma_multiply(2.0) } else { egui::Color32::from_rgb(232, 232, 230) });
    ui.painter().text(badge.center(), Align2::CENTER_CENTER, icon, font(13.0), p.text);
    let title = crate::editor::view::truncate(&name, 22);
    ui.painter().text(pos2(rect.left() + 34.0, rect.center().y), Align2::LEFT_CENTER, title, bold(14.0), p.text);
    ui.painter().text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, ICON_UNFOLD_MORE.codepoint, egui::FontId::new(16.0, ICON_UNFOLD_MORE.font_family()), p.muted);

    let workspaces: Vec<Workspace> = st.workspaces.clone();
    let me = st.me.clone();
    if let Some(path) = st.vault_path() {
        egui::Popup::menu(&resp).width(rect.width().max(260.0)).show(|ui| vault_menu(ui, st, &path));
        return;
    }
    egui::Popup::menu(&resp).width(rect.width().max(240.0)).show(|ui| {
        if let Some(me) = &me {
            ui.label(RichText::new(&me.email).size(12.0).color(p.muted));
            ui.add_space(4.0);
        }
        for w in &workspaces {
            let label = format!("{}  {}", w.icon.clone().unwrap_or_else(|| "▪".into()), w.name);
            let current = Some(w.id) == st.workspace;
            if ui.selectable_label(current, label).clicked() {
                st.switch_workspace(w.id);
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Create workspace").clicked() {
            st.ui.sidebar.new_workspace = Some(String::new());
            ui.close();
        }
        if ui.button("Join with an invite link").clicked() {
            st.ui.sidebar.join = Some(String::new());
            ui.close();
        }
        if st.can_edit_workspace() && ui.button("Import…").clicked() {
            ui.close();
            crate::ui::import::open(st, None);
        }
        ui.separator();
        if ui.button("Settings").clicked() {
            st.navigate(Route::Settings);
            ui.close();
        }
        if ui.button("Sign out").clicked() {
            st.sign_out();
            ui.close();
        }
    });
}

/// The menu of a vault: where it is, other vaults, importing and closing it.
fn vault_menu(ui: &mut Ui, st: &mut State, path: &std::path::Path) {
    let p = st.palette;
    ui.label(RichText::new(crate::ui::welcome::short_path(path)).size(12.0).color(p.muted));
    ui.add_space(4.0);
    if ui.button(format!("Show in {}", file_manager())).clicked() {
        reveal(path);
        ui.close();
    }
    let others: Vec<String> = st.prefs.recent_vaults.iter().filter(|v| std::path::Path::new(v) != path && std::path::Path::new(v).is_dir()).take(5).cloned().collect();
    if !others.is_empty() {
        ui.separator();
        for other in others {
            let name = std::path::Path::new(&other).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| other.clone());
            if ui.button(format!("{}  {name}", ICON_FOLDER.codepoint)).on_hover_text(&other).clicked() {
                ui.close();
                open_vault(st, other.into());
            }
        }
    }
    ui.separator();
    if ui.button("Open another vault…").clicked() {
        ui.close();
        if let Some(dir) = rfd::FileDialog::new().set_title("Open a folder as a vault").pick_folder() {
            open_vault(st, dir);
        }
    }
    if st.can_edit_workspace() && ui.button("Import…").clicked() {
        ui.close();
        crate::ui::import::open(st, None);
    }
    // One Notes is in one place at a time: the vault closes (and stops hosting its pages) and
    // opens again on leaving.
    let about = if st.hosting.is_empty() { "Closes this vault, then opens the link someone sent you. Leaving brings you back here." } else { "Stops hosting your pages and closes this vault, then opens the link someone sent you. Leaving brings you back here." };
    if ui.button("Join a hosted page…").on_hover_text(about).clicked() {
        ui.close();
        st.close_vault();
        st.phase = crate::app::Phase::Welcome(Box::new(crate::ui::welcome::Welcome::connect()));
    }
    ui.separator();
    if ui.button("Close vault").clicked() {
        ui.close();
        st.close_vault();
    }
}

fn open_vault(st: &mut State, path: std::path::PathBuf) {
    if let Err(e) = st.open_vault(path) {
        st.error(format!("Couldn't open the vault: {e}"));
    }
}

/// This computer's file manager, by name ("Show in Finder").
pub fn file_manager() -> &'static str {
    if cfg!(target_os = "macos") {
        "Finder"
    } else if cfg!(windows) {
        "File Explorer"
    } else {
        "the file manager"
    }
}

/// Shows a folder in Finder (or the system's file manager); a file opens in its usual app.
pub fn reveal(path: &std::path::Path) {
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let program = "xdg-open";
    let _ = std::process::Command::new(program).arg(path).spawn();
}

/// One page in the tree, with its children when expanded. Returns the row's response.
fn tree_row(ui: &mut Ui, st: &mut State, node: &TreeNode, depth: usize, section: &str) -> egui::Response {
    let p = st.palette;
    let page = &node.page;
    let id = page.id;
    let open = st.prefs.expanded.contains(&id);
    let active = st.route == Route::Page(id);
    let row_id = EguiId::unique(("tree-row", section, id));
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, page.display_title()));
    let me_email = st.me.as_ref().map(|m| m.email.clone()).unwrap_or_default();
    let draggable = can_drag(page, &st.tree, &me_email);

    // Background.
    let dragging_this = st.ui.sidebar.drag == Some(id);
    let moving = dragged(st);
    if active {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.selected);
    } else if resp.hovered() && moving.is_none() {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }
    // A file dragged from Files over the row: copied into this page when let go.
    if st.files.dragging.is_some() && ui.ctx().pointer_latest_pos().is_some_and(|pos| rect.contains(pos)) && st.access(id).is_some_and(|a| a.can_edit()) {
        ui.painter().rect_stroke(rect, CornerRadius::same(5), Stroke::new(2.0, p.selection.gamma_multiply(3.0)), egui::StrokeKind::Inside);
        st.ui.sidebar.file_target = Some(id);
    }
    let x0 = rect.left() + 4.0 + depth as f32 * INDENT;

    // The page icon; hovering the row turns it into the expand arrow (like Notion).
    let arrow = Rect::from_center_size(pos2(x0 + 11.0, rect.center().y), vec2(20.0, 22.0));
    let arrow_resp = ui.interact(arrow, row_id.with("arrow"), Sense::click());
    let has_children = !node.children.is_empty();
    if resp.hovered() || arrow_resp.hovered() {
        if arrow_resp.hovered() {
            ui.painter().rect_filled(arrow, CornerRadius::same(4), p.hover);
        }
        let glyph = if open { ICON_EXPAND_MORE } else { ICON_CHEVRON_RIGHT };
        let c = if has_children { p.muted } else { p.faint };
        ui.painter().text(arrow.center(), Align2::CENTER_CENTER, glyph.codepoint, egui::FontId::new(18.0, glyph.font_family()), c);
    } else {
        draw_icon(ui, page.icon.as_deref(), arrow.center(), &p);
    }
    if arrow_resp.clicked() {
        if open {
            st.prefs.expanded.remove(&id);
        } else {
            st.prefs.expanded.insert(id);
        }
        st.prefs.save();
    }
    let text_x = x0 + 26.0;

    // Title, or the rename field.
    let renaming = st.ui.sidebar.renaming.as_ref().is_some_and(|(r, _)| *r == id);
    // Not `hovered`: pressing ⋯ makes only ⋯ hovered, and it has to be there for its click
    // to count. They stay while its menu is open.
    let menu_open = egui::Popup::is_id_open(ui.ctx(), row_id.with("more").with("popup"));
    let actions_w = if (resp.contains_pointer() && moving.is_none()) || menu_open || st.ui.sidebar.icon_for == Some(id) { 50.0 } else { 0.0 };
    if renaming {
        let r = Rect::from_min_max(pos2(text_x - 2.0, rect.top() + 2.0), pos2(rect.right() - 4.0, rect.bottom() - 2.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r));
        if let Some((_, text)) = &mut st.ui.sidebar.renaming {
            let te = child.add(TextEdit::singleline(text).desired_width(r.width()).margin(egui::Margin::symmetric(4, 2)));
            // Enter or clicking elsewhere saves; the field takes focus when renaming starts.
            if te.lost_focus() {
                child.ctx().data_mut(|d| d.insert_temp(EguiId::unique("rename-commit"), true));
            } else if !te.has_focus() {
                te.request_focus();
            }
        }
    } else {
        let max_w = rect.right() - text_x - actions_w - 6.0;
        let mut title = page.display_title().to_owned();
        let shared_icon = section == "pub" && depth == 0;
        let galley = ui.painter().layout_no_wrap(title.clone(), font(14.0), p.text);
        if galley.size().x > max_w {
            while !title.is_empty() && ui.painter().layout_no_wrap(format!("{title}…"), font(14.0), p.text).size().x > max_w {
                title.pop();
            }
            title.push('…');
        }
        let color = if page.title.is_empty() { p.muted } else { p.text };
        ui.painter().text(pos2(text_x, rect.center().y), Align2::LEFT_CENTER, title, font(14.0), color);
        if st.hosting.contains_key(&id) && actions_w == 0.0 {
            ui.painter().text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, ICON_WIFI_TETHERING.codepoint, egui::FontId::new(15.0, ICON_WIFI_TETHERING.font_family()), p.accent);
        } else if shared_icon && actions_w == 0.0 {
            ui.painter().text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, ICON_GROUP.codepoint, egui::FontId::new(15.0, ICON_GROUP.font_family()), p.faint);
        }
    }

    // Hover actions: ⋯ menu and ＋ sub-page.
    let can_edit = page.access.can_edit();
    let mut menu_resp = None;
    if actions_w > 0.0 && !renaming {
        let more = Rect::from_center_size(pos2(rect.right() - 36.0, rect.center().y), vec2(22.0, 22.0));
        let add = Rect::from_center_size(pos2(rect.right() - 12.0, rect.center().y), vec2(22.0, 22.0));
        let more_resp = ui.interact(more, row_id.with("more"), Sense::click()).on_hover_text("Delete, rename, share and more");
        if more_resp.hovered() {
            ui.painter().rect_filled(more, CornerRadius::same(4), p.hover);
        }
        ui.painter().text(more.center(), Align2::CENTER_CENTER, ICON_MORE_HORIZ.codepoint, egui::FontId::new(17.0, ICON_MORE_HORIZ.font_family()), p.muted);
        if can_edit {
            let add_resp = ui.interact(add, row_id.with("add"), Sense::click()).on_hover_text("Add a page inside");
            if add_resp.hovered() {
                ui.painter().rect_filled(add, CornerRadius::same(4), p.hover);
            }
            ui.painter().text(add.center(), Align2::CENTER_CENTER, ICON_ADD.codepoint, egui::FontId::new(17.0, ICON_ADD.font_family()), p.muted);
            if add_resp.clicked() {
                st.create_page(Some(id), true);
            }
        }
        menu_resp = Some(more_resp);
    }

    // Open on click; context menu on right click or ⋯.
    if resp.clicked() && !renaming {
        st.open_page(id);
    }
    if resp.double_clicked() && can_edit {
        st.ui.sidebar.renaming = Some((id, page.title.clone()));
    }
    let menu_anchor = menu_resp.clone().unwrap_or_else(|| resp.clone());
    if let Some(m) = &menu_resp {
        egui::Popup::menu(m).width(220.0).show(|ui| page_menu(ui, st, id));
    }
    resp.context_menu(|ui| page_menu(ui, st, id));
    let _ = menu_anchor;

    // Icon picker opened from the menu.
    if st.ui.sidebar.icon_for == Some(id) {
        let anchor = ui.interact(rect, row_id.with("icon-anchor"), Sense::hover());
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&anchor));
        if let Some(pick) = page_icon_popup(&anchor, page.icon.is_some()) {
            match pick {
                IconPick::Set(icon) => st.set_icon(id, Some(icon)),
                IconPick::Remove => st.set_icon(id, None),
            }
            st.ui.sidebar.icon_for = None;
        } else if !egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&anchor)) {
            st.ui.sidebar.icon_for = None;
        }
    }

    // Drag and drop.
    if resp.drag_started() && draggable && !renaming {
        st.ui.sidebar.drag = Some(id);
    }
    if let Some(pages) = moving
        && !pages.contains(&id)
        && let Some(pos) = ui.ctx().pointer_interact_pos()
        && rect.contains(pos)
    {
        let active_id = pages[0];
        let rel = (pos.y - rect.top()) / rect.height();
        let placement = if rel < 0.25 {
            DropPlacement::Before
        } else if rel > 0.75 {
            DropPlacement::After
        } else {
            DropPlacement::Inside
        };
        let target = compute_drop(&st.tree.pages, active_id, id, placement);
        let allowed = target.as_ref().is_some_and(|(parent, _)| may_drop(st, &pages, *parent));
        if allowed {
            let stroke = Stroke::new(2.0, p.selection.gamma_multiply(3.0));
            match placement {
                DropPlacement::Before => {
                    ui.painter().hline(rect.left() + x0 - rect.left()..=rect.right(), rect.top(), stroke);
                }
                DropPlacement::After => {
                    ui.painter().hline(rect.left() + x0 - rect.left()..=rect.right(), rect.bottom(), stroke);
                }
                DropPlacement::Inside => {
                    ui.painter().rect_stroke(rect, CornerRadius::same(5), stroke, egui::StrokeKind::Inside);
                }
            }
            st.ui.sidebar.drop = Some((id, placement));
        } else {
            st.ui.sidebar.drop = None;
        }
    }
    if dragging_this {
        ui.painter().rect_filled(rect, CornerRadius::same(5), p.hover);
    }

    if open && !node.children.is_empty() {
        for child in &node.children {
            tree_row(ui, st, child, depth + 1, section);
        }
    } else if open && node.children.is_empty() && depth < 8 {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::hover());
        ui.painter().text(pos2(r.left() + 4.0 + (depth + 1) as f32 * INDENT + 26.0, r.center().y), Align2::LEFT_CENTER, "No pages inside", font(12.5), p.faint);
    }
    resp
}

fn draw_icon(ui: &Ui, icon: Option<&str>, center: egui::Pos2, p: &Palette) {
    match icon {
        Some(i) if i.starts_with("ms:") => {
            let glyph = crate::ui::icons::symbol(&i[3..]).unwrap_or(ICON_DESCRIPTION.codepoint);
            ui.painter().text(center, Align2::CENTER_CENTER, glyph, egui::FontId::new(17.0, ICON_DESCRIPTION.font_family()), p.muted);
        }
        Some(e) => {
            ui.painter().text(center, Align2::CENTER_CENTER, e, font(15.0), p.text);
        }
        None => {
            ui.painter().text(center, Align2::CENTER_CENTER, ICON_DESCRIPTION.codepoint, egui::FontId::new(17.0, ICON_DESCRIPTION.font_family()), p.muted);
        }
    }
}

/// The ⋯ / right-click menu of a page.
fn page_menu(ui: &mut Ui, st: &mut State, id: Id) {
    let Some(page) = st.pages.get(&id).cloned() else { return };
    let me_email = st.me.as_ref().map(|m| m.email.clone()).unwrap_or_default();
    let can_edit = page.access.can_edit();
    ui.set_min_width(200.0);
    let fav = st.is_favorite(id);
    if ui.button(if fav { "Remove from favorites" } else { "Add to favorites" }).clicked() {
        st.set_favorite(id, !fav);
        ui.close();
    }
    if can_edit {
        if ui.button("Rename").clicked() {
            st.ui.sidebar.renaming = Some((id, page.title.clone()));
            ui.close();
        }
        if ui.button("Change icon").clicked() {
            st.ui.sidebar.icon_for = Some(id);
            ui.close();
        }
        if ui.button("Add a page inside").clicked() {
            st.create_page(Some(id), true);
            ui.close();
        }
        if !st.is_guest() && ui.button("Import into this page…").clicked() {
            crate::ui::import::open(st, Some(id));
            ui.close();
        }
    }
    if !st.is_vault() && !st.is_guest() && ui.button("Share…").clicked() {
        st.ui.share = Some(crate::ui::share::ShareDialog::new(st, id));
        ui.close();
    }
    if st.can_host(id) && ui.button(if st.hosting.contains_key(&id) { "Hosted on Wi-Fi…" } else { "Host on Wi-Fi…" }).clicked() {
        st.ui.host = Some(crate::ui::host::HostDialog::new(st, id));
        ui.close();
    }
    if !st.is_guest() {
        ui.separator();
        if ui.button("Export as Markdown").clicked() {
            crate::ui::page::export(st, Some(id), note_core::api::ExportScope::Page);
            ui.close();
        }
        if ui.button("Export with sub-pages").clicked() {
            crate::ui::page::export(st, Some(id), note_core::api::ExportScope::Tree);
            ui.close();
        }
    }
    if can_trash_page(id, &st.tree, &me_email) {
        ui.separator();
        if ui.button(RichText::new("Move to trash").color(st.palette.danger)).clicked() {
            st.trash_page(id);
            ui.close();
        }
    }
}

fn trash_section(ui: &mut Ui, st: &mut State, trash: &[note_core::api::Page]) {
    let p = st.palette;
    let open = !st.prefs.collapsed_sections.contains("Trash");
    let resp = plain_row(ui, &p, ICON_DELETE, &format!("Trash{}", if trash.is_empty() { String::new() } else { format!(" ({})", trash.len()) }), false);
    if resp.clicked() {
        if open {
            st.prefs.collapsed_sections.insert("Trash".into());
        } else {
            st.prefs.collapsed_sections.remove("Trash");
        }
        st.prefs.save();
    }
    if !open {
        return;
    }
    // Empty: the row alone says so.
    if trash.is_empty() {
        return;
    }
    for page in trash {
        let id = page.id;
        ui.horizontal(|ui| {
            ui.add_space(14.0);
            let title = crate::editor::view::truncate(page.display_title(), 20);
            ui.label(RichText::new(title).color(p.muted).size(13.5));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, ICON_DELETE_FOREVER, "Delete forever", &p).clicked() {
                    let title = page.display_title().to_owned();
                    st.ui.confirm = Some(Confirm {
                        title: "Delete forever?".into(),
                        body: format!("\u{201c}{title}\u{201d} and its sub-pages and files will be gone for good."),
                        confirm: "Delete forever".into(),
                        danger: true,
                        action: Box::new(move |st| st.delete_forever(id)),
                    });
                }
                if widgets::icon_button(ui, ICON_RESTORE, "Restore", &p).clicked() {
                    st.restore_page(id);
                }
            });
        });
    }
    if plain_row(ui, &p, ICON_DELETE_FOREVER, "Empty trash", false).clicked() {
        let ids: Vec<Id> = trash.iter().map(|page| page.id).collect();
        let n = ids.len();
        st.ui.confirm = Some(Confirm {
            title: "Empty the trash?".into(),
            body: format!("{} in the trash, with their sub-pages and files, will be gone for good.", if n == 1 { "The page".to_owned() } else { format!("All {n} pages") }),
            confirm: "Empty trash".into(),
            danger: true,
            action: Box::new(move |st| st.empty_trash(ids)),
        });
    }
}

fn finish_drag(ui: &mut Ui, st: &mut State) {
    let released = !ui.input(|i| i.pointer.primary_down());
    // Sub-page blocks dragged out of the page and let go here: their pages move.
    if released
        && (st.ui.sidebar.drop.is_some() || st.ui.sidebar.to_top)
        && let Some(pages) = st.editor.as_ref().and_then(|e| e.dragged_pages())
    {
        if let Some(editor) = st.editor.as_mut() {
            editor.drag = None;
        }
        drop_here(st, pages);
        return;
    }
    let Some(active) = st.ui.sidebar.drag else { return };
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    if let Some(pos) = ui.ctx().pointer_hover_pos() {
        let title = st.page_title(active);
        egui::Area::new(EguiId::unique("tree-drag-ghost")).order(egui::Order::Tooltip).fixed_pos(pos + vec2(12.0, 4.0)).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(title);
            });
        });
    }
    if !released {
        return;
    }
    st.ui.sidebar.drag = None;
    if st.ui.sidebar.drop.is_none() && !st.ui.sidebar.to_top {
        // Perhaps over the open page, which then takes it.
        st.ui.sidebar.dropped = Some(active);
        return;
    }
    drop_here(st, vec![active]);
}

/// Moves dragged pages to the row or heading they were let go on.
fn drop_here(st: &mut State, pages: Vec<Id>) {
    let target = if std::mem::take(&mut st.ui.sidebar.to_top) {
        let last = st.groups.private_roots.iter().rev().map(|n| &n.page).find(|p| !pages.contains(&p.id)).map(|p| p.position.clone());
        Some((None, key_between_lenient(last.as_deref(), None)))
    } else {
        st.ui.sidebar.drop.take().and_then(|(over, placement)| compute_drop(&st.tree.pages, pages[0], over, placement))
    };
    if let Some((parent, position)) = target {
        move_pages(st, pages, parent, position);
    }
}

/// Moves pages under `parent`: the first to `position`, the others after it in order. A move
/// into a shared page asks first.
pub fn move_pages(st: &mut State, pages: Vec<Id>, parent: Option<Id>, position: String) {
    let next = live_children(&st.tree.pages, parent).into_iter().filter(|p| !pages.contains(&p.id)).map(|p| p.position.clone()).filter(|k| *k > position).min();
    let mut moves = Vec::new();
    let mut at = position;
    for page in pages {
        let after = key_between_lenient(Some(&at), next.as_deref());
        moves.push((page, std::mem::replace(&mut at, after)));
    }
    let me_email = st.me.as_ref().map(|m| m.email.clone()).unwrap_or_default();
    let shared = moves.iter().find_map(|(page, _)| move_into_shared_target(*page, parent, &st.tree, &me_email));
    let run = move |st: &mut State| {
        for (page, position) in moves {
            st.move_page(page, parent, position);
        }
    };
    match shared {
        Some(root) => {
            st.ui.confirm = Some(Confirm {
                title: "Move into a shared page?".into(),
                body: format!("People with access to \u{201c}{root}\u{201d} will be able to see what you move there."),
                confirm: "Move".into(),
                danger: false,
                action: Box::new(run),
            });
        }
        None => run(st),
    }
}

fn rename_commit(ui: &mut Ui, st: &mut State) {
    let commit = ui.ctx().data_mut(|d| d.remove_temp::<bool>(EguiId::unique("rename-commit"))).unwrap_or(false);
    // Escape cancels (the field lost focus to it, which would otherwise save).
    if st.ui.sidebar.renaming.is_some() && ui.input(|i| i.key_pressed(Key::Escape)) {
        st.ui.sidebar.renaming = None;
        return;
    }
    if commit && let Some((id, title)) = st.ui.sidebar.renaming.take() {
        st.set_title(id, title.trim().to_owned());
    }
}

fn workspace_dialogs(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    if let Some(name) = st.ui.sidebar.new_workspace.clone() {
        let mut name = name;
        let mut done: Option<bool> = None;
        egui::Modal::new(EguiId::unique("new-workspace")).frame(widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
            ui.set_width(340.0);
            ui.label(RichText::new("Create a workspace").font(bold(16.0)));
            ui.add_space(8.0);
            let r = ui.add(TextEdit::singleline(&mut name).hint_text("Workspace name").desired_width(f32::INFINITY).margin(widgets::FIELD_MARGIN));
            let entered = widgets::dialog_field_focus(ui, &r);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Create").clicked() || entered {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
        });
        match done {
            Some(true) if !name.trim().is_empty() => {
                st.ui.sidebar.new_workspace = None;
                let api = st.net.api.clone();
                let body = CreateWorkspace { name: name.trim().to_owned(), icon: None };
                st.net.spawn(async move { api.post::<_, Workspace>("/api/workspaces", &body).await }, |st, res| match res {
                    Ok(w) => {
                        st.workspaces.push(w.clone());
                        st.switch_workspace(w.id);
                    }
                    Err(e) => st.fail(e),
                });
            }
            Some(false) => st.ui.sidebar.new_workspace = None,
            _ => st.ui.sidebar.new_workspace = Some(name),
        }
    }
    if let Some(link) = st.ui.sidebar.join.clone() {
        let mut link = link;
        let mut done: Option<bool> = None;
        egui::Modal::new(EguiId::unique("join-workspace")).frame(widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
            ui.set_width(380.0);
            ui.label(RichText::new("Join a workspace").font(bold(16.0)));
            ui.label(RichText::new("Paste the invite link someone sent you.").color(p.muted));
            ui.add_space(8.0);
            let r = ui.add(TextEdit::singleline(&mut link).hint_text("http://…/invite/…").desired_width(f32::INFINITY).margin(widgets::FIELD_MARGIN));
            let entered = widgets::dialog_field_focus(ui, &r);
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Join").clicked() || entered {
                        done = Some(true);
                    }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                        done = Some(false);
                    }
                });
            });
        });
        match done {
            Some(true) => {
                st.ui.sidebar.join = None;
                let token = crate::ui::welcome::parse_invite_link(&link).map(|(_, t)| t).unwrap_or_else(|| link.trim().to_owned());
                let api = st.net.api.clone();
                st.net.spawn(async move { api.post::<_, Workspace>(&format!("/api/invites/{token}/accept"), &()).await }, |st, res| match res {
                    Ok(w) => {
                        if !st.workspaces.iter().any(|x| x.id == w.id) {
                            st.workspaces.push(w.clone());
                        }
                        st.toast(format!("Joined {}", w.name));
                        st.switch_workspace(w.id);
                    }
                    Err(e) => st.fail(e),
                });
            }
            Some(false) => st.ui.sidebar.join = None,
            None => st.ui.sidebar.join = Some(link),
        }
    }
}

