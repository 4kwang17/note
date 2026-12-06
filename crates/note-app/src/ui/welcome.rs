//! First run: open or create a vault (a folder of Markdown files, no account), or pick a
//! server and sign in or create an account there.

use egui::{Align, CornerRadius, Frame, Key, Layout, Margin, RichText, Sense, Stroke, TextEdit, Ui};
use egui_material_icons::icons::*;
use note_core::api::{AuthResponse, HostedInfo, JoinHosted, LoginRequest, Me, ServerInfo, SignupRequest};

use crate::app::{Phase, State};
use crate::prefs::ServerChoice;
use crate::theme::bold;
use crate::ui::widgets::primary_button;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Choose,
    /// Naming a new vault and where it goes.
    NewVault,
    Server,
    Account,
    /// Joining a page someone hosts on their Wi-Fi, under a name.
    Guest,
}

pub struct Welcome {
    step: Step,
    /// Which server the account step is for.
    local: bool,
    url: String,
    info: Option<ServerInfo>,
    signup: bool,
    name: String,
    email: String,
    password: String,
    busy: bool,
    error: Option<String>,
    /// An invite token to accept once signed in.
    invite: Option<String>,
    /// A new vault's name, and the folder it goes in.
    vault_name: String,
    vault_parent: std::path::PathBuf,
    /// A hosted page's link key, and what it opens.
    hosted: Option<(String, HostedInfo)>,
}

impl Welcome {
    fn new(step: Step) -> Welcome {
        Welcome {
            step,
            local: false,
            url: String::new(),
            info: None,
            signup: false,
            name: String::new(),
            email: String::new(),
            password: String::new(),
            busy: false,
            error: None,
            invite: None,
            vault_name: "Notes".into(),
            vault_parent: directories::UserDirs::new().and_then(|d| d.document_dir().map(|p| p.to_path_buf())).unwrap_or_else(|| std::path::PathBuf::from(".")),
            hosted: None,
        }
    }

    pub fn start() -> Welcome {
        Welcome::new(Step::Choose)
    }

    /// The form for a new vault, made inside `parent`.
    pub fn new_vault_in(parent: std::path::PathBuf) -> Welcome {
        Welcome { vault_parent: parent, ..Welcome::new(Step::NewVault) }
    }

    /// The sign-in form for the server already chosen.
    pub fn sign_in(email: String) -> Welcome {
        Welcome { email, ..Welcome::new(Step::Account) }
    }

    /// The address field, for a server or a hosted page's link.
    pub fn connect() -> Welcome {
        Welcome::new(Step::Server)
    }
}

fn welcome(st: &mut State) -> &mut Welcome {
    match &mut st.phase {
        Phase::Welcome(w) => w,
        _ => unreachable!("welcome screen without welcome state"),
    }
}

/// `http://host:port/invite/TOKEN` → (server URL, token).
pub fn parse_invite_link(link: &str) -> Option<(String, String)> {
    let link = link.trim();
    let idx = link.find("/invite/")?;
    let base = &link[..idx];
    let token = link[idx + "/invite/".len()..].trim_end_matches('/').to_owned();
    (base.starts_with("http") && !token.is_empty()).then(|| (base.to_owned(), token))
}

