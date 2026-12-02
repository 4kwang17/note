//! Drives Settings on the built-in server — as an owner with two more members and a few
//! invite links, then as a member who isn't an owner — and saves a screenshot of every
//! section in light, dark and a narrow window:
//! `cargo test -p note-app --test settings_screens -- --nocapture`. Set `NOTES_SCREENS` to
//! choose where the PNGs go.

use std::io::Cursor;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui::accesskit::Role as A11yRole;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::net::Api;
use note_app::prefs::ServerChoice;
use note_app::theme::{Accent, ThemePref};
use note_app::ui::images::ImageState;
use note_app::ui::settings::Section;
use note_core::api::{AuthResponse, CreateInvite, Id, Invite, LoginRequest, Me, Member, Role, SignupRequest, UpdateWorkspace, User, Workspace};

const PASSWORD: &str = "correct horse";
const NEW_PASSWORD: &str = "battery staple";

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("settings-screens"))
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.state_mut().state.toasts.clear();
    h.remove_cursor();
    h.run_steps(3);
    let img = h.render().expect("render");
    let path = dir.join(format!("{name}.png"));
    img.save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(4);
}

/// Steps for a while, for pictures to download and decode.
fn settle(h: &mut Harness<'_, NotesApp>) {
    for _ in 0..20 {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
    }
}

fn section(h: &mut Harness<'_, NotesApp>, section: Section) {
    h.state_mut().state.ui.settings.section = section;
    h.run_steps(4);
}

fn theme(h: &mut Harness<'_, NotesApp>, pref: ThemePref) {
    let st = &mut h.state_mut().state;
    st.prefs.theme = pref;
    st.apply_theme();
    h.run_steps(3);
}

/// A 96 px picture to use as a profile photo.
fn picture() -> Vec<u8> {
    let img = image::RgbImage::from_fn(96, 96, |x, y| {
        let d = ((x as i32 - 48).pow(2) + (y as i32 - 38).pow(2)) as f32;
        if d < 18.0 * 18.0 || (y > 64 && ((x as i32 - 48).pow(2) as f32) < 34.0f32.powi(2) - ((y as i32 - 100).pow(2) as f32)) {
            image::Rgb([250, 236, 214])
        } else {
            image::Rgb([60 + x as u8, 120 + (y / 2) as u8, 190])
        }
    });
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).expect("png");
    out.into_inner()
}

/// Creates an account; returns a client signed in as it.
fn account(st: &State, email: &str, name: &str) -> Api {
    let api = Api::new();
    api.set_base(&st.net.api.base());
    let req = SignupRequest { email: email.into(), password: PASSWORD.into(), name: name.into() };
    let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
    api.set_token(Some(auth.token));
    api
}

/// Clicks the `index`th text field of a kind and types into it (replacing what's there).
fn type_into(h: &mut Harness<'_, NotesApp>, role: A11yRole, index: usize, text: &str) {
    h.get_all_by_role(role).nth(index).expect("a text field").click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text(text.into()));
    h.run_steps(3);
}

fn sign_in_check(st: &State, email: &str, password: &str) -> Option<Api> {
    let api = Api::new();
    api.set_base(&st.net.api.base());
    let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/login", &LoginRequest { email: email.into(), password: password.into() })).ok()?;
    api.set_token(Some(auth.token));
    Some(api)
}

fn picture_ready(h: &mut Harness<'_, NotesApp>, asset: Id) -> bool {
    matches!(h.state_mut().state.ui.images.get(&asset.to_string()), ImageState::Ready(_))
}

fn all_sections(h: &mut Harness<'_, NotesApp>, prefix: &str) {
    for (k, s) in [Section::General, Section::Members, Section::Invites, Section::Profile, Section::Appearance, Section::Server].into_iter().enumerate() {
        section(h, s);
        shot(h, &format!("{prefix}{:02}-{}", k + 1, format!("{s:?}").to_lowercase()));
    }
}

