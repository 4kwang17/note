//! The Share dialog: invite people by email as viewers or editors (spec: page sharing §4.1).

use egui::{Align, Key, Layout, RichText, TextEdit, Ui};
use egui_material_icons::icons::*;
use note_core::api::{Id, ShareList, SharePage, ShareRole};

use crate::app::State;
use crate::theme::bold;
use crate::ui::search::encode_query;
use crate::ui::widgets;

pub struct ShareDialog {
    pub page: Id,
    title: String,
    list: Option<ShareList>,
    email: String,
    role: ShareRole,
    busy: bool,
    error: Option<String>,
}

impl ShareDialog {
    pub fn new(st: &mut State, page: Id) -> ShareDialog {
        let title = st.page_title(page);
        load(st, page);
        ShareDialog { page, title, list: None, email: String::new(), role: ShareRole::Viewer, busy: false, error: None }
    }
}

fn load(st: &mut State, page: Id) {
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<ShareList>(&format!("/api/pages/{page}/shares")).await }, move |st, res| {
        let Some(d) = &mut st.ui.share else { return };
        if d.page != page {
            return;
        }
        match res {
            Ok(list) => d.list = Some(list),
            Err(e) => d.error = Some(e.message),
        }
    });
}

fn after(st: &mut State, page: Id, res: crate::net::ApiResult<ShareList>) {
    if let Some(d) = &mut st.ui.share
        && d.page == page
    {
        d.busy = false;
        match res {
            Ok(list) => {
                d.list = Some(list);
                d.email.clear();
                d.error = None;
            }
            Err(e) => d.error = Some(e.message),
        }
    }
    st.load_tree(false);
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let members = &st.members;
    let Some(d) = &mut st.ui.share else { return };
    let p = st.palette;
    let page = d.page;
    let mut close = false;
    let mut invite: Option<(String, ShareRole)> = None;
    let mut change: Option<(String, ShareRole)> = None;
    let mut remove: Option<String> = None;
    let mut copy = false;
    let modal = egui::Modal::new(egui::Id::unique("share")).frame(widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        ui.set_width(460.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Share \u{201c}{}\u{201d}", d.title)).font(bold(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, ICON_CLOSE, "Close", &p).clicked() {
                    close = true;
                }
            });
        });
        ui.add_space(8.0);
        let Some(list) = &d.list else {
            ui.spinner();
            return;
        };
        if list.can_manage {
            ui.horizontal(|ui| {
                let te = ui.add(TextEdit::singleline(&mut d.email).hint_text("Email address").desired_width(250.0).margin(widgets::FIELD_MARGIN));
                egui::ComboBox::from_id_salt("share-role").selected_text(d.role.label()).show_ui(ui, |ui| {
                    ui.selectable_value(&mut d.role, ShareRole::Viewer, ShareRole::Viewer.label());
                    ui.selectable_value(&mut d.role, ShareRole::Editor, ShareRole::Editor.label());
                });
                let ready = d.email.contains('@') && !d.busy;
                if ui.add_enabled(ready, egui::Button::new("Invite")).clicked() || (ready && te.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                    invite = Some((d.email.trim().to_owned(), d.role));
                }
            });
            ui.label(RichText::new("They'll find the page under Shared with me once they sign in with this email.").size(12.0).color(p.muted));
            ui.add_space(8.0);
        }
        if let Some(err) = &d.error {
            ui.label(RichText::new(err).color(p.danger));
        }
        ui.separator();
        // People with access.
        if let Some(owner) = &list.owner {
            ui.horizontal(|ui| {
                widgets::avatar(ui, owner.display_name(), widgets::person_color(members, &owner.email), 26.0);
                ui.vertical(|ui| {
                    ui.label(owner.display_name());
                    ui.label(RichText::new(&owner.email).size(11.5).color(p.muted));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new("Owner").color(p.muted));
                });
            });
        }
        for s in &list.direct {
            ui.horizontal(|ui| {
                let name = s.name.clone().unwrap_or_else(|| s.email.clone());
                widgets::avatar(ui, &name, widgets::person_color(members, &s.email), 26.0);
                ui.vertical(|ui| {
                    ui.label(&name);
                    if s.name.is_some() {
                        ui.label(RichText::new(&s.email).size(11.5).color(p.muted));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if list.can_manage {
                        if widgets::icon_button(ui, ICON_PERSON_REMOVE, "Remove access", &p).clicked() {
                            remove = Some(s.email.clone());
                        }
                        let mut role = s.role;
                        egui::ComboBox::from_id_salt(("role", &s.email)).selected_text(role.label()).show_ui(ui, |ui| {
                            ui.selectable_value(&mut role, ShareRole::Viewer, ShareRole::Viewer.label());
                            ui.selectable_value(&mut role, ShareRole::Editor, ShareRole::Editor.label());
                        });
                        if role != s.role {
                            change = Some((s.email.clone(), role));
                        }
                    } else {
                        ui.label(RichText::new(s.role.label()).color(p.muted));
                    }
                });
            });
        }
        if !list.inherited.is_empty() {
            ui.add_space(6.0);
            for s in &list.inherited {
                ui.label(RichText::new(format!("{} · {} — through \u{201c}{}\u{201d}", s.email, s.role.label(), if s.page_title.is_empty() { "Untitled" } else { &s.page_title })).size(12.5).color(p.muted));
            }
        }
        if list.direct.is_empty() && list.inherited.is_empty() {
            ui.label(RichText::new("Only you can see this page.").color(p.muted));
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.button(format!("{}  Copy link", ICON_LINK.codepoint)).clicked() {
                copy = true;
            }
        });
    });
    if modal.should_close() || ui.input(|i| i.key_pressed(Key::Escape)) {
        close = true;
    }
    if copy {
        ui.ctx().copy_text(format!("{}/shared/{page}", st.net.api.base()));
        st.toast("Link copied");
    }
    let api = st.net.api.clone();
    if let Some((email, role)) = invite.or(change) {
        if let Some(d) = &mut st.ui.share {
            d.busy = true;
        }
        st.net.spawn(async move { api.put::<_, ShareList>(&format!("/api/pages/{page}/shares"), &SharePage { email, role }).await }, move |st, res| after(st, page, res));
    } else if let Some(email) = remove {
        st.net.spawn(async move { api.delete::<ShareList>(&format!("/api/pages/{page}/shares/{}", encode_query(&email))).await }, move |st, res| after(st, page, res));
    }
    if close {
        st.ui.share = None;
    }
}