/// `http://host:port/p/KEY` (or a page under it) → (the computer's address, the key).
pub fn parse_hosted_link(link: &str) -> Option<(String, String)> {
    let link = link.trim();
    let rest = link.strip_prefix("http://").or_else(|| link.strip_prefix("https://"))?;
    let (host, path) = rest.split_once('/')?;
    let key = path.strip_prefix("p/")?.split(['/', '?', '#']).next()?;
    (!host.is_empty() && !key.is_empty()).then(|| (link[..link.len() - rest.len() + host.len()].to_owned(), key.to_owned()))
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    // Sign-in for a server chosen before: learn about it once.
    if welcome(st).step == Step::Account && welcome(st).info.is_none() && !welcome(st).busy {
        let local = st.prefs.server == ServerChoice::Local;
        welcome(st).local = local;
        fetch_info(st);
    }
    let width = 380.0;
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.add_space((ui.available_height() * 0.12).max(30.0));
        ui.vertical_centered(|ui| {
            ui.set_max_width(width);
            ui.label(RichText::new("📝").size(44.0));
            ui.add_space(6.0);
            ui.label(RichText::new("Notes").font(bold(28.0)));
            ui.add_space(4.0);
            // A server keeps its notes in its database, not in files.
            let tagline = match welcome(st).step {
                Step::Server | Step::Account => "Pages, a calendar, a graph and a health log, written together live on a server.",
                Step::Guest => "A page someone is hosting on this Wi-Fi, to read and write together.",
                Step::Choose | Step::NewVault => "Pages, a calendar, a graph and a health log, kept as Markdown files in a folder you choose.",
            };
            ui.label(RichText::new(tagline).color(p.muted));
            ui.add_space(24.0);
            match welcome(st).step {
                Step::Choose => choose(ui, st),
                Step::NewVault => new_vault(ui, st),
                Step::Server => server(ui, st),
                Step::Account => account(ui, st),
                Step::Guest => guest(ui, st),
            }
            // Opening a vault moves on from this screen.
            if let Phase::Welcome(w) = &st.phase
                && let Some(err) = w.error.clone()
            {
                ui.add_space(10.0);
                ui.label(RichText::new(err).color(p.danger));
            }
        });
    });
}

fn choice_card(ui: &mut Ui, st: &State, icon: egui_material_icons::MaterialIcon, title: &str, body: &str) -> bool {
    let p = st.palette;
    let resp = Frame::new()
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(icon.rich_text().size(26.0).color(p.accent));
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).font(bold(15.0)));
                    ui.label(RichText::new(body).size(12.5).color(p.muted));
                });
            });
        })
        .response;
    let click = ui.interact(resp.rect, ui.scope_id().with(title), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
    click.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    if click.hovered() {
        ui.painter().rect_stroke(resp.rect, CornerRadius::same(10), Stroke::new(1.5, p.accent), egui::StrokeKind::Inside);
    }
    click.clicked()
}

fn choose(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let recent: Vec<String> = st.prefs.recent_vaults.iter().filter(|v| std::path::Path::new(v).is_dir()).cloned().collect();
    if !recent.is_empty() {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.label(RichText::new("Recent vaults").size(12.5).color(p.muted));
            for path in recent.iter().take(4) {
                let name = std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone());
                let resp = ui.add(egui::Button::new(RichText::new(format!("{}  {name}", ICON_FOLDER.codepoint)).size(14.5)).frame_when_inactive(false)).on_hover_text(short_path(std::path::Path::new(path)));
                if resp.clicked() {
                    open(st, path.into());
                }
            }
        });
        ui.add_space(14.0);
    }
    if choice_card(ui, st, ICON_FOLDER_OPEN, "Open a folder as a vault", "Your notes as Markdown files, also an Obsidian vault. No account needed.")
        && let Some(path) = rfd::FileDialog::new().set_title("Open a folder as a vault").pick_folder()
    {
        open(st, path);
    }
    ui.add_space(10.0);
    if choice_card(ui, st, ICON_CREATE_NEW_FOLDER, "Create a new vault", "A new folder for your notes. Sync it with iCloud Drive, Dropbox or git to use it elsewhere.") {
        let w = welcome(st);
        w.step = Step::NewVault;
        w.error = None;
    }
    ui.add_space(10.0);
    if choice_card(ui, st, ICON_CLOUD, "Connect to a server", "Sign in to a Notes server that you or your team runs, or join a page someone hosts on your Wi-Fi.") {
        let w = welcome(st);
        w.step = Step::Server;
        w.error = None;
    }
    ui.add_space(14.0);
    let host = ui.link(RichText::new("Host a server on this computer for others…").size(12.5).color(p.muted));
    if host.on_hover_text("Notes kept in a database on this computer, which people on your network can join with an account").clicked() {
        match st.start_local() {
            Ok(()) => {
                let w = welcome(st);
                w.local = true;
                w.step = Step::Account;
                w.error = None;
                fetch_info(st);
            }
            Err(e) => welcome(st).error = Some(format!("Couldn't start the built-in server: {e}")),
        }
    }
}

