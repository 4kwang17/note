//! Reading a page aloud and dictation, against a stand-in for the study site's voice server
//! (`NOTES_VOICE_URL`): its voices, speech for each sentence, and text for what's said.
//! Saves screenshots: `cargo test -p note-app --test voice_screens -- --nocapture`
//! (`NOTES_SCREENS` picks the folder).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::CursorReq;
use note_app::ui::settings::Section;
use note_app::voice::{self, Server};
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT, TextTarget};
use note_core::rich::RichText;

/// What the stand-in heard: method and path (with the query).
type Seen = Arc<Mutex<Vec<String>>>;

/// A short tone, as the server's speech.
fn tone() -> Vec<u8> {
    let samples: Vec<f32> = (0..2205).map(|i| (i as f32 * 0.06).sin() * 0.05).collect();
    voice::wav(&samples, 22050)
}

fn stand_in() -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let log = log.clone();
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let mut parts = line.split_whitespace();
                let (method, path) = (parts.next().unwrap_or_default().to_owned(), parts.next().unwrap_or_default().to_owned());
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    reader.read_line(&mut h).unwrap();
                    if h.trim_end().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                }
                let mut body = vec![0; len];
                reader.read_exact(&mut body).unwrap();
                log.lock().unwrap().push(format!("{method} {path}"));
                let (ctype, reply): (&str, Vec<u8>) = if path.starts_with("/voices") {
                    ("application/json", br#"[{"id":"arona","label":"Arona","group":"Blue Archive"},{"id":"megumin","label":"Megumin","group":"KonoSuba"}]"#.to_vec())
                } else if path.starts_with("/tts") {
                    ("audio/wav", tone())
                } else if method == "POST" {
                    assert!(body.starts_with(b"RIFF"), "a WAV recording");
                    std::thread::sleep(Duration::from_millis(1200));
                    ("application/json", br#"{"text": " Dictated words from the test. "}"#.to_vec())
                } else {
                    ("application/json", br#"{"ready": true}"#.to_vec())
                };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", reply.len());
                let _ = stream.write_all(&reply);
            });
        }
    });
    (url, seen)
}

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("voice-screens"))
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
    h.run_steps(2);
}

fn reading_text(st: &State) -> Option<String> {
    let ed = st.editor.as_ref()?;
    let (block, range) = ed.reading.clone()?;
    let row = ed.rows.iter().find(|r| r.block.id == block)?;
    Some(match range {
        Some(r) => row.block.text.slice(r).as_str().to_owned(),
        None => row.block.text.as_str().lines().next().unwrap_or_default().to_owned(),
    })
}

const PARAGRAPH: &str = "A process does not simply run from start to finish. Most of the time it waits for the CPU, e.g. for its turn, or for something else. The OS keeps track of this by giving every process a state.";

