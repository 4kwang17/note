//! Reading a page aloud and dictation, against a stand-in for Notes' voice program (talked to
//! over pipes, as `voice/server.py --pipe` is): its voices, speech for each sentence, and text
//! for what's said. Saves screenshots: `cargo test -p note-app --test voice_screens -- --nocapture`
//! (`NOTES_SCREENS` picks the folder).

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::editor::CursorReq;
use note_app::ui::settings::Section;
use note_app::voice::{self, Engine, Server};
use note_core::doc::{BlockProps, BlockType, NewBlock, Placement, ROOT, TextTarget};
use note_core::rich::RichText;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

/// What the stand-in was asked, request by request.
type Seen = Arc<Mutex<Vec<Value>>>;

/// A distinct short tone for each text, so WAVs from different runs can be told apart.
fn tone(text: &str) -> Vec<u8> {
    let hz = 200 + text.bytes().fold(0u32, |h, b| (31 * h + u32::from(b)) % 1009);
    let samples: Vec<f32> = (0..2205).map(|i| (i as f32 * hz as f32 * std::f32::consts::TAU / 22050.0).sin() * 0.05).collect();
    voice::wav(&samples, 22050)
}

/// The voice program's protocol on two pipes, answered by a thread. Its voices can speak once
/// `ready` is set (the real one loads them for ~45 s after it starts).
fn stand_in(ready: Arc<AtomicBool>, missing_qwen: Arc<AtomicBool>, hold_qwen: Arc<(Mutex<bool>, Condvar)>) -> (Arc<Engine>, Seen) {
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
            let missing = missing_qwen.load(Ordering::SeqCst);
            let hold = hold_qwen.clone();
            // Each on its own thread, as the program does.
            std::thread::spawn(move || {
                if req["op"] == "tts" && matches!(req["lang"].as_str(), Some("ja" | "ko" | "zh")) {
                    drop(hold.1.wait_while(hold.0.lock().unwrap(), |held| *held).unwrap());
                }
                let mut reply = match req["op"].as_str() {
                    Some("voices") => json!({"voices": [{"id":"arona","label":"Arona","group":"Blue Archive"},{"id":"megumin","label":"Megumin","group":"KonoSuba"}], "ready": ready}),
                    Some("tts") if missing && matches!(req["lang"].as_str(), Some("ja" | "ko" | "zh")) => json!({"error": "Follow the Qwen3-TTS setup in voice/README.md."}),
                    Some("tts") => json!({"audio": base64::engine::general_purpose::STANDARD.encode(tone(req["text"].as_str().unwrap()))}),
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
}

fn reading_text(st: &State) -> Option<String> {
    let ed = st.editor.as_ref()?;
    let (block, range) = ed.reading.clone()?;
    // The title is read with no block.
    if block.is_empty() {
        return Some(st.pages[&ed.page_id].title.chars().take(range?.end).collect());
    }
    let row = ed.rows.iter().find(|r| r.block.id == block)?;
    Some(match range {
        Some(r) => row.block.text.slice(r).as_str().to_owned(),
        None => row.block.text.as_str().lines().next().unwrap_or_default().to_owned(),
    })
}

/// Record the highlighted text only after the corresponding WAV has reached the player.
fn play_to_end(h: &mut Harness<'_, NotesApp>) -> Vec<String> {
    let mut played = Vec::new();
    let mut last = None;
    let start = Instant::now();
    while h.state().state.voice.reading.is_some() {
        h.step();
        let st = &h.state().state;
        if let Some(r) = &st.voice.reading && !st.voice.waiting() && !r.paused && last != Some(r.at) {
            played.push(reading_text(st).expect("playing a block"));
            last = Some(r.at);
        }
        assert!(start.elapsed() < Duration::from_secs(30), "playback stalled: {played:?}");
        std::thread::sleep(Duration::from_millis(10));
    }
    played
}

const PARAGRAPH: &str = "A process does not simply run from start to finish. Most of the time it waits for the CPU, e.g. for its turn, or for something else. The OS keeps track of this by giving every process a state.";

fn set_blocks(st: &mut State, blocks: &[NewBlock]) {
    let ed = st.editor.as_mut().unwrap();
    let doc = ed.session.blocks.clone();
    let mut txn = ed.session.txn();
    for (id, _) in doc.children_of(&txn, ROOT) {
        doc.remove(&mut txn, &id);
    }
    doc.insert_many(&mut txn, blocks, &Placement::End(ROOT.into()));
    drop(txn);
    ed.mark_dirty();
    ed.flush(&st.net);
}

#[test]
fn reading_aloud_and_dictation() {
    let ready = Arc::new(AtomicBool::new(false));
    let missing_qwen = Arc::new(AtomicBool::new(false));
    let hold_qwen = Arc::new((Mutex::new(false), Condvar::new()));
    let (engine, seen) = stand_in(ready.clone(), missing_qwen.clone(), hold_qwen.clone());
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary, before the app starts.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1200.0, 760.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(docs.path().join("Study")).expect("vault");
    wait(&mut h, "the page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    // Untitled, so reading from the top starts in the body (the title is read further down).
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(page, String::new());
    set_blocks(&mut h.state_mut().state, &[
        NewBlock::new(BlockType::Heading).with_props(BlockProps::heading(2)).with_text(RichText::plain("Process states")),
        NewBlock::paragraph(RichText::plain(PARAGRAPH)),
        NewBlock::new(BlockType::Code).with_text(RichText::plain("fork();")),
        NewBlock::new(BlockType::Quiz).with_text(RichText::plain("[mcq]\nWhich state waits for the CPU?\n\n- [x] Ready\n- [ ] Waiting\n\nExplanation: Ready processes need only the CPU.")),
    ]);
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
    h.state_mut().state.voice.attach(engine.clone());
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
    assert!(h.query_by_label("Reading 3 of 7").is_some(), "the bar says where reading is");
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
        let changed = tts[before..].iter().position(|r| r["voice"] == "arona").expect("fetched the new voice");
        assert!(tts[before + changed..].iter().all(|r| r["voice"] == "arona"), "{tts:?}");
        assert!(tts[tts.len() - 2..].iter().all(|r| r["speed"] == 1.5 && r["accent"] == 0.0), "{tts:?}");
        assert!(tts.iter().any(|r| r["text"].as_str().unwrap_or_default().starts_with("The OS keeps track")), "the rest was read");
        let text = |r: &Value| r["text"].as_str().unwrap_or_default().to_owned();
        assert!(tts.iter().any(|r| text(r).contains("Which state waits for the CPU")) && tts.iter().any(|r| text(r).ends_with(": Ready.")) && tts.iter().any(|r| text(r).ends_with(": Waiting.")), "the quiz, with its options");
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

    // The Korean glosses play beside their English headwords, even though synthesis groups engines.
    let pairs = [("Stringent", "엄격한"), ("Spurious", "허위의"), ("Interdisciplinary", "다학문적인, 융합학문"), ("prune", "불필요한 가지를 치다")];
    let blocks = pairs.map(|(en, ko)| NewBlock::new(BlockType::Bullet).with_text(RichText::plain(&format!("{en} {ko}"))));
    set_blocks(&mut h.state_mut().state, &blocks);
    h.run_steps(4);
    h.state_mut().state.prefs.voice.voice = "megumin".into();
    h.state_mut().state.editor.as_mut().unwrap().caret = None;
    seen.lock().unwrap().clear();
    let tts = || seen.lock().unwrap().iter().filter(|r| r["op"] == "tts").cloned().collect::<Vec<_>>();
    let texts = || tts().iter().map(|r| r["text"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
    let spoken: Vec<_> = pairs.into_iter().flat_map(|(en, ko)| [en, ko]).collect();
    *hold_qwen.0.lock().unwrap() = true;
    voice::read_page(&mut h.state_mut().state);
    let mut played = Vec::new();
    let start = Instant::now();
    while h.state().state.voice.reading.is_some() {
        h.step();
        let st = &h.state().state;
        if st.voice.is_reading(st.editor.as_ref().unwrap().page_id) && !st.voice.waiting() {
            let text = reading_text(st).unwrap();
            if played.last() != Some(&text) { played.push(text); }
        }
        if h.query_by_label("Preparing audio · 4 of 8").is_some() && !played.is_empty() && *hold_qwen.0.lock().unwrap() {
            shot(&mut h, "voice-07-mixed-reading");
            *hold_qwen.0.lock().unwrap() = false;
            hold_qwen.1.notify_all();
        }
        assert!(start.elapsed() < Duration::from_secs(30), "mixed reading stalled: {played:?}, {:?}", texts());
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(played, spoken);
    assert_eq!(texts(), pairs.iter().map(|p| p.0).chain(pairs.iter().map(|p| p.1)).collect::<Vec<_>>());
    for (k, req) in tts().iter().enumerate() {
        assert_eq!(req["lang"], if k < 4 { "en" } else { "ko" });
        assert_eq!(req.get("accent"), (k < 4).then_some(&json!(0.0)));
        assert_eq!(req["voice"], "megumin");
        let fields = json!(["1", "megumin", req["lang"], format!("{:.2}", req["speed"].as_f64().unwrap()), if k < 4 { "0.00" } else { "" }, req["text"]]);
        let hash: String = Sha256::digest(serde_json::to_vec(&fields).unwrap()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(std::fs::read(home.path().join("voice-cache").join(format!("{hash}.wav"))).unwrap(), tone(req["text"].as_str().unwrap()));
    }
    seen.lock().unwrap().clear();
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), spoken);
    assert!(tts().is_empty());
    // A fresh Voice has no in-memory audio, program, or list of available voices.
    h.state_mut().state.voice = voice::Voice::default();
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), spoken);
    assert_eq!(h.state().state.voice.server.state, Server::Unknown);
    assert!(seen.lock().unwrap().is_empty());
    h.state_mut().state.voice.attach(engine);
    voice::Voice::check(&mut h.state_mut().state, false);
    wait(&mut h, "reattached voices", |st| st.voice.server.state == Server::Up);

    // Settings changed during playback: the current block's unsaid text is split again.
    voice::read_page(&mut h.state_mut().state);
    wait(&mut h, "the Korean gloss", |st| reading_text(st).as_deref() == Some("엄격한"));
    h.state_mut().state.prefs.voice.reading_language = "ko".into();
    wait(&mut h, "the forced reading", |st| st.voice.reading.is_none());
    assert_eq!(texts(), pairs.map(|(en, ko)| format!("{en} {ko}")));
    assert!(tts().iter().all(|r| r["lang"] == "ko" && r.get("accent").is_none()));
    h.state_mut().state.prefs.voice.reading_language.clear();
    seen.lock().unwrap().clear();
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), spoken);
    assert!(tts().is_empty());

    // Only the glosses are new. A paused reading fills its three-run window, even though the page uses both engines.
    let glosses = ["첫 번째 뜻", "두 번째 뜻", "세 번째 뜻", "네 번째 뜻"];
    let partial: Vec<_> = pairs.iter().zip(glosses).map(|((en, _), ko)| NewBlock::paragraph(RichText::plain(&format!("{en} {ko}")))).collect();
    set_blocks(&mut h.state_mut().state, &partial);
    h.run_steps(4);
    let saved_files = || home.path().join("voice-cache").read_dir().unwrap().filter_map(Result::ok).filter(|f| f.path().extension().is_some_and(|s| s == "wav")).count();
    let before = saved_files();
    voice::read_page(&mut h.state_mut().state);
    h.state_mut().state.voice.toggle_pause();
    wait(&mut h, "the first new gloss", |_| saved_files() > before);
    h.run_steps(6);
    assert_eq!(texts(), [glosses[0]]);
    h.state_mut().state.voice.toggle_pause();
    assert_eq!(play_to_end(&mut h), pairs.iter().zip(glosses).flat_map(|((en, _), ko)| [*en, ko]).collect::<Vec<_>>());
    assert_eq!(texts(), glosses);
    seen.lock().unwrap().clear();

    // Qwen first at the reading position. Each Qwen failure is skipped and setup is reported once.
    let mixed = ["図書館は九時に開きます。", "Good morning.", "안녕하세요."];
    set_blocks(&mut h.state_mut().state, &mixed.map(|s| NewBlock::paragraph(RichText::plain(s))));
    h.run_steps(4);
    missing_qwen.store(true, Ordering::SeqCst);
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), [mixed[1]]);
    assert_eq!(texts(), [mixed[0], mixed[2], mixed[1]]);
    assert_eq!(tts().iter().map(|r| r["lang"].as_str().unwrap()).collect::<Vec<_>>(), ["ja", "ko", "en"]);
    assert_eq!(h.state().state.toasts.iter().filter(|t| t.text.contains("voice/README.md")).count(), 1);
    missing_qwen.store(false, Ordering::SeqCst);

    // Prepare from the menu with the caret in a later block. Completed work survives Cancel.
    h.state_mut().state.prefs.voice.speed = 0.75;
    let later = h.state().state.editor.as_ref().unwrap().rows[2].block.id.clone();
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&later), CursorReq::End));
    h.run_steps(4);
    h.get_by_label("Read aloud options").click();
    h.run_steps(3);
    shot(&mut h, "voice-05-prepare-menu");
    seen.lock().unwrap().clear();
    *hold_qwen.0.lock().unwrap() = true;
    h.get_by_label(&format!("{}  Prepare audio", egui_material_icons::icons::ICON_QUEUE_MUSIC.codepoint)).click();
    wait(&mut h, "Japanese after English", |st| st.voice.preparing() == Some((1, 3)) && tts().len() == 2);
    assert_eq!(texts(), [mixed[1], mixed[0]]);
    assert!(h.query_by_label("Preparing audio · 1 of 3").is_some());
    shot(&mut h, "voice-06-preparing");
    h.get_by_label("Cancel").click();
    h.run_steps(3);
    let dir = home.path().join("voice-cache");
    let before = saved_files();
    *hold_qwen.0.lock().unwrap() = false;
    hold_qwen.1.notify_all();
    wait(&mut h, "the last in-flight WAV", |_| saved_files() == before + 1);
    assert!(h.state().state.voice.reading.is_none());
    assert_eq!(tts().len(), 2);
    voice::prepare_page(&mut h.state_mut().state);
    wait(&mut h, "the rest of the page", |st| st.voice.reading.is_none());
    assert_eq!(texts(), [mixed[1], mixed[0], mixed[2]]);
    seen.lock().unwrap().clear();
    h.state_mut().state.editor.as_mut().unwrap().caret = Some((TextTarget::block(&later), 0, 0));
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), [mixed[2]]);
    h.state_mut().state.editor.as_mut().unwrap().caret = None;
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), mixed);
    assert!(tts().is_empty());

    // From the top (no caret), the title is read first.
    set_blocks(&mut h.state_mut().state, &[NewBlock::paragraph(RichText::plain("Good evening.")), NewBlock::paragraph(RichText::plain(mixed[0]))]);
    h.state_mut().state.set_title(page, "Library hours".into());
    h.run_steps(4);
    voice::read_page(&mut h.state_mut().state);
    h.state_mut().state.voice.toggle_pause();
    h.run_steps(3);
    shot(&mut h, "voice-09-title-reading");
    h.state_mut().state.voice.toggle_pause();
    assert_eq!(play_to_end(&mut h), ["Library hours", "Good evening.", mixed[0]]);
    assert_eq!(texts(), ["Library hours.", "Good evening."]);
    h.state_mut().state.set_title(page, String::new());

    seen.lock().unwrap().clear();
    set_blocks(&mut h.state_mut().state, &[NewBlock::paragraph(RichText::plain("图书馆九点开门。"))]);
    h.run_steps(4);
    voice::read_page(&mut h.state_mut().state);
    assert_eq!(play_to_end(&mut h), ["图书馆九点开门。"]);
    assert_eq!(tts()[0]["lang"], "zh");
    assert!(tts()[0].get("accent").is_none());

    // The same run highlights inside a rendered quiz card.
    let quiz = NewBlock::new(BlockType::Quiz).with_text(RichText::plain("[mcq]\nTranslate 엄격한.\n\n- [x] Strict\n- [ ] Loose"));
    set_blocks(&mut h.state_mut().state, &[quiz]);
    h.run_steps(4);
    *hold_qwen.0.lock().unwrap() = true;
    voice::read_page(&mut h.state_mut().state);
    wait(&mut h, "the highlighted Korean part of the question", |st| st.voice.reading.as_ref().is_some_and(|r| r.items.get(r.at).is_some_and(|u| u.text == "엄격한.")) && st.voice.waiting());
    shot(&mut h, "voice-08-quiz-reading");
    *hold_qwen.0.lock().unwrap() = false;
    hold_qwen.1.notify_all();
    wait(&mut h, "the rest of the quiz", |st| st.voice.reading.is_none());

    h.state_mut().state.navigate(Route::Settings);
    h.state_mut().state.ui.settings.section = Section::Voice;
    wait(&mut h, "the saved audio size", |st| st.voice.saved_size.is_some_and(|n| n > 0));
    h.run_steps(3);
    let bytes = h.state().state.voice.saved_size.unwrap();
    assert!(h.query_by_label(&format!("Saved audio · {}", note_app::reader::size_label(bytes))).is_some());
    shot(&mut h, "voice-04-settings");
    h.get_by_label("Clear").click();
    wait(&mut h, "an empty cache", |st| st.voice.saved_size == Some(0) && saved_files() == 0);
    assert!(h.query_by_label("Saved audio · 0 bytes").is_some());
    assert_eq!(dir.read_dir().unwrap().count(), 0);
    voice::sample(&mut h.state_mut().state);
    wait(&mut h, "the sample", |st| st.voice.reading.is_none());
    h.get_all_by_role(egui::accesskit::Role::ComboBox).find(|n| n.accesskit_node().value().as_deref() == Some("Automatic")).expect("reading language").click();
    h.run_steps(3);
    shot(&mut h, "voice-04b-reading-language");
    h.get_by_label("Korean").click();
    h.run_steps(3);
    assert_eq!(h.state().state.prefs.voice.reading_language, "ko");
    h.state_mut().state.shutdown();
}
