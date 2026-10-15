//! Invite links (owners only): make one for a role, optionally kept to one email; copy and
//! revoke them. Used, expired and revoked links wait, greyed, in a collapsed list.

use chrono::{DateTime, Datelike, Utc};
use egui::{Align, Align2, CornerRadius, FontId, Frame, Key, Layout, Margin, Rect, RichText, Sense, Ui, UiBuilder, pos2, vec2};
use egui_material_icons::icons::*;
use note_core::api::{CreateInvite, Id, Invite, Role};

use super::{Section, parts};
use crate::app::State;
use crate::prefs::ServerChoice;
use crate::theme::{Palette, font, mono};
use crate::ui::widgets;

pub struct Form {
    role: Role,
    email: String,
    busy: bool,
    error: Option<String>,
    /// The link made last, shown up top to copy.
    created: Option<Id>,
    show_past: bool,
}

impl Default for Form {
    fn default() -> Self {
        Form { role: Role::Editor, email: String::new(), busy: false, error: None, created: None, show_past: false }
    }
}

impl Form {
    /// Coming back to the page: old errors and the last new link no longer apply.
    pub fn forget_messages(&mut self) {
        self.error = None;
        self.created = None;
    }
}

/// Where an invite stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Active,
    Accepted,
    Revoked,
    Expired,
}

/// An invite's status at `now`, checked in the server's order (revoked, used, expired).
pub fn status(invite: &Invite, now: DateTime<Utc>) -> Status {
    if invite.revoked_at.is_some() {
        Status::Revoked
    } else if invite.accepted_at.is_some() {
        Status::Accepted
    } else if invite.expires_at <= now {
        Status::Expired
    } else {
        Status::Active
    }
}

fn plural(n: i64) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// How long a link still works: "Expires in 6 days", "Expires in 5 hours", …
pub fn expiry(expires: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let minutes = (expires - now).num_minutes();
    if minutes <= 0 {
        "Expired".into()
    } else if minutes < 60 {
        format!("Expires in {minutes} min")
    } else if minutes < 24 * 60 {
        let hours = (minutes + 30) / 60;
        format!("Expires in {hours} hour{}", plural(hours))
    } else {
        let days = (minutes + 12 * 60) / (24 * 60);
        format!("Expires in {days} day{}", plural(days))
    }
}

/// A day like "Oct 21" (with the year when it isn't this one).
fn day(t: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let local = t.with_timezone(&chrono::Local);
    if local.year() == now.with_timezone(&chrono::Local).year() { local.format("%b %-d").to_string() } else { local.format("%b %-d, %Y").to_string() }
}

/// What became of a link that no longer works.
fn ended(invite: &Invite, status: Status, now: DateTime<Utc>) -> String {
    match status {
        Status::Accepted => format!("Used {}", day(invite.accepted_at.unwrap_or(invite.created_at), now)),
        Status::Revoked => format!("Revoked {}", day(invite.revoked_at.unwrap_or(invite.created_at), now)),
        Status::Expired => format!("Expired {}", day(invite.expires_at, now)),
        Status::Active => String::new(),
    }
}

/// The link to send for an invite.
pub fn link(base: &str, token: &str) -> String {
    format!("{base}/invite/{token}")
}

/// Where other people reach this server: this computer's network address while the built-in
/// server is shared, else the address the app itself uses.
fn link_base(st: &mut State) -> String {
    if let Some(local) = &st.local
        && local.addr.ip().is_unspecified()
        && let Some(ip) = st.ui.settings.network.lan_ip()
    {
        return super::server::share_address(ip, local.addr.port());
    }
    st.net.api.base()
}

