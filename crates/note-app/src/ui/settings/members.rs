//! Who is in the workspace. Owners change roles and remove people; everyone else sees the
//! list.

use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Id, Member, Role, UpdateMember};

use super::{Section, parts, role_phrase};
use crate::app::State;
use crate::theme::font;
use crate::ui::{Confirm, widgets};

#[derive(Default)]
pub struct Form {
    busy: bool,
    error: Option<String>,
}

enum Action {
    Role { user: Id, name: String, role: Role },
    Remove { user: Id, name: String },
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(ws) = st.current_workspace().cloned() else { return };
    let owner = ws.role == Role::Owner;
    let me = st.me.as_ref().map(|u| u.id);
    let members = st.members.clone();
    let about = if members.is_empty() {
        format!("People in \u{201c}{}\u{201d}.", ws.name)
    } else {
        format!("{} in \u{201c}{}\u{201d}.", people(members.len()), ws.name)
    };
    parts::title(ui, &p, "Members", &about);
    if members.is_empty() {
        ui.spinner();
        return;
    }
    let busy = st.ui.settings.members.busy;
    let mut action = None;
    parts::list(&p).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for (k, m) in members.iter().enumerate() {
            if k > 0 {
                parts::hairline(ui, &p);
            }
            if let Some(a) = member_row(ui, st, m, Some(m.user.id) == me, owner, busy) {
                action = Some(a);
            }
        }
    });
    ui.add_space(4.0);
    parts::error_line(ui, &p, st.ui.settings.members.error.as_deref());
    if owner {
        ui.add_space(6.0);
        if parts::button(ui, format!("{}  Invite people", ICON_PERSON_ADD.codepoint), true).clicked() {
            st.ui.settings.section = Section::Invites;
        }
    }

    parts::group(ui, &p, "Roles");
    parts::row(ui, &p, "Owner", "Manages the workspace: its name, members and invite links.", |_| {});
    parts::row(ui, &p, "Editor", "Adds and edits pages, events and health logs.", |_| {});
    parts::row(ui, &p, "Viewer", "Reads along, but can't add or change anything.", |_| {});

    match action {
        Some(Action::Role { user, name, role }) => set_role(st, ws.id, user, name, role),
        Some(Action::Remove { user, name }) => {
            let ws_name = ws.name.clone();
            st.ui.confirm = Some(Confirm {
                title: format!("Remove {name}?"),
                body: format!("{name} will lose access to \u{201c}{ws_name}\u{201d} and its pages."),
                confirm: "Remove".into(),
                danger: true,
                action: Box::new(move |st| remove(st, ws.id, user, name)),
            });
        }
        None => {}
    }
}

fn people(n: usize) -> String {
    if n == 1 { "1 person".into() } else { format!("{n} people") }
}

/// A person: picture, name (marked when it's you) and email; their role on the right, which
/// owners can change.
fn member_row(ui: &mut Ui, st: &mut State, m: &Member, you: bool, owner: bool, busy: bool) -> Option<Action> {
    let p = st.palette;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let inner = rect.shrink2(vec2(14.0, 0.0));
    let pic = Rect::from_center_size(pos2(inner.left() + 16.0, inner.center().y), vec2(32.0, 32.0));
    let mut pic_ui = ui.new_child(UiBuilder::new().max_rect(pic));
    let color = widgets::person_color(&st.members, &m.user.email);
    parts::picture(&mut pic_ui, &mut st.ui.images, &m.user, color, 32.0);

    let mut action = None;
    let controls_w = if owner { 150.0 } else { 80.0 };
    let controls = Rect::from_min_max(pos2(inner.right() - controls_w, inner.top()), inner.max);
    let mut c = ui.new_child(UiBuilder::new().max_rect(controls).layout(Layout::right_to_left(Align::Center)));
    c.spacing_mut().item_spacing.x = 6.0;
    let name = m.user.display_name().to_owned();
    if owner {
        if you {
            let gap = c.spacing().item_spacing.x;
            c.add_space(28.0 + gap);
        } else if widgets::icon_button(&mut c, ICON_PERSON_REMOVE, "Remove from the workspace", &p).clicked() && !busy {
            action = Some(Action::Remove { user: m.user.id, name: name.clone() });
        }
        let mut role = m.role;
        c.add_enabled_ui(!busy, |c| {
            egui::ComboBox::from_id_salt(("member-role", m.user.id)).width(100.0).selected_text(m.role.label()).show_ui(c, |ui| {
                for r in [Role::Owner, Role::Editor, Role::Viewer] {
                    ui.selectable_value(&mut role, r, r.label());
                }
            });
        });
        if role != m.role {
            action = Some(Action::Role { user: m.user.id, name: name.clone(), role });
        }
    } else {
        c.label(egui::RichText::new(m.role.label()).font(font(13.5)).color(p.muted));
    }

    let left = pic.right() + 12.0;
    let width = (controls.left() - 12.0 - left).max(40.0);
    let name_g = parts::one_line(ui, &name, font(14.0), p.text, if you { width - 44.0 } else { width });
    let email_g = parts::one_line(ui, &m.user.email, font(12.5), p.muted, width);
    let name_size = name_g.size();
    let top = inner.center().y - (name_size.y + 1.0 + email_g.size().y) / 2.0;
    ui.painter().galley(pos2(left, top), name_g, p.text);
    if you {
        parts::pill(ui.painter(), &p, pos2(left + name_size.x + 8.0, top + name_size.y / 2.0), "You");
    }
    ui.painter().galley(pos2(left, top + name_size.y + 1.0), email_g, p.muted);
    action
}

fn set_role(st: &mut State, ws: Id, user: Id, name: String, role: Role) {
    let me = st.me.as_ref().map(|u| u.id);
    st.ui.settings.members.busy = true;
    st.ui.settings.members.error = None;
    let api = st.net.api.clone();
    st.net.spawn(async move { api.patch::<_, ()>(&format!("/api/workspaces/{ws}/members/{user}"), &UpdateMember { role }).await }, move |st, res| {
        st.ui.settings.members.busy = false;
        match res {
            Ok(()) => {
                let who = if Some(user) == me { "You're".to_owned() } else { format!("{name} is") };
                st.toast(format!("{who} now {}", role_phrase(role)));
                st.load_members();
                if Some(user) == me {
                    st.load_workspaces();
                }
            }
            // E.g. the last owner stepping down: the server says why.
            Err(e) if st.workspace == Some(ws) => st.ui.settings.members.error = parts::form_error(st, e),
            Err(e) => st.fail(e),
        }
    });
}

fn remove(st: &mut State, ws: Id, user: Id, name: String) {
    st.ui.settings.members.busy = true;
    st.ui.settings.members.error = None;
    let api = st.net.api.clone();
    st.net.spawn(async move { api.delete::<()>(&format!("/api/workspaces/{ws}/members/{user}")).await }, move |st, res| {
        st.ui.settings.members.busy = false;
        match res {
            Ok(()) => {
                st.toast(format!("Removed {name}"));
                st.load_members();
            }
            Err(e) if st.workspace == Some(ws) => st.ui.settings.members.error = parts::form_error(st, e),
            Err(e) => st.fail(e),
        }
    });
}