/// A path with the home folder as `~`.
pub fn short_path(path: &std::path::Path) -> String {
    let home = directories::UserDirs::new().map(|d| d.home_dir().to_path_buf());
    match home.and_then(|h| path.strip_prefix(&h).ok().map(|rest| format!("~/{}", rest.display()))) {
        Some(short) => short,
        None => path.display().to_string(),
    }
}

fn open(st: &mut State, path: std::path::PathBuf) {
    if let Err(e) = st.open_vault(path) {
        st.phase = Phase::Welcome(Box::new(Welcome { error: Some(format!("Couldn't open the vault: {e}")), ..Welcome::start() }));
    }
}

/// Where a new vault goes: its name, and the folder it's made in.
fn new_vault(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.label(RichText::new("Create a new vault").font(bold(16.0)));
        ui.add_space(12.0);
        ui.label(RichText::new("Name").size(12.5).color(p.muted));
        let name = ui.add(TextEdit::singleline(&mut welcome(st).vault_name).hint_text("Notes").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
        ui.add_space(8.0);
        ui.label(RichText::new("Location").size(12.5).color(p.muted));
        let parent = welcome(st).vault_parent.clone();
        ui.horizontal(|ui| {
            ui.label(RichText::new(short_path(&parent)).size(13.0));
            if ui.button("Change…").clicked()
                && let Some(dir) = rfd::FileDialog::new().set_title("Where to create the vault").set_directory(&parent).pick_folder()
            {
                welcome(st).vault_parent = dir;
            }
        });
        ui.add_space(14.0);
        let typed = note_core::export::safe_name(welcome(st).vault_name.trim());
        let ready = !welcome(st).vault_name.trim().is_empty();
        let target = parent.join(&typed);
        if ready {
            ui.label(RichText::new(format!("Your notes will be in {}", short_path(&target))).size(12.0).color(p.faint));
            ui.add_space(8.0);
        }
        let go = primary_button(ui, "Create vault", &p, ready).clicked() || (ready && name.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
        if go {
            open(st, target);
        }
        ui.add_space(8.0);
        if ui.link("← Back").clicked() {
            *welcome(st) = Welcome::start();
        }
    });
}

fn server(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    ui.label(RichText::new("Server address, invite link or hosted page link").color(p.muted));
    let busy = welcome(st).busy;
    let resp = ui.add(TextEdit::singleline(&mut welcome(st).url).hint_text("http://192.168.0.10:7878").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)));
    if welcome(st).url.is_empty() {
        resp.request_focus();
    }
    ui.add_space(10.0);
    let go = primary_button(ui, if busy { "Connecting…" } else { "Continue" }, &p, !busy && !welcome(st).url.trim().is_empty()).clicked()
        || (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
    if go && !busy {
        let raw = welcome(st).url.trim().to_owned();
        if let Some((url, key)) = parse_hosted_link(&raw) {
            st.net.api.set_base(&url);
            fetch_hosted(st, key);
            return;
        }
        let (url, invite) = match parse_invite_link(&raw) {
            Some((base, token)) => (base, Some(token)),
            None => {
                let u = if raw.starts_with("http://") || raw.starts_with("https://") { raw } else { format!("http://{raw}") };
                (u.trim_end_matches('/').to_owned(), None)
            }
        };
        st.net.api.set_base(&url);
        let w = welcome(st);
        w.url = url;
        w.invite = invite;
        w.local = false;
        fetch_info(st);
    }
    ui.add_space(8.0);
    if ui.link("← Back").clicked() {
        *welcome(st) = Welcome::start();
    }
}

/// What a hosted page's link opens, before joining it.
fn fetch_hosted(st: &mut State, key: String) {
    welcome(st).busy = true;
    welcome(st).error = None;
    let api = st.net.api.clone();
    let path = format!("/api/hosted?key={}", crate::ui::search::encode_query(&key));
    st.net.spawn(async move { api.get::<HostedInfo>(&path).await }, move |st, res| {
        let Phase::Welcome(w) = &mut st.phase else { return };
        w.busy = false;
        match res {
            Ok(info) => {
                w.hosted = Some((key, info));
                if w.name.trim().is_empty() {
                    w.name = crate::app::owner_name();
                }
                w.step = Step::Guest;
            }
            Err(e) if e.status == 0 => w.error = Some("Can't reach that computer. Check that you're on the same Wi-Fi and that the page is still hosted.".into()),
            Err(e) => w.error = Some(e.message),
        }
    });
}

