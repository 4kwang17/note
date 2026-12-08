//! Your name, profile picture and password.

use std::sync::Arc;

use egui::{CornerRadius, Frame, Key, Margin, RichText, Stroke, Ui};
use egui_material_icons::icons::*;
use note_core::api::{ChangePassword, MAX_UPLOAD_BYTES, UpdateProfile, User};

use super::parts;
use crate::app::State;
use crate::theme::{Palette, font};
use crate::ui::images::ImageState;

/// Shortest password the server takes.
const MIN_PASSWORD: usize = 8;

#[derive(Default)]
pub struct Form {
    /// A name being typed.
    name: Option<String>,
    saving: bool,
    uploading: bool,
    /// The change-password form, while open.
    password: Option<Password>,
}

#[derive(Default)]
struct Password {
    current: String,
    new: String,
    again: String,
    busy: bool,
    error: Option<String>,
}

impl Password {
    /// Why the form can't be sent yet, if it's worth saying.
    fn problem(&self) -> Option<&'static str> {
        if !self.again.is_empty() && self.again != self.new { Some("The new passwords don't match.") } else { None }
    }

    fn ready(&self) -> bool {
        !self.current.is_empty() && self.new.chars().count() >= MIN_PASSWORD && self.again == self.new && !self.busy
    }
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(me) = st.me.clone() else { return };
    if st.is_vault() {
        // No account: the name shows beside the cursor for guests of a hosted page.
        parts::title(ui, &p, "Profile", "Your name and picture, as guests of a page you host see them.");
        identity(ui, st, &me);
        return;
    }
    parts::title(ui, &p, "Profile", "How you appear to others, and how you sign in.");
    identity(ui, st, &me);

    parts::group(ui, &p, "Sign-in");
    parts::row(ui, &p, "Email", me.email.as_str(), |_| {});
    let open = st.ui.settings.profile.password.is_some();
    let mut start = false;
    parts::row(ui, &p, "Password", "Change the password you sign in with. Your other devices will be signed out.", |ui| {
        if !open {
            start = parts::button(ui, "Change password", true).clicked();
        }
    });
    if start {
        st.ui.settings.profile.password = Some(Password::default());
    }
    password_form(ui, st);
}

/// Picture and name.
fn identity(ui: &mut Ui, st: &mut State, me: &User) {
    let p = st.palette;
    let (mut rename, mut upload, mut remove) = (None, false, false);
    ui.horizontal_top(|ui| {
        let color = crate::ui::widgets::person_color(&st.members, &me.email);
        parts::picture(ui, &mut st.ui.images, me, color, 76.0);
        ui.add_space(14.0);
        ui.vertical(|ui| {
            let form = &mut st.ui.settings.profile;
            parts::field_label(ui, &p, "Name");
            let mut name = form.name.clone().unwrap_or_else(|| me.name.clone());
            ui.horizontal(|ui| {
                let width = (ui.available_width() - 80.0).clamp(160.0, 320.0);
                let field = parts::field(ui, &p, &mut name, "Your name", width, false);
                if field.changed() {
                    form.name = Some(name.clone());
                }
                if name.trim() != me.name.trim() {
                    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    if (parts::primary(ui, &p, "Save", !form.saving).clicked() || enter) && !form.saving {
                        rename = Some(name.trim().to_owned());
                    }
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                    form.name = None;
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = match (form.uploading, me.avatar.is_some()) {
                    (true, _) => "Uploading…",
                    (false, true) => "Change picture",
                    (false, false) => "Upload picture",
                };
                upload = parts::button(ui, format!("{}  {label}", ICON_ADD_PHOTO_ALTERNATE.codepoint), !form.uploading).clicked();
                if me.avatar.is_some() {
                    remove = parts::button(ui, "Remove", !form.uploading).clicked();
                }
            });
            parts::hint(ui, &p, "PNG, JPEG, GIF or WebP, up to 10 MB.");
        });
    });
    if let Some(name) = rename {
        st.ui.settings.profile.saving = true;
        update(st, UpdateProfile { name: Some(name), avatar: None }, "Name saved");
    }
    if upload {
        upload_picture(st);
    }
    if remove {
        update(st, UpdateProfile { name: None, avatar: Some(None) }, "Picture removed");
    }
}

fn update(st: &mut State, body: UpdateProfile, done: &'static str) {
    let api = st.net.api.clone();
    st.net.spawn(async move { api.patch::<_, User>("/api/me", &body).await }, move |st, res| {
        st.ui.settings.profile.saving = false;
        match res {
            Ok(user) => {
                st.me = Some(user);
                st.ui.settings.profile.name = None;
                st.load_members();
                st.toast(done);
            }
            Err(e) => st.fail(e),
        }
    });
}

fn image_mime(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "application/octet-stream"
    }
}

