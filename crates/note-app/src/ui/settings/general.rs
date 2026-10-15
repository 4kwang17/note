//! The workspace's name and icon (owners change them), exporting it, and leaving or
//! deleting it.

use egui::{Align2, CornerRadius, Key, RichText, Sense, Ui, vec2};
use egui_material_icons::icons::*;
use note_core::api::{ExportScope, Id, Role, UpdateWorkspace, Workspace};

use super::{Section, parts, role_phrase};
use crate::app::State;
use crate::theme::{Palette, bold, font};
use crate::ui::Confirm;

#[derive(Default)]
pub struct Form {
    /// A name being typed, for the workspace it belongs to.
    name: Option<(Id, String)>,
    saving: bool,
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(ws) = st.current_workspace().cloned() else { return };
    let owner = ws.role == Role::Owner;
    let about = if st.is_vault() { "This vault's name and icon, and what you can do with it." } else { "This workspace's name and icon, and what you can do with it." };
    parts::title(ui, &p, "General", about);
    identity(ui, st, &ws);

    parts::group(ui, &p, "Import and export");
    let (mut import, mut export) = (false, false);
    if ws.role.can_edit() {
        parts::row(ui, &p, "Import", "Notion, Obsidian, Markdown, HTML, CSV or calendar files, or a Notes export.", |ui| {
            import = parts::button(ui, format!("{}  Import", ICON_UPLOAD.codepoint), true).clicked();
        });
    }
    parts::row(ui, &p, "Export workspace", "Every page as Markdown with its files, plus the calendar and health logs, in one .zip file.", |ui| {
        export = parts::button(ui, format!("{}  Export", ICON_DOWNLOAD.codepoint), true).clicked();
    });
    if import {
        crate::ui::import::open(st, None);
    }
    if export {
        crate::ui::page::export(st, None, ExportScope::Workspace);
    }

    if st.is_vault() {
        // A vault is closed, not left or deleted; its folder is the user's own.
        return;
    }
    parts::group(ui, &p, "Danger zone");
    let owners = st.members.iter().filter(|m| m.role == Role::Owner).count();
    let (mut leave, mut delete) = (false, false);
    if !owner || st.members.len() > 1 {
        let only_owner = owner && owners <= 1;
        let about = if only_owner {
            "You're the only owner. Make someone else an owner first."
        } else {
            "You'll lose access to its pages until someone invites you again."
        };
        parts::row(ui, &p, "Leave workspace", about, |ui| {
            leave = parts::danger(ui, &p, "Leave", !only_owner).clicked();
        });
    }
    if owner {
        parts::row(ui, &p, "Delete workspace", "Deletes every page, file, event and health log in it, for everyone. This can't be undone.", |ui| {
            delete = parts::danger(ui, &p, "Delete workspace", true).clicked();
        });
    }
    if leave {
        confirm_leave(st, &ws);
    }
    if delete {
        confirm_delete(st, &ws);
    }
}

/// The icon and name: editable for owners, plain for everyone else.
fn identity(ui: &mut Ui, st: &mut State, ws: &Workspace) {
    let p = st.palette;
    let owner = ws.role == Role::Owner;
    let mut icon: Option<Option<String>> = None;
    let mut rename: Option<String> = None;
    ui.horizontal_top(|ui| {
        let resp = icon_box(ui, &p, ws, owner);
        if owner && let Some(emoji) = crate::ui::emoji::picker_popup(&resp) {
            icon = Some(Some(emoji));
        }
        ui.add_space(10.0);
        ui.vertical(|ui| {
            if !owner {
                ui.add_space(6.0);
                ui.label(RichText::new(&ws.name).font(bold(18.0)).color(p.text));
                parts::hint(ui, &p, format!("You're {} here. Only owners can change the name and icon.", role_phrase(ws.role)));
                return;
            }
            parts::field_label(ui, &p, "Name");
            let form = &mut st.ui.settings.general;
            let mut name = form.name.as_ref().filter(|(id, _)| *id == ws.id).map(|(_, n)| n.clone()).unwrap_or_else(|| ws.name.clone());
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 80.0).clamp(160.0, 340.0);
                let field = parts::field(ui, &p, &mut name, "Workspace name", width, false);
                if field.changed() {
                    form.name = Some((ws.id, name.clone()));
                }
                let typed = name.trim();
                if !typed.is_empty() && typed != ws.name {
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if (parts::primary(ui, &p, "Save", !form.saving).clicked() || enter) && !form.saving {
                        rename = Some(typed.to_owned());
                    }
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    form.name = None;
                }
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                parts::hint(ui, &p, "Click the icon to pick an emoji.");
                if ws.icon.is_some() && ui.link(RichText::new("Remove icon").font(font(12.5)).color(p.link)).clicked() {
                    icon = Some(None);
                }
            });
        });
    });
    if let Some(name) = rename {
        st.ui.settings.general.saving = true;
        update(st, ws.id, UpdateWorkspace { name: Some(name), icon: None }, "Workspace renamed");
    }
    if let Some(icon) = icon {
        let done = if icon.is_some() { "Icon changed" } else { "Icon removed" };
        update(st, ws.id, UpdateWorkspace { name: None, icon: Some(icon) }, done);
    }
}