/// Joining a hosted page: the name the others see.
fn guest(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let Some((_, info)) = welcome(st).hosted.clone() else {
        welcome(st).step = Step::Server;
        return;
    };
    let busy = welcome(st).busy;
    let title = if info.title.trim().is_empty() { "Untitled" } else { info.title.as_str() };
    let icon = note_core::icons::emoji_prefix(info.icon.as_deref());
    ui.label(RichText::new(format!("Join {icon}\u{201c}{title}\u{201d}")).font(bold(16.0)));
    ui.add_space(4.0);
    let can = if info.can_edit { "read and edit it with them" } else { "read it" };
    ui.label(RichText::new(format!("{} is hosting this page on the Wi-Fi. You can {can} while it's hosted.", info.host)).size(12.5).color(p.muted));
    ui.add_space(14.0);
    let field = ui.with_layout(Layout::top_down(Align::Min), |ui| {
        ui.label(RichText::new("Your name").size(12.5).color(p.muted));
        ui.add(TextEdit::singleline(&mut welcome(st).name).hint_text("Shown to the others").desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)))
    });
    ui.add_space(14.0);
    let ready = !welcome(st).name.trim().is_empty() && !busy;
    let go = primary_button(ui, if busy { "Joining…" } else { "Join" }, &p, ready).clicked() || (ready && field.inner.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
    if go {
        join(st);
    }
    ui.add_space(8.0);
    if ui.link("← Back").clicked() {
        let w = welcome(st);
        w.step = Step::Server;
        w.hosted = None;
        w.error = None;
    }
}

fn join(st: &mut State) {
    let (key, info, name, url) = {
        let w = welcome(st);
        let (Some((key, info)), Some((url, _))) = (w.hosted.clone(), parse_hosted_link(&w.url)) else { return };
        w.busy = true;
        w.error = None;
        (key, info, w.name.trim().to_owned(), url)
    };
    let api = st.net.api.clone();
    st.net.spawn(
        async move {
            let auth: AuthResponse = api.post("/api/hosted/join", &JoinHosted { key, name }).await?;
            api.set_token(Some(auth.token.clone()));
            api.get::<Me>("/api/me").await
        },
        move |st, res| match res {
            Ok(me) => st.joined_hosted(url, info.title, info.host, me),
            Err(e) => {
                st.net.api.set_token(None);
                if let Phase::Welcome(w) = &mut st.phase {
                    w.busy = false;
                    w.error = Some(e.message);
                }
            }
        },
    );
}

fn fetch_info(st: &mut State) {
    welcome(st).busy = true;
    welcome(st).error = None;
    let api = st.net.api.clone();
    st.net.spawn(async move { api.get::<ServerInfo>("/api/info").await }, |st, res| {
        let Phase::Welcome(w) = &mut st.phase else { return };
        w.busy = false;
        match res {
            Ok(info) => {
                // Someone with an invite is most likely new here.
                w.signup = !info.has_users || w.invite.is_some();
                w.info = Some(info);
                w.step = Step::Account;
            }
            Err(e) => w.error = Some(if e.status == 0 { "Can't reach that server. Check the address and that it's running.".into() } else { e.message }),
        }
    });
}