enum Action {
    Copy(String),
    Revoke(Id),
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some(ws) = st.current_workspace().cloned() else { return };
    parts::title(ui, &p, "Invites", &format!("Links that let people join \u{201c}{}\u{201d}.", ws.name));
    new_invite(ui, st, ws.id);
    let base = link_base(st);
    let Some(list) = st.ui.settings.invites.clone() else {
        ui.add_space(16.0);
        match st.ui.settings.invites_error.clone() {
            Some(error) => {
                parts::error_line(ui, &p, Some(&format!("Couldn't load the invite links: {error}")));
                if parts::button(ui, "Try again", true).clicked() {
                    st.ui.settings.invalidate();
                }
            }
            None => {
                ui.spinner();
            }
        }
        return;
    };
    let now = Utc::now();
    let (active, past): (Vec<Invite>, Vec<Invite>) = list.into_iter().partition(|i| status(i, now) == Status::Active);
    let mut actions = Vec::new();
    if let Some(invite) = st.ui.settings.invite_form.created.and_then(|id| active.iter().find(|i| i.id == id)) {
        new_link(ui, &p, &link(&base, &invite.token), &mut actions);
    }

    parts::group(ui, &p, "Active links");
    if active.is_empty() {
        parts::hint(ui, &p, "No links waiting to be used.");
    } else {
        parts::list(&p).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (k, invite) in active.iter().enumerate() {
                if k > 0 {
                    parts::hairline(ui, &p);
                }
                if let Some(a) = active_row(ui, &p, invite, &base, now) {
                    actions.push(a);
                }
            }
        });
    }

    if !past.is_empty() {
        ui.add_space(16.0);
        let form = &mut st.ui.settings.invite_form;
        if past_header(ui, &p, past.len(), form.show_past).clicked() {
            form.show_past = !form.show_past;
        }
        if form.show_past {
            ui.add_space(4.0);
            parts::list(&p).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (k, invite) in past.iter().enumerate() {
                    if k > 0 {
                        parts::hairline(ui, &p);
                    }
                    past_row(ui, &p, invite, now);
                }
            });
        }
    }

    for action in actions {
        match action {
            Action::Copy(url) => {
                ui.ctx().copy_text(url);
                st.toast("Link copied");
            }
            Action::Revoke(id) => revoke(st, ws.id, id),
        }
    }
}

/// The form: role, an optional email, "Create link".
fn new_invite(ui: &mut Ui, st: &mut State, ws: Id) {
    let p = st.palette;
    let local_only = st.prefs.server == ServerChoice::Local && st.local.as_ref().is_some_and(|l| l.addr.ip().is_loopback());
    let form = &mut st.ui.settings.invite_form;
    let mut create = false;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 30.0;
        egui::ComboBox::from_id_salt("invite-role").width(96.0).selected_text(form.role.label()).show_ui(ui, |ui| {
            ui.selectable_value(&mut form.role, Role::Editor, Role::Editor.label());
            ui.selectable_value(&mut form.role, Role::Viewer, Role::Viewer.label());
        });
        let width = (ui.available_width() - 120.0).clamp(160.0, 300.0);
        let field = parts::field(ui, &p, &mut form.email, "Email (optional)", width, false);
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        let label = if form.busy { "Creating…" } else { "Create link" };
        if (parts::primary(ui, &p, label, !form.busy).clicked() || enter) && !form.busy {
            create = true;
        }
    });
    ui.add_space(2.0);
    parts::hint(ui, &p, "A link works for anyone who can reach this server and signs in. Add an email to keep it to one person.");
    let mut go_server = false;
    if local_only {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            parts::hint(ui, &p, "This server only accepts connections from this computer.");
            go_server = ui.link(RichText::new("Let other devices join").font(font(12.5)).color(p.link)).clicked();
        });
    }
    parts::error_line(ui, &p, form.error.as_deref());
    if go_server {
        st.ui.settings.section = Section::Server;
    }
    if create {
        create_invite(st, ws);
    }
}