/// Asks for a picture and makes it the profile picture.
fn upload_picture(st: &mut State) {
    let Some(path) = rfd::FileDialog::new().add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"]).pick_file() else { return };
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "picture".into());
    let data = match std::fs::read(&path) {
        Ok(d) => d,
        Err(e) => return st.error(format!("Couldn't read the picture: {e}")),
    };
    if data.len() as u64 > MAX_UPLOAD_BYTES {
        return st.error("That picture is larger than 10 MB");
    }
    let bytes: Arc<[u8]> = Arc::from(data.as_slice());
    st.ui.settings.profile.uploading = true;
    let api = st.net.api.clone();
    st.net.spawn(async move { api.upload::<User>("/api/me/avatar", &name, image_mime(&name), data).await }, move |st, res| {
        st.ui.settings.profile.uploading = false;
        match res {
            Ok(user) => {
                if let Some(asset) = user.avatar {
                    st.ui.images.set(&asset.to_string(), ImageState::Ready(bytes));
                }
                st.me = Some(user);
                st.load_members();
                st.toast("Profile picture updated");
            }
            Err(e) => st.fail(e),
        }
    });
}

fn password_form(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(form) = &mut st.ui.settings.profile.password else { return };
    let (mut cancel, mut submit) = (false, false);
    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let width = ui.available_width().min(320.0);
        labelled(ui, &p, "Current password", |ui| parts::field(ui, &p, &mut form.current, "", width, true));
        labelled(ui, &p, "New password", |ui| parts::field(ui, &p, &mut form.new, "At least 8 characters", width, true));
        let again = labelled(ui, &p, "New password again", |ui| parts::field(ui, &p, &mut form.again, "", width, true));
        parts::error_line(ui, &p, form.problem().or(form.error.as_deref()));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let label = if form.busy { "Saving…" } else { "Change password" };
            let enter = again.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            submit = (parts::primary(ui, &p, label, form.ready()).clicked() || enter) && form.ready();
            cancel = parts::button(ui, "Cancel", !form.busy).clicked();
        });
    });
    if cancel {
        st.ui.settings.profile.password = None;
    } else if submit {
        form.busy = true;
        form.error = None;
        let body = ChangePassword { current: form.current.clone(), new: form.new.clone() };
        let api = st.net.api.clone();
        st.net.spawn(async move { api.post::<_, ()>("/api/me/password", &body).await }, |st, res| match res {
            Ok(()) => {
                st.ui.settings.profile.password = None;
                st.toast("Password changed. Your other devices were signed out.");
            }
            Err(e) => {
                let error = parts::form_error(st, e);
                if let Some(form) = &mut st.ui.settings.profile.password {
                    form.busy = false;
                    form.error = error;
                }
            }
        });
    }
}

/// A field with its label above.
fn labelled(ui: &mut Ui, p: &Palette, label: &str, add: impl FnOnce(&mut Ui) -> egui::Response) -> egui::Response {
    ui.label(RichText::new(label).font(font(12.5)).color(p.muted));
    let resp = add(ui);
    ui.add_space(6.0);
    resp
}
