//! Frame time of a long page: `cargo test -p note-app --release --test perf -- --nocapture`.

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use note_app::NotesApp;
use note_app::app::State;
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::doc::{BlockType, NewBlock, Placement, ROOT};
use note_core::rich::RichText;

fn wait(h: &mut Harness<'_, NotesApp>, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30));
    }
}

#[test]
fn long_page_frame_time() {
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 900.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().unwrap();
        let api = st.net.api.clone();
        let req = SignupRequest { email: "perf@example.com".into(), password: "correct horse".into(), name: "Perf".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).unwrap();
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).unwrap();
        st.signed_in(me);
    }
    wait(&mut h, |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let n = 1500;
    {
        let st = &mut h.state_mut().state;
        let ed = st.editor.as_mut().unwrap();
        let blocks: Vec<NewBlock> = (0..n)
            .map(|i| {
                let kind = match i % 5 { 0 => BlockType::Bullet, 1 => BlockType::Todo, 2 => BlockType::Heading, _ => BlockType::Paragraph };
                let mut b = NewBlock::new(kind).with_text(RichText::plain(&format!("Line {i}: the quick brown fox jumps over the lazy dog, 다람쥐 헌 쳇바퀴에 타고파.")));
                if kind == BlockType::Heading { b.props.level = 2; }
                b
            })
            .collect();
        let doc = ed.session.blocks.clone();
        let mut txn = ed.session.txn();
        doc.insert_many(&mut txn, &blocks, &Placement::End(ROOT.into()));
        drop(txn);
        ed.mark_dirty();
        ed.flush(&st.net);
    }
    h.run_steps(5);
    let frames = 20;
    let start = Instant::now();
    for _ in 0..frames {
        h.step();
    }
    let per = start.elapsed() / frames;
    println!("{} blocks: {:?} per frame", n + 10, per);
    h.state_mut().state.shutdown();
}