fn account(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let (local, signup, busy, has_users, open) = {
        let w = welcome(st);
        // An invite lets you sign up where sign-up is otherwise closed.
        (w.local, w.signup, w.busy, w.info.as_ref().is_some_and(|i| i.has_users), w.info.as_ref().is_none_or(|i| i.open_signup) || w.invite.is_some())
    };
    let where_ = if local { "on this computer".to_owned() } else { format!("on {}", st.net.api.base().trim_start_matches("http://").trim_start_matches("https://")) };
    ui.label(RichText::new(if signup { format!("Create your account {where_}") } else { format!("Sign in {where_}") }).font(bold(16.0)));
    ui.add_space(12.0);
    let field = |ui: &mut Ui, label: &str, value: &mut String, password: bool, hint: &str| {
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            ui.label(RichText::new(label).size(12.5).color(p.muted));
            ui.add(TextEdit::singleline(value).password(password).hint_text(hint).desired_width(f32::INFINITY).margin(Margin::symmetric(10, 8)))
        })
        .inner
    };
    if signup {
        field(ui, "Name", &mut welcome(st).name, false, "Your name");
        ui.add_space(6.0);
    }
    let email = field(ui, "Email", &mut welcome(st).email, false, "you@example.com");
    if welcome(st).email.is_empty() && !signup {
        email.request_focus();
    }
    ui.add_space(6.0);
    let pw = field(ui, "Password", &mut welcome(st).password, true, if signup { "At least 8 characters" } else { "" });
    ui.add_space(14.0);
    let ready = !welcome(st).email.trim().is_empty() && !welcome(st).password.is_empty();
    let label = match (busy, signup) {
        (true, _) => "Please wait…",
        (false, true) => "Create account",
        (false, false) => "Sign in",
    };
    let submit = primary_button(ui, label, &p, ready && !busy).clicked() || (pw.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && ready);
    if submit && !busy {
        authenticate(st);
    }
    ui.add_space(10.0);
    ui.horizontal_wrapped(|ui| {
        if has_users && (open || signup) {
            let other = if signup { "I have an account — sign in" } else { "Create an account" };
            if ui.link(other).clicked() {
                let w = welcome(st);
                w.signup = !w.signup;
                w.error = None;
            }
        }
    });
    ui.add_space(4.0);
    if ui.link(RichText::new("Use a different server").color(p.muted)).clicked() {
        st.change_server();
    }
    if local {
        ui.add_space(14.0);
        ui.label(RichText::new(format!("Data folder: {}", crate::prefs::local_data_dir().display())).size(11.5).color(p.faint));
    }
}

fn authenticate(st: &mut State) {
    let (signup, name, email, password, local, invite, url) = {
        let w = welcome(st);
        w.busy = true;
        w.error = None;
        (w.signup, w.name.trim().to_owned(), w.email.trim().to_owned(), w.password.clone(), w.local, w.invite.clone(), w.url.clone())
    };
    let api = st.net.api.clone();
    st.net.spawn(
        async move {
            let auth = if signup {
                // The invite also lets us sign up on a server that is otherwise closed.
                let path = match &invite {
                    Some(token) => format!("/api/auth/signup?invite={}", crate::ui::search::encode_query(token)),
                    None => "/api/auth/signup".to_owned(),
                };
                api.post::<_, AuthResponse>(&path, &SignupRequest { email, password, name }).await?
            } else {
                api.post::<_, AuthResponse>("/api/auth/login", &LoginRequest { email, password }).await?
            };
            api.set_token(Some(auth.token.clone()));
            if let Some(token) = &invite {
                // Join the workspace the link was for (errors are shown, not fatal).
                let _ = api.post::<_, note_core::api::Workspace>(&format!("/api/invites/{token}/accept"), &()).await;
            }
            api.get::<Me>("/api/me").await
        },
        move |st, res| match res {
            Ok(me) => {
                st.prefs.server = if local { ServerChoice::Local } else { ServerChoice::Remote { url: if url.is_empty() { st.net.api.base() } else { url } } };
                st.signed_in(me);
            }
            Err(e) => {
                st.net.api.set_token(None);
                if let Phase::Welcome(w) = &mut st.phase {
                    w.busy = false;
                    w.error = Some(e.message);
                }
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_links() {
        assert_eq!(parse_hosted_link("http://192.168.0.12:51234/p/AbC_d-1"), Some(("http://192.168.0.12:51234".into(), "AbC_d-1".into())));
        assert_eq!(parse_hosted_link(" http://192.168.0.12:51234/p/key/1f0e?part=1 "), Some(("http://192.168.0.12:51234".into(), "key".into())));
        assert_eq!(parse_hosted_link("http://[fe80::1]:80/p/key/"), Some(("http://[fe80::1]:80".into(), "key".into())));
        assert_eq!(parse_hosted_link("http://10.0.0.2:7878/invite/abc"), None);
        assert_eq!(parse_hosted_link("http://10.0.0.2:7878"), None);
        assert_eq!(parse_hosted_link("http://10.0.0.2:7878/p/"), None);
    }
}