#[test]
fn settings_sections() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary; nothing else reads the environment concurrently.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));

    // The owner, on the built-in server, with a picture and a workspace icon.
    let ws = {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        st.prefs.server = ServerChoice::Local;
        let owner = account(st, "choi@example.com", "Choi");
        st.net.api.set_token(owner.token());
        let me: Me = st.net.rt.block_on(st.net.api.get("/api/me")).expect("me");
        let ws = me.workspaces[0].id;
        st.signed_in(me);
        ws
    };
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));

    // Two people join through links; two links wait; one was revoked.
    let avatar = {
        let st = &mut h.state_mut().state;
        let api = st.net.api.clone();
        let rt = st.net.rt.clone();
        let me: User = rt.block_on(api.upload("/api/me/avatar", "me.png", "image/png", picture())).expect("avatar");
        let avatar = me.avatar.expect("avatar id");
        st.me = Some(me);
        let icon = UpdateWorkspace { name: None, icon: Some(Some("🌿".into())) };
        let _: Workspace = rt.block_on(api.patch(&format!("/api/workspaces/{ws}"), &icon)).expect("icon");
        let invite = |role: Role, email: Option<&str>| -> Invite {
            let body = CreateInvite { role, email: email.map(Into::into) };
            rt.block_on(api.post(&format!("/api/workspaces/{ws}/invites"), &body)).expect("invite")
        };
        let mina = account(st, "mina@example.com", "Mina Park");
        let link = invite(Role::Editor, None);
        let _: Workspace = rt.block_on(mina.post(&format!("/api/invites/{}/accept", link.token), &())).expect("mina joins");
        let jun = account(st, "jun@example.com", "Jun Seo");
        let link = invite(Role::Viewer, Some("jun@example.com"));
        let _: Workspace = rt.block_on(jun.post(&format!("/api/invites/{}/accept", link.token), &())).expect("jun joins");
        let revoked = invite(Role::Viewer, None);
        let _: () = rt.block_on(api.delete(&format!("/api/workspaces/{ws}/invites/{}", revoked.id))).expect("revoke");
        invite(Role::Viewer, Some("sora@example.com"));
        invite(Role::Editor, None);
        st.load_workspaces();
        st.navigate(Route::Settings);
        avatar
    };
    wait(&mut h, "members and invites", |st| st.members.len() == 3 && st.ui.settings.invites().is_some_and(|l| l.len() == 5));
    let start = Instant::now();
    while !picture_ready(&mut h, avatar) {
        h.step();
        std::thread::sleep(Duration::from_millis(15));
        assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for the profile picture");
    }
    settle(&mut h);
    all_sections(&mut h, "");

    // Picking the workspace's icon, then renaming it.
    section(&mut h, Section::General);
    h.get_by_label("Change icon").click();
    h.run_steps(4);
    shot(&mut h, "01b-general-icon-picker");
    h.get_by_label("🌱").click_accesskit();
    wait(&mut h, "the new icon", |st| st.current_workspace().is_some_and(|w| w.icon.as_deref() == Some("🌱")));
    let name_field = h.get_all_by_role(A11yRole::TextInput).position(|n| n.value().as_deref() == Some("Choi's Workspace")).expect("the name field");
    type_into(&mut h, A11yRole::TextInput, name_field, "Choi & Friends");
    shot(&mut h, "01c-general-rename");
    h.get_by_label("Save").click();
    wait(&mut h, "the new name", |st| st.current_workspace().is_some_and(|w| w.name == "Choi & Friends"));

    // A link made through the form shows up top, ready to copy.
    section(&mut h, Section::Invites);
    h.get_by_label("Create link").click();
    wait(&mut h, "the new link", |st| st.ui.settings.invites().is_some_and(|l| l.len() == 6));
    h.get_by_label("Past invites (3)").click();
    h.run_steps(3);
    shot(&mut h, "07-invites-new-link");
    let base = h.state().state.net.api.base();
    let newest = h.state().state.ui.settings.invites().and_then(|l| l.first()).cloned().expect("an invite");
    assert_eq!(newest.role, Role::Editor);
    assert!(base.starts_with("http://127.0.0.1:"));

    // The last owner can't step down: the server's reason shows under the list.
    section(&mut h, Section::Members);
    {
        let mut combos = h.get_all_by_role(A11yRole::ComboBox);
        let mine = combos.find(|n| n.accesskit_node().value().as_deref() == Some("Owner")).expect("my role");
        mine.click();
    }
    h.run_steps(3);
    h.get_by_role_and_label(A11yRole::Button, "Viewer").click();
    settle(&mut h);
    settle(&mut h);
    shot(&mut h, "08-members-last-owner");
    assert_eq!(h.state().state.members.iter().filter(|m| m.role == Role::Owner).count(), 1);

    // Changing the password: a mismatch is caught before anything is sent.
    section(&mut h, Section::Profile);
    h.get_by_label("Change password").click();
    h.run_steps(3);
    type_into(&mut h, A11yRole::PasswordInput, 0, PASSWORD);
    type_into(&mut h, A11yRole::PasswordInput, 1, NEW_PASSWORD);
    type_into(&mut h, A11yRole::PasswordInput, 2, "battery stapler");
    shot(&mut h, "04b-profile-password");
    type_into(&mut h, A11yRole::PasswordInput, 2, NEW_PASSWORD);
    h.get_by_label("Change password").click();
    wait(&mut h, "the new password", |st| st.toasts.iter().any(|t| t.text.starts_with("Password changed")));
    assert!(sign_in_check(&h.state().state, "choi@example.com", NEW_PASSWORD).is_some());
    assert!(sign_in_check(&h.state().state, "choi@example.com", PASSWORD).is_none());

    // Sharing the built-in server on the network (after a restart).
    h.state_mut().state.prefs.local_network = true;
    section(&mut h, Section::Server);
    shot(&mut h, "09-server-sharing");
    // How a server elsewhere is shown.
    let local = std::mem::replace(&mut h.state_mut().state.prefs.server, ServerChoice::Remote { url: "https://notes.example.com".into() });
    h.run_steps(3);
    shot(&mut h, "09b-server-remote");
    h.state_mut().state.prefs.server = local;

    // Another accent colour, and everything larger.
    {
        let st = &mut h.state_mut().state;
        st.prefs.accent = Accent::Blue;
        st.prefs.zoom = 1.2;
        st.apply_theme();
    }
    section(&mut h, Section::Invites);
    shot(&mut h, "13-blue-zoomed-invites");
    section(&mut h, Section::Server);
    shot(&mut h, "13b-blue-zoomed-server");
    {
        let st = &mut h.state_mut().state;
        st.prefs.accent = Accent::Neutral;
        st.prefs.zoom = 1.0;
        st.apply_theme();
    }

    theme(&mut h, ThemePref::Dark);
    all_sections(&mut h, "dark-");

    theme(&mut h, ThemePref::Light);
    h.set_size(egui::vec2(800.0, 700.0));
    h.run_steps(4);
    all_sections(&mut h, "narrow-");
    theme(&mut h, ThemePref::Dark);
    section(&mut h, Section::Members);
    shot(&mut h, "narrow-dark-members");
    theme(&mut h, ThemePref::Light);
    h.set_size(egui::vec2(1280.0, 820.0));

    // Mina, an editor here: read-only lists, no Invites, and she can leave.
    {
        let st = &mut h.state_mut().state;
        st.sign_out();
        let api = st.net.api.clone();
        let auth: AuthResponse =
            st.net.rt.block_on(api.post("/api/auth/login", &LoginRequest { email: "mina@example.com".into(), password: PASSWORD.into() })).expect("login");
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    // Her first page there opens (made for her) before we go to Settings.
    wait(&mut h, "Mina's first page", |st| st.tree_loaded && st.editor.as_ref().is_some_and(|e| e.synced));
    if h.state().state.workspace != Some(ws) {
        h.state_mut().state.switch_workspace(ws);
        wait(&mut h, "Choi's workspace", |st| st.tree_loaded && st.editor.as_ref().is_some_and(|e| e.synced));
    }
    h.state_mut().state.navigate(Route::Settings);
    wait(&mut h, "Choi's workspace as Mina", |st| st.workspace == Some(ws) && st.members.len() == 3 && st.route == Route::Settings);
    settle(&mut h);
    section(&mut h, Section::General);
    shot(&mut h, "10-editor-general");
    section(&mut h, Section::Members);
    settle(&mut h);
    shot(&mut h, "11-editor-members");
    section(&mut h, Section::Invites);
    assert_eq!(h.state().state.ui.settings.section, Section::Members, "Invites is for owners");

    // Leaving: back to her own workspace, and Choi's has two members left.
    section(&mut h, Section::General);
    h.get_by_label("Leave").click();
    h.run_steps(3);
    let confirm = h.state_mut().state.ui.confirm.take().expect("a confirmation");
    assert_eq!(confirm.confirm, "Leave");
    (confirm.action)(&mut h.state_mut().state);
    wait(&mut h, "leaving", |st| st.workspaces.len() == 1 && st.workspace.is_some_and(|w| w != ws));
    let owner_view: Vec<Member> = {
        let st = &h.state().state;
        let api = sign_in_check(st, "choi@example.com", NEW_PASSWORD).expect("Choi signs in");
        st.net.rt.block_on(api.get(&format!("/api/workspaces/{ws}/members"))).expect("members")
    };
    assert_eq!(owner_view.len(), 2);

    // Deleting her only workspace leaves the account sections.
    {
        let st = &mut h.state_mut().state;
        st.navigate(Route::Settings);
        st.ui.settings.section = Section::General;
    }
    h.run_steps(4);
    h.get_by_label("Delete workspace").click();
    h.run_steps(3);
    let confirm = h.state_mut().state.ui.confirm.take().expect("a confirmation");
    (confirm.action)(&mut h.state_mut().state);
    wait(&mut h, "deleting", |st| st.workspaces.is_empty() && st.workspace.is_none());
    h.run_steps(6);
    shot(&mut h, "12-no-workspace");
    assert_eq!(h.state().state.ui.settings.section, Section::Profile);
    h.state_mut().state.shutdown();
}
