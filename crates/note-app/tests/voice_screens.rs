//! Reading a page aloud and dictation, against a stand-in for Notes' voice program (talked to
//! over pipes, as `voice/server.py --pipe` is): its voices, speech for each sentence, and text
//! for what's said. Saves screenshots: `cargo test -p note-app --test voice_screens -- --nocapture`
//! (`NOTES_SCREENS` picks the folder).

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::CursorReq;
use note_app::ui::settings::Section;
use note_app::voice::{self, Engine, Server};
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT, TextTarget};
use note_core::rich::RichText;
use serde_json::{Value, json};

/// What the stand-in was asked, request by request.
type Seen = Arc<Mutex<Vec<Value>>>;

/// A short tone, as the program's speech.
fn tone() -> Vec<u8> {
    let samples: Vec<f32> = (0..2205).map(|i| (i as f32 * 0.06).sin() * 0.05).collect();
    voice::wav(&samples, 22050)
}

/// The voice program's protocol on two pipes, answered by a thread. Its voices can speak once
/// `ready` is set (the real one loads them for ~45 s after it starts).
fn stand_in(ready: Arc<AtomicBool>) -> (Arc<Engine>, Seen) {
    let (requests, to_program) = std::io::pipe().unwrap();
    let (from_program, replies) = std::io::pipe().unwrap();
    let seen: Seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    let replies = Arc::new(Mutex::new(replies));
    std::thread::spawn(move || {
        for line in BufReader::new(requests).lines() {
            let Ok(req) = serde_json::from_str::<Value>(&line.unwrap()) else { continue };
            log.lock().unwrap().push(req.clone());
            let replies = replies.clone();
            let ready = ready.load(Ordering::SeqCst);
            // Each on its own thread, as the program does.
            std::thread::spawn(move || {
                let mut reply = match req["op"].as_str() {
                    Some("voices") => json!({"voices": [{"id":"arona","label":"Arona","group":"Blue Archive"},{"id":"megumin","label":"Megumin","group":"KonoSuba"}], "ready": ready}),
                    Some("tts") => json!({"audio": base64::engine::general_purpose::STANDARD.encode(tone())}),
                    Some("stt") if req.get("audio").is_some() => {
                        let wav = base64::engine::general_purpose::STANDARD.decode(req["audio"].as_str().unwrap()).unwrap();
                        assert!(wav.starts_with(b"RIFF"), "a WAV recording");
                        std::thread::sleep(Duration::from_millis(1200));
                        json!({"text": " Dictated words from the test. "})
                    }
                    Some("stt") => json!({"ready": true}),
                    _ => json!({"error": "unknown op"}),
                };
                reply["id"] = req["id"].clone();
                let mut out = replies.lock().unwrap();
                writeln!(out, "{reply}").unwrap();
            });
        }
    });
    (Engine::new(Box::new(to_program), Box::new(BufReader::new(from_program)), None), seen)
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
    let ready = Arc::new(AtomicBool::new(false));
    let (engine, seen) = stand_in(ready.clone());
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary, before the app starts.
    unsafe { std::env::set_var("NOTES_HOME", home.path()) };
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

    // Notes starts the voices as it opens, only when they're set up: here they aren't, and
    // nothing is said about it until something is read.
    let no_voices = tempfile::tempdir().unwrap();
    // SAFETY: nothing else reads the environment at this point.
    unsafe { std::env::set_var("NOTES_VOICE_DIR", no_voices.path()) };
    voice::Voice::warm_up(&mut h.state_mut().state);
    assert_eq!(h.state().state.voice.server.state, Server::Unknown);
    unsafe { std::env::remove_var("NOTES_VOICE_DIR") };

    // The program's voices: known at once, but still starting until it says they have loaded.
    // Reading waits for them (there's no other voice), and says so.
    h.state_mut().state.voice.attach(engine);
    voice::Voice::check(&mut h.state_mut().state, false);
    wait(&mut h, "the voice list", |st| st.voice.voices.len() == 2);
    assert!(matches!(h.state().state.voice.server.state, Server::Starting(_)), "known, but not ready to speak");
    voice::read_page(&mut h.state_mut().state);
    h.run_steps(4);
    assert!(h.query_by_label_contains("Arona is starting").is_some(), "the bar says the voice is starting");
    assert!(seen.lock().unwrap().iter().all(|r| r["op"] != "tts"), "nothing is fetched before the voices can speak");
    shot(&mut h, "voice-00-starting");
    h.state_mut().state.voice.stop_reading();
    ready.store(true, Ordering::SeqCst);
    wait(&mut h, "the voices", |st| st.voice.server.state == Server::Up);
    assert_eq!(h.state().state.voice.voices.len(), 2);
    h.state_mut().state.prefs.voice.voice = "megumin".into();
    h.state_mut().state.prefs.voice.speed = 1.0;

    // Read aloud: sentence by sentence, the one being read shaded; code is skipped, a quiz
    // reads its question and options.
    voice::read_page(&mut h.state_mut().state);
    wait(&mut h, "the first sentence", |st| reading_text(st).as_deref() == Some("Process states"));
    wait(&mut h, "the second sentence", |st| reading_text(st).as_deref() == Some("Most of the time it waits for the CPU, e.g. for its turn, or for something else."));
    h.state_mut().state.voice.toggle_pause();
    h.run_steps(3);
    assert!(h.query_by_label("Reading 3 of 5").is_some(), "the bar says where reading is");
    shot(&mut h, "voice-01-reading");
    let before = seen.lock().unwrap().iter().filter(|r| r["op"] == "tts").count();
    {
        let seen = seen.lock().unwrap();
        assert!(seen.iter().filter(|r| r["op"] == "tts").all(|r| r["voice"] == "megumin" && r["speed"] == 1.0 && (r["accent"].as_f64().unwrap() - 0.45).abs() < 1e-6), "the voices' own accent");
    }

    // While reading, the bar changes the voice and the speed: what's next is read with them.
    h.get(egui_kittest::kittest::by().role(egui::accesskit::Role::Button).label_contains("Megumin")).click();
    h.run_steps(3);
    shot(&mut h, "voice-01b-voice-menu");
    h.get_by_label("Arona").click();
    h.run_steps(3);
    h.get_by_label("1×").click();
    h.run_steps(3);
    h.get_by_label("1.5×").click();
    h.run_steps(3);
    assert_eq!((h.state().state.prefs.voice.voice.as_str(), h.state().state.prefs.voice.speed), ("arona", 1.5));
    // The speed chip also holds the accent slider; an American accent is fetched from then on.
    h.get_by_label("1.5×").click();
    h.run_steps(3);
    assert!(h.query_by_label("Slight Japanese").is_some(), "the accent, named");
    shot(&mut h, "voice-01c-speed-accent");
    h.key_press(egui::Key::Escape);
    h.run_steps(2);
    h.state_mut().state.prefs.voice.accent = 0.0;
    h.run_steps(2);
    assert!(h.query(egui_kittest::kittest::by().role(egui::accesskit::Role::Button).label_contains("Arona")).is_some() && h.query_by_label("1.5×").is_some(), "the bar shows them");
    h.state_mut().state.voice.toggle_pause();
    wait(&mut h, "the end", |st| st.voice.reading.is_none());
    {
        let seen = seen.lock().unwrap();
        let tts: Vec<&Value> = seen.iter().filter(|r| r["op"] == "tts").collect();
        // Each change fetches what's still to come again: the voice first, then the speed.
        assert!(tts[before..].iter().all(|r| r["voice"] == "arona"), "{tts:?}");
        assert!(tts[tts.len() - 2..].iter().all(|r| r["speed"] == 1.5 && r["accent"] == 0.0), "{tts:?}");
        assert!(tts.iter().any(|r| r["text"].as_str().unwrap_or_default().starts_with("The OS keeps track")), "the rest was read");
        let text = |r: &Value| r["text"].as_str().unwrap_or_default().to_owned();
        assert!(tts.iter().any(|r| text(r).contains("Which state waits for the CPU") && text(r).contains("A: Ready")), "the quiz, with its options");
        assert!(!tts.iter().any(|r| text(r).contains("fork")), "code isn't read");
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
    assert!(seen.lock().unwrap().iter().any(|r| r["op"] == "stt" && r["lang"] == "en" && r.get("audio").is_some()));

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
