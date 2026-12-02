//! One Notes window: a Notes started while another runs hands over its file (as a file
//! manager's "Open with" starts one) and the running one shows it; a wrong secret is ignored;
//! once the running Notes ends, a new one starts by itself.

use std::io::{BufRead, BufReader, Write};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::instance;

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

/// Hands `path` over from another thread (as another Notes would), stepping the window meanwhile.
fn hand_over(h: &mut Harness<'_, NotesApp>, path: Option<std::path::PathBuf>) -> bool {
    let other = std::thread::spawn(move || instance::hand_over(path.as_deref()));
    let start = Instant::now();
    while !other.is_finished() {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(20), "the hand-over hangs");
    }
    other.join().unwrap()
}

#[test]
fn a_second_notes_hands_its_file_to_the_first() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let notes = docs.path().join("notes.txt");
    std::fs::write(&notes, "from the file manager\n").unwrap();
    // Nobody to hand over to: this Notes starts by itself.
    assert!(!instance::hand_over(Some(&notes)));

    let mut h = Harness::builder().with_size([1000.0, 640.0]).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(home.path().join("NOTE")).expect("vault");
    wait(&mut h, "the vault", |st| st.tree_loaded);
    instance::listen(&h.state().state);
    let secret_file = home.path().join("instance");
    assert!(secret_file.exists());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&secret_file).unwrap().permissions().mode() & 0o777, 0o600, "only its user reads the secret");
    }

    // Another Notes started on a file: this one shows it, in its main view.
    assert!(hand_over(&mut h, Some(notes.clone())), "the running Notes took the file");
    wait(&mut h, "the file handed over", |st| st.route == Route::File(notes.clone()));
    // Started with nothing: the window just comes forward.
    assert!(hand_over(&mut h, None));
    assert_eq!(h.state().state.route, Route::File(notes.clone()));

    // A wrong secret gets nothing.
    let text = std::fs::read_to_string(&secret_file).unwrap();
    let port: u16 = text.split_whitespace().next().unwrap().parse().unwrap();
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    write!(stream, "not-the-secret\n{}\n", docs.path().display()).unwrap();
    h.run_steps(10);
    let mut reply = String::new();
    let _ = BufReader::new(&stream).read_line(&mut reply);
    assert!(reply.is_empty(), "no answer: {reply:?}");
    assert_eq!(h.state().state.route, Route::File(notes.clone()), "nothing opened");

    // Ended: the next Notes starts by itself again.
    h.state_mut().state.shutdown();
    assert!(!secret_file.exists());
    assert!(!instance::hand_over(Some(&notes)));
}