#[test]
fn reading_aloud_and_dictation() {
    let (url, seen) = stand_in();
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary, before the app starts.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_VOICE_URL", &url);
    }
    let mut h = Harness::builder().with_size([1200.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(docs.path().join("Study")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    {
        let st = &mut h.state_mut().state;
        let ed = st.editor.as_mut().unwrap();
        let blocks = vec![
            NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Process states")),
            NewBlock::paragraph(RichText::plain(PARAGRAPH)),
            NewBlock::new(BlockType::Code).with_text(RichText::plain("fork();")),
            NewBlock::new(BlockType::Quiz).with_text(RichText::plain("[mcq]\nWhich state waits for the CPU?\n\n- [x] Ready\n- [ ] Waiting\n\nExplanation: Ready processes need only the CPU.")),
        ];
        let doc = ed.session.blocks.clone();
        let mut txn = ed.session.txn();
        for (id, _) in doc.children_of(&txn, ROOT) {
            doc.remove(&mut txn, &id);
        }
        doc.insert_many(&mut txn, &blocks, &Placement::End(ROOT.into()));
        drop(txn);
        ed.mark_dirty();
        ed.flush(&st.net);
    }
    h.run_steps(4);

    // The server's voices.
    voice::Voice::check(&mut h.state_mut().state, false);
    wait(&mut h, "the voice server", |st| st.voice.server.state == Server::Up);
    assert_eq!(h.state().state.voice.voices.len(), 2);
    h.state_mut().state.prefs.voice.voice = "megumin".into();

    // Read aloud: sentence by sentence, the one being read shaded; code is skipped, a quiz
    // reads its question and options.
    voice::read_page(&mut h.state_mut().state);
    wait(&mut h, "the first sentence", |st| reading_text(st).as_deref() == Some("Process states"));
    wait(&mut h, "the second sentence", |st| reading_text(st).as_deref() == Some("Most of the time it waits for the CPU, e.g. for its turn, or for something else."));
    h.state_mut().state.voice.toggle_pause();
    h.run_steps(3);
    assert!(h.query_by_label("Reading 3 of 5").is_some(), "the bar says where reading is");
    shot(&mut h, "voice-01-reading");
    h.state_mut().state.voice.toggle_pause();
    wait(&mut h, "the end", |st| st.voice.reading.is_none());
    {
        let seen = seen.lock().unwrap();
        let tts: Vec<&String> = seen.iter().filter(|s| s.starts_with("GET /tts")).collect();
        assert_eq!(tts.len(), 5, "{tts:?}");
        assert!(tts.iter().all(|s| s.contains("voice=megumin")));
        assert!(tts.iter().any(|s| s.contains("Which+state+waits+for+the+CPU") && s.contains("A%3A+Ready")), "the quiz, with its options");
        assert!(!tts.iter().any(|s| s.contains("fork")), "code isn't read");
    }

    // Dictation: what's said goes in at the caret, after a space.
    let para = h.state().state.editor.as_ref().unwrap().rows[1].block.id.clone();
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&para), CursorReq::End));
    h.run_steps(4);
    h.state_mut().state.prefs.voice.dictation_language = "en".into();
    voice::dictate_recording(&mut h.state_mut().state, vec![0.1; 16000], 16000);
    h.run_steps(3);
    assert!(h.query_by_label("Writing what you said…").is_some());
    shot(&mut h, "voice-02-writing");
    wait(&mut h, "the dictated words", |st| st.editor.as_ref().unwrap().rows[1].block.text.as_str().ends_with("a state. Dictated words from the test."));
    assert!(seen.lock().unwrap().iter().any(|s| s == "POST /stt?lang=en"));

    // Speaking into the microphone, when this computer has one.
    voice::start_dictation(&mut h.state_mut().state);
    for _ in 0..40 {
        h.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(h.query_by_label_contains("Listening…").is_some());
    shot(&mut h, "voice-03-listening");
    voice::stop_dictation(&mut h.state_mut().state);
    wait(&mut h, "the recording's end", |st| st.voice.dictation.is_none());
    let errors: Vec<String> = h.state().state.toasts.iter().map(|t| t.text.clone()).collect();
    let typed = h.state().state.editor.as_ref().unwrap().rows[1].block.text.as_str().matches("Dictated words").count();
    assert!(typed == 2 || errors.iter().any(|e| e.contains("microphone") || e.contains("Nothing was recorded")), "typed or said why not: {errors:?}");

    // Settings → Voice, and a sample of the voice.
    h.state_mut().state.navigate(Route::Settings);
    h.state_mut().state.ui.settings.section = Section::Voice;
    h.run_steps(4);
    shot(&mut h, "voice-04-settings");
    assert!(h.query_by_label_contains("Play a sample").is_some() && h.state().state.voice.server.state == Server::Up);
    voice::sample(&mut h.state_mut().state);
    wait(&mut h, "the sample", |st| st.voice.reading.is_none());
    h.state_mut().state.shutdown();
}
