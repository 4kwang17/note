//! What the UI tests share: stepping the app until something holds, screenshots, and an
//! account on the app's own server.

#![allow(dead_code, reason = "each test binary uses some of the helpers, and `expect` would fail in one that uses them all")]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_core::api::{AuthResponse, Me, SignupRequest};

/// Steps the app until `cond` holds, then a few frames more so it settles.
pub fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
    }
    h.run_steps(4);
}

/// Steps two apps until `cond` holds for them.
pub fn wait_both(a: &mut Harness<'_, NotesApp>, b: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State, &State) -> bool) {
    let start = Instant::now();
    while !cond(&a.state().state, &b.state().state) {
        a.step();
        b.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}");
    }
    a.run_steps(3);
    b.run_steps(3);
}

/// The folder screenshots go to: `NOTES_SCREENS`, else one per test binary under the target's.
pub fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(env!("CARGO_CRATE_NAME").replace('_', "-")))
}

/// Saves the window as `name.png`, without toasts or the pointer, and prints where.
pub fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    h.state_mut().state.toasts.clear();
    h.remove_cursor();
    shot_hovering(h, name);
}

/// Saves the window as it is, pointer and toasts included: for what shows on hover.
pub fn shot_hovering(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = screens_dir();
    std::fs::create_dir_all(&dir).unwrap();
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

/// Signs up on the server the app talks to and signs in.
pub fn sign_up(st: &mut State, email: &str, name: &str) {
    let api = st.net.api.clone();
    let req = SignupRequest { email: email.into(), password: "correct horse".into(), name: name.into() };
    let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
    api.set_token(Some(auth.token));
    let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
    st.signed_in(me);
}

/// Starts the app's own server on a free port and signs up on it.
pub fn local_account(st: &mut State, email: &str, name: &str) {
    st.prefs.local_port = 0;
    st.start_local().expect("local server");
    sign_up(st, email, name);
}