fn create_invite(st: &mut State, ws: Id) {
    let form = &mut st.ui.settings.invite_form;
    form.busy = true;
    form.error = None;
    let body = CreateInvite { role: form.role, email: Some(form.email.trim().to_owned()).filter(|e| !e.is_empty()) };
    let api = st.net.api.clone();
    st.net.spawn(async move { api.post::<_, Invite>(&format!("/api/workspaces/{ws}/invites"), &body).await }, move |st, res| {
        st.ui.settings.invite_form.busy = false;
        if st.workspace != Some(ws) {
            return;
        }
        match res {
            Ok(invite) => {
                let s = &mut st.ui.settings;
                s.invite_form.email.clear();
                s.invite_form.created = Some(invite.id);
                if let Some(list) = &mut s.invites
                    && !list.iter().any(|i| i.id == invite.id)
                {
                    list.insert(0, invite);
                }
            }
            Err(e) => st.ui.settings.invite_form.error = parts::form_error(st, e),
        }
    });
}

fn revoke(st: &mut State, ws: Id, id: Id) {
    let api = st.net.api.clone();
    st.net.spawn(async move { api.delete::<()>(&format!("/api/workspaces/{ws}/invites/{id}")).await }, move |st, res| match res {
        Ok(()) => {
            let s = &mut st.ui.settings;
            if let Some(invite) = s.invites.as_mut().and_then(|l| l.iter_mut().find(|i| i.id == id)) {
                invite.revoked_at = Some(Utc::now());
            }
            if s.invite_form.created == Some(id) {
                s.invite_form.created = None;
            }
            st.toast("Link revoked");
        }
        Err(e) => st.fail(e),
    });
}

/// The link just made, to copy and send.
fn new_link(ui: &mut Ui, p: &Palette, url: &str, actions: &mut Vec<Action>) {
    ui.add_space(14.0);
    Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(14, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new("New link — send it to the person you're inviting.").font(font(12.5)).color(p.muted));
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 110.0).max(80.0);
            let g = parts::one_line(ui, url, mono(13.0), p.text, width);
            let (rect, resp) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
            ui.painter().galley(pos2(rect.left(), rect.center().y - g.size().y / 2.0), g, p.text);
            resp.on_hover_text(url);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if parts::card_button(ui, p, format!("{}  Copy link", ICON_CONTENT_COPY.codepoint)).clicked() {
                    actions.push(Action::Copy(url.to_owned()));
                }
            });
        });
    });
}

/// Who a link is for.
fn audience(invite: &Invite) -> &str {
    invite.email.as_deref().unwrap_or("Anyone with the link")
}

fn active_row(ui: &mut Ui, p: &Palette, invite: &Invite, base: &str, now: DateTime<Utc>) -> Option<Action> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 56.0), Sense::hover());
    let inner = rect.shrink2(vec2(14.0, 0.0));
    ui.painter().text(
        pos2(inner.left() + 10.0, inner.center().y),
        Align2::CENTER_CENTER,
        ICON_LINK.codepoint,
        FontId::new(20.0, ICON_LINK.font_family()),
        p.muted,
    );

    let mut action = None;
    let controls = Rect::from_min_max(pos2(inner.right() - 150.0, inner.top()), inner.max);
    let mut c = ui.new_child(UiBuilder::new().max_rect(controls).layout(Layout::right_to_left(Align::Center)));
    c.spacing_mut().item_spacing.x = 4.0;
    if widgets::icon_button(&mut c, ICON_CLOSE, "Revoke — the link stops working", p).clicked() {
        action = Some(Action::Revoke(invite.id));
    }
    if c.button(format!("{}  Copy link", ICON_CONTENT_COPY.codepoint)).clicked() {
        action = Some(Action::Copy(link(base, &invite.token)));
    }

    let left = inner.left() + 32.0;
    let width = (c.min_rect().left() - 12.0 - left).max(40.0);
    let top = inner.center().y - 18.0;
    let pill = parts::pill(ui.painter(), p, pos2(left, top + 9.0), invite.role.label());
    let who = parts::one_line(ui, audience(invite), font(14.0), p.text, width - pill.width() - 8.0);
    ui.painter().galley(pos2(pill.right() + 8.0, pill.center().y - who.size().y / 2.0), who, p.text);
    let when = format!("{} · {}", expiry(invite.expires_at, now), day(invite.expires_at, now));
    let when = parts::one_line(ui, &when, font(12.5), p.muted, width);
    ui.painter().galley(pos2(left, top + 22.0), when, p.muted);
    action
}

