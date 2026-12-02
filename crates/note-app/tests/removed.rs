//! Removed from your only workspace: its pages leave the sidebar at once, and the open
//! page closes. `cargo test -p note-app --test removed`

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::net::{Api, LiveStatus};
use note_core::api::{AuthResponse, CreateInvite, Invite, Me, Role, SignupRequest, Workspace};

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

fn sign_up(st: &State, api: &Api, email: &str, name: &str) -> Me {
    let req = SignupRequest { email: email.into(), password: "correct horse".into(), name: name.into() };
    let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
    api.set_token(Some(auth.token));
    st.net.rt.block_on(api.get("/api/me")).unwrap()
}

#[test]
fn removed_from_the_only_workspace() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1000.0, 700.0]).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.prefs.local_port = 0;
    h.state_mut().state.start_local().unwrap();

    // Choi owns a workspace and invites Mina, who then deletes her own.
    let (choi, mina_id, team) = {
        let st = &h.state().state;
        let choi = Api::new();
        choi.set_base(&st.net.api.base());
        let me = sign_up(st, &choi, "choi@example.com", "Choi");
        let team = me.workspaces[0].id;
        let invite: Invite = st.net.rt.block_on(choi.post(&format!("/api/workspaces/{team}/invites"), &CreateInvite { role: Role::Editor, email: None })).unwrap();
        let mina = sign_up(st, &st.net.api, "mina@example.com", "Mina");
        let _: Workspace = st.net.rt.block_on(st.net.api.post(&format!("/api/invites/{}/accept", invite.token), &())).unwrap();
        let own = mina.workspaces[0].id;
        let _: () = st.net.rt.block_on(st.net.api.delete(&format!("/api/workspaces/{own}"))).unwrap();
        (choi, mina.user.id, team)
    };
    let me: Me = {
        let st = &h.state().state;
        st.net.rt.block_on(st.net.api.get("/api/me")).unwrap()
    };
    assert_eq!(me.workspaces.len(), 1, "Mina is only in Choi's workspace");
    h.state_mut().state.signed_in(me);
    wait(&mut h, "Choi's pages, live", |st| st.workspace == Some(team) && !st.pages.is_empty() && st.editor.is_some() && st.live == LiveStatus::Connected);

    // Choi removes her.
    {
        let st = &h.state().state;
        let _: () = st.net.rt.block_on(choi.delete(&format!("/api/workspaces/{team}/members/{mina_id}"))).unwrap();
    }
    wait(&mut h, "the workspace to be gone", |st| st.workspace.is_none());
    let st = &h.state().state;
    assert!(st.pages.is_empty() && st.groups.private_roots.is_empty() && st.groups.public_roots.is_empty(), "no pages left in the sidebar");
    assert!(st.editor.is_none(), "the open page closed");
    assert_eq!(st.route, Route::Home);
    assert!(st.toasts.is_empty(), "no error for the workspace that went away: {:?}", st.toasts.iter().map(|t| &t.text).collect::<Vec<_>>());
    if let Ok(dir) = std::env::var("NOTES_SCREENS") {
        h.run_steps(3);
        h.render().unwrap().save(std::path::Path::new(&dir).join("30-no-workspace.png")).unwrap();
    }
    h.state_mut().state.shutdown();
}