/// The workspace's emoji (or initial) in a rounded square; a button for owners.
fn icon_box(ui: &mut Ui, p: &Palette, ws: &Workspace, editable: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(60.0, 60.0), if editable { Sense::click() } else { Sense::hover() });
    let fill = if editable && resp.hovered() { p.selected } else { p.code_bg };
    ui.painter().rect_filled(rect, CornerRadius::same(12), fill);
    match &ws.icon {
        Some(icon) => {
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, icon, font(32.0), p.text);
        }
        None => {
            let initial: String = ws.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, initial, bold(26.0), p.muted);
        }
    }
    if !editable {
        return resp;
    }
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, "Change icon"));
    resp.on_hover_text("Change icon").on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn update(st: &mut State, ws: Id, body: UpdateWorkspace, done: &'static str) {
    let api = st.net.api.clone();
    st.net.spawn(async move { api.patch::<_, Workspace>(&format!("/api/workspaces/{ws}"), &body).await }, move |st, res| {
        st.ui.settings.general.saving = false;
        match res {
            Ok(w) => {
                if let Some(slot) = st.workspaces.iter_mut().find(|x| x.id == w.id) {
                    *slot = w;
                }
                if st.ui.settings.general.name.as_ref().is_some_and(|(id, _)| *id == ws) {
                    st.ui.settings.general.name = None;
                }
                st.toast(done);
                st.load_workspaces();
            }
            Err(e) => st.fail(e),
        }
    });
}

fn confirm_leave(st: &mut State, ws: &Workspace) {
    let (id, name) = (ws.id, ws.name.clone());
    st.ui.confirm = Some(Confirm {
        title: format!("Leave \u{201c}{name}\u{201d}?"),
        body: "You'll lose access to its pages until someone invites you again.".into(),
        confirm: "Leave".into(),
        danger: true,
        action: Box::new(move |st| {
            let Some(me) = st.me.as_ref().map(|u| u.id) else { return };
            let api = st.net.api.clone();
            st.net.spawn(async move { api.delete::<()>(&format!("/api/workspaces/{id}/members/{me}")).await }, move |st, res| match res {
                Ok(()) => {
                    st.toast(format!("You left \u{201c}{name}\u{201d}"));
                    gone(st, id);
                }
                Err(e) => st.fail(e),
            });
        }),
    });
}

fn confirm_delete(st: &mut State, ws: &Workspace) {
    let (id, name) = (ws.id, ws.name.clone());
    st.ui.confirm = Some(Confirm {
        title: format!("Delete \u{201c}{name}\u{201d}?"),
        body: "Every page, file, calendar event and health log in it will be deleted for everyone. This can't be undone.".into(),
        confirm: "Delete workspace".into(),
        danger: true,
        action: Box::new(move |st| {
            let api = st.net.api.clone();
            st.net.spawn(async move { api.delete::<()>(&format!("/api/workspaces/{id}")).await }, move |st, res| match res {
                Ok(()) => {
                    st.toast(format!("Deleted \u{201c}{name}\u{201d}"));
                    gone(st, id);
                }
                Err(e) => st.fail(e),
            });
        }),
    });
}

/// After leaving or deleting a workspace: on to another one, or to an empty sidebar when
/// it was the last.
fn gone(st: &mut State, ws: Id) {
    st.workspaces.retain(|w| w.id != ws);
    if st.workspace == Some(ws) {
        match st.workspaces.first().map(|w| w.id) {
            Some(next) => st.switch_workspace(next),
            None => {
                st.clear_workspace();
                st.ui.settings.section = Section::Profile;
            }
        }
    }
    st.load_workspaces();
}