fn past_header(ui: &mut Ui, p: &Palette, count: usize, open: bool) -> egui::Response {
    let text = format!("Past invites ({count})");
    let g = ui.painter().layout_no_wrap(text, font(13.5), p.muted);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 34.0, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Past invites ({count})")));
    if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.hover);
    }
    let icon = if open { ICON_EXPAND_MORE } else { ICON_CHEVRON_RIGHT };
    ui.painter().text(pos2(rect.left() + 12.0, rect.center().y), Align2::CENTER_CENTER, icon.codepoint, FontId::new(18.0, icon.font_family()), p.muted);
    ui.painter().galley(pos2(rect.left() + 24.0, rect.center().y - g.size().y / 2.0), g, p.muted);
    resp.on_hover_text("Links that were used, revoked or ran out")
}

/// A link that no longer works, greyed.
fn past_row(ui: &mut Ui, p: &Palette, invite: &Invite, now: DateTime<Utc>) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
    let inner = rect.shrink2(vec2(14.0, 0.0));
    let end = ended(invite, status(invite, now), now);
    let end_g = ui.painter().layout_no_wrap(end, font(12.5), p.faint);
    let end_x = inner.right() - end_g.size().x;
    ui.painter().galley(pos2(end_x, inner.center().y - end_g.size().y / 2.0), end_g, p.faint);
    let text = format!("{} · {}", invite.role.label(), audience(invite));
    let g = parts::one_line(ui, &text, font(13.5), p.faint, end_x - 16.0 - inner.left());
    ui.painter().galley(pos2(inner.left(), inner.center().y - g.size().y / 2.0), g, p.faint);
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn invite(expires_in_hours: i64, now: DateTime<Utc>) -> Invite {
        Invite {
            id: Id::nil(),
            token: "tok".into(),
            role: Role::Editor,
            email: None,
            created_at: now - Duration::hours(1),
            expires_at: now + Duration::hours(expires_in_hours),
            accepted_at: None,
            revoked_at: None,
        }
    }

    #[test]
    fn statuses_follow_the_server() {
        let now = Utc.with_ymd_and_hms(2026, 10, 14, 12, 0, 0).unwrap();
        let mut i = invite(24, now);
        assert_eq!(status(&i, now), Status::Active);
        i.expires_at = now;
        assert_eq!(status(&i, now), Status::Expired);
        i.accepted_at = Some(now);
        assert_eq!(status(&i, now), Status::Accepted);
        i.revoked_at = Some(now);
        assert_eq!(status(&i, now), Status::Revoked);
    }

    #[test]
    fn expiry_reads_naturally() {
        let now = Utc.with_ymd_and_hms(2026, 10, 14, 12, 0, 0).unwrap();
        assert_eq!(expiry(now + Duration::days(7) - Duration::seconds(5), now), "Expires in 7 days");
        assert_eq!(expiry(now + Duration::hours(30), now), "Expires in 1 day");
        assert_eq!(expiry(now + Duration::hours(5), now), "Expires in 5 hours");
        assert_eq!(expiry(now + Duration::minutes(70), now), "Expires in 1 hour");
        assert_eq!(expiry(now + Duration::minutes(20), now), "Expires in 20 min");
        assert_eq!(expiry(now - Duration::minutes(1), now), "Expired");
    }

    #[test]
    fn links_point_at_the_invite_page() {
        assert_eq!(link("http://192.168.0.12:7878", "AbC_d"), "http://192.168.0.12:7878/invite/AbC_d");
        assert_eq!(crate::ui::welcome::parse_invite_link(&link("http://10.0.0.2:7878", "xyz")), Some(("http://10.0.0.2:7878".into(), "xyz".into())));
    }
}
