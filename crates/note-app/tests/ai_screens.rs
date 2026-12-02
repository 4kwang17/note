//! Asking AI and writing suggestions, against a stand-in for the Claude and Gemini APIs
//! (no real keys, nothing leaves the computer): `cargo test -p note-app --test ai_screens -- --nocapture`.
//! Screenshots go to target/tmp/screens (NOTES_SCREENS=dir overrides).

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Key, Modifiers};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::ai::{Provider, this_month};
use note_app::app::State;
use note_app::editor::{Cmd, CursorReq, SuggestionState};
use note_core::api::{AuthResponse, Me, SignupRequest};
use note_core::doc::{NewBlock, TextTarget};
use note_core::rich::RichText;
use serde_json::{Value, json};

/// A request the stand-in got: path, headers (lower-case names) and JSON body.
#[derive(Clone, Debug)]
struct Seen {
    path: String,
    headers: Vec<(String, String)>,
    body: Value,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
    }
}

/// Answers like Claude (`/v1/messages`) or Gemini (`…:generateContent`), by what is asked.
fn stand_in() -> (String, Arc<Mutex<Vec<Seen>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
            let mut headers = Vec::new();
            loop {
                let mut h = String::new();
                reader.read_line(&mut h).unwrap();
                let h = h.trim_end();
                if h.is_empty() {
                    break;
                }
                if let Some((k, v)) = h.split_once(':') {
                    headers.push((k.trim().to_lowercase(), v.trim().to_owned()));
                }
            }
            let len: usize = headers.iter().find(|(k, _)| k == "content-length").and_then(|(_, v)| v.parse().ok()).unwrap_or(0);
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let system = body["system"].as_str().or_else(|| body.pointer("/systemInstruction/parts/0/text").and_then(Value::as_str)).unwrap_or_default().to_owned();
            let answer = if system.contains("rewrite") {
                "A short sentence."
            } else if system.contains("autocomplete") {
                " and it ends here."
            } else if system.contains("continue writing") {
                "The next paragraph, written for you."
            } else {
                "This page says **hello**.\n\n- one point\n- another"
            };
            let reply = if path.contains("generateContent") {
                json!({"candidates": [{"content": {"parts": [{"text": answer}]}, "finishReason": "STOP"}], "usageMetadata": {"promptTokenCount": 1000, "candidatesTokenCount": 100}})
            } else {
                json!({"model": body["model"], "stop_reason": "end_turn", "content": [{"type": "text", "text": answer}], "usage": {"input_tokens": 1000, "output_tokens": 100}})
            };
            log.lock().unwrap().push(Seen { path, headers, body });
            let reply = reply.to_string();
            let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len());
        }
    });
    (url, seen)
}

fn wait(h: &mut Harness<'_, NotesApp>, what: &str, cond: impl Fn(&State) -> bool) {
    let start = Instant::now();
    while !cond(&h.state().state) {
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
    }
    h.run_steps(3);
}

fn shot(h: &mut Harness<'_, NotesApp>, name: &str) {
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    h.run_steps(3);
    let path = dir.join(format!("{name}.png"));
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}

fn texts(st: &State) -> Vec<String> {
    st.editor.as_ref().unwrap().rows.iter().map(|r| r.block.text.as_str().to_owned()).collect()
}

fn ready(st: &State) -> bool {
    st.editor.as_ref().unwrap().suggestion.as_ref().is_some_and(|s| matches!(s.state, SuggestionState::Ready(_)))
}

fn last(seen: &Arc<Mutex<Vec<Seen>>>) -> Seen {
    seen.lock().unwrap().last().cloned().expect("a request")
}

fn click(h: &mut Harness<'_, NotesApp>, label: &str) {
    h.get_by_label_contains(label).click();
    h.run_steps(3);
}

#[test]
fn ask_ai_and_suggestions() {
    let (url, seen) = stand_in();
    let home = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary, before the app starts.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
        std::env::set_var("ANTHROPIC_API_KEY", "test-anthropic-key");
        std::env::set_var("ANTHROPIC_BASE_URL", &url);
        std::env::set_var("GEMINI_API_KEY", "test-gemini-key");
        std::env::set_var("GEMINI_BASE_URL", &url);
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).build_eframe(|cc| NotesApp::new(cc));
    {
        let st = &mut h.state_mut().state;
        st.prefs.local_port = 0;
        st.start_local().expect("local server");
        let api = st.net.api.clone();
        let req = SignupRequest { email: "kim@example.com".into(), password: "correct horse".into(), name: "Kim".into() };
        let auth: AuthResponse = st.net.rt.block_on(api.post("/api/auth/signup", &req)).expect("signup");
        api.set_token(Some(auth.token));
        let me: Me = st.net.rt.block_on(api.get("/api/me")).expect("me");
        st.signed_in(me);
    }
    wait(&mut h, "the first page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    let first = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.create_page(None, true);
    wait(&mut h, "a new page", |st| st.editor.as_ref().is_some_and(|e| e.synced && e.page_id != first));
    let page = h.state().state.editor.as_ref().unwrap().page_id;
    h.state_mut().state.set_title(page, "Trip notes".into());
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        let after = ed.rows.first().map(|r| r.block.id.clone());
        ed.cmds.push(Cmd::InsertAfter { after, blocks: vec![NewBlock::paragraph(RichText::plain("We fly to Osaka on Friday and the trip is long"))], focus: false });
    }
    h.state_mut().state.ui.focus_title = None;
    h.run_steps(5);
    let para = h.state().state.editor.as_ref().unwrap().rows.iter().find(|r| !r.block.text.is_empty()).unwrap().block.id.clone();

    // Ask AI: ⌘J opens the panel; the question goes with the page; the answer goes into it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::J);
    h.run_steps(3);
    assert!(h.state().state.ui.ask.open);
    shot(&mut h, "ai-1-panel");
    h.state_mut().state.ui.ask.input = "Summarise this page".into();
    h.run_steps(2);
    click(&mut h, "Send");
    wait(&mut h, "the answer", |st| st.ui.ask.chat.last().is_some_and(|e| e.answer.is_some()));
    let req = last(&seen);
    assert_eq!(req.path, "/v1/messages");
    assert_eq!(req.header("x-api-key"), Some("test-anthropic-key"));
    assert_eq!(req.header("anthropic-version"), Some("2023-06-01"));
    assert_eq!(req.header("anthropic-beta"), Some("server-side-fallback-2026-07-01"));
    assert_eq!(req.body["model"], "claude-sonnet-5-5");
    assert_eq!(req.body["fallbacks"], "default");
    let system = req.body["system"].as_str().unwrap();
    assert!(system.contains("Trip notes") && system.contains("We fly to Osaka"), "the page goes with the question: {system}");
    assert_eq!(req.body["messages"], json!([{"role": "user", "content": "Summarise this page"}]));
    shot(&mut h, "ai-2-answer");
    click(&mut h, "Add to page");
    wait(&mut h, "the answer in the page", |st| texts(st).iter().any(|t| t == "one point"));
    let usage = h.state().state.prefs.ai.month_total(&this_month());
    assert_eq!((usage.requests, usage.input_tokens, usage.output_tokens), (1, 1000, 100));
    assert!((usage.cost_usd - 0.003).abs() < 1e-9, "Sonnet: 1000 × $2/M + 100 × $10/M = {}", usage.cost_usd);
    // A follow-up carries the conversation.
    h.state_mut().state.ui.ask.input = "Shorter?".into();
    note_app::ui::ask::send(&mut h.state_mut().state);
    wait(&mut h, "the second answer", |st| st.ui.ask.chat.len() == 2 && st.ui.ask.chat[1].answer.is_some());
    assert_eq!(last(&seen).body["messages"].as_array().unwrap().len(), 3);

    // Rewrite: select text, the toolbar's ▾ beside "Edit with AI" → Make shorter, then replace
    // the selection with it.
    h.key_press_modifiers(Modifiers::COMMAND, Key::J);
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&para), CursorReq::Range(0, 29)));
    h.run_steps(6);
    h.get_all_by_label(egui_material_icons::icons::ICON_EXPAND_MORE.codepoint).last().unwrap().click();
    h.run_steps(3);
    shot(&mut h, "ai-3-rewrite-menu");
    click(&mut h, "Make shorter");
    wait(&mut h, "the rewrite", ready);
    let req = last(&seen);
    assert_eq!((req.body["model"].as_str(), req.body["output_config"]["effort"].as_str()), (Some("claude-sonnet-5-5"), Some("low")));
    assert!(req.body["messages"][0]["content"].as_str().unwrap().contains("We fly to Osaka on Friday an"));
    shot(&mut h, "ai-4-rewrite");
    click(&mut h, "Replace selection");
    wait(&mut h, "the replaced text", |st| texts(st).iter().any(|t| t == "A short sentence. the trip is long"));

    // Or as typed in the toolbar's "Edit with AI" field, with Enter.
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&para), CursorReq::Range(0, 17)));
    h.run_steps(6);
    h.ctx.memory_mut(|m| m.request_focus(egui::Id::unique(("toolbar-ai", page))));
    h.run_steps(2);
    for c in "Make it formal".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    assert!(h.state().state.editor.as_ref().unwrap().caret.is_some(), "the toolbar stays while its field is typed in");
    shot(&mut h, "ai-4b-edit-with-ai");
    h.key_press(Key::Enter);
    wait(&mut h, "the rewrite as asked", ready);
    let asked = last(&seen).body["messages"][0]["content"].as_str().unwrap().to_owned();
    assert!(asked.starts_with("Make it formal") && asked.contains("A short sentence."), "{asked}");
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().state.editor.as_ref().unwrap().suggestion.is_none());

    // Autocomplete is off until turned on; then ⌃Space suggests and Tab takes it.
    let end = h.state().state.editor.as_ref().unwrap().row(&para).unwrap().block.text.char_len();
    h.state_mut().state.editor.as_mut().unwrap().pending_focus = Some((TextTarget::block(&para), CursorReq::At(end)));
    h.run_steps(4);
    h.key_press_modifiers(Modifiers::CTRL, Key::Space);
    h.run_steps(3);
    assert!(h.state().state.editor.as_ref().unwrap().suggestion.is_none(), "autocomplete is off by default");
    h.state_mut().state.prefs.ai.autocomplete = true;
    h.run_steps(3);
    shot(&mut h, "ai-5-autocomplete-button");
    h.key_press_modifiers(Modifiers::CTRL, Key::Space);
    wait(&mut h, "the completion", ready);
    let req = last(&seen);
    assert_eq!(req.body["model"], "claude-haiku-5-5", "the cheap model");
    assert_eq!(req.body["thinking"], json!({"type": "disabled"}));
    assert!(req.body.get("fallbacks").is_none());
    assert!(req.body["messages"][0]["content"].as_str().unwrap().ends_with("the trip is long<caret/>"));
    shot(&mut h, "ai-6-autocomplete");
    h.key_press(Key::Tab);
    wait(&mut h, "the completion in the text", |st| texts(st).iter().any(|t| t.ends_with("the trip is long and it ends here.")));

    // Continue writing, from the `/` menu once turned on.
    h.state_mut().state.prefs.ai.continue_writing = true;
    {
        let ed = h.state_mut().state.editor.as_mut().unwrap();
        ed.cmds.push(Cmd::InsertAfter { after: Some(para.clone()), blocks: vec![NewBlock::paragraph(RichText::plain(""))], focus: true });
    }
    h.run_steps(4);
    for c in "/continue".chars() {
        h.event(egui::Event::Text(c.to_string()));
        h.step();
    }
    h.run_steps(3);
    shot(&mut h, "ai-7-slash");
    h.key_press(Key::Enter);
    wait(&mut h, "the next paragraph", ready);
    assert_eq!(last(&seen).body["model"], "claude-haiku-5-5");
    assert!(last(&seen).body["messages"][0]["content"].as_str().unwrap().contains("and it ends here."), "the page so far");
    shot(&mut h, "ai-8-continue");
    click(&mut h, "Insert");
    wait(&mut h, "the paragraph in the page", |st| texts(st).iter().any(|t| t == "The next paragraph, written for you."));
    assert!(!texts(&h.state().state).iter().any(|t| t.contains("/continue")), "the command is gone");

    // Gemini, when chosen in Settings.
    h.state_mut().state.prefs.ai.provider = Provider::Gemini;
    h.state_mut().state.ui.ask.input = "And with Gemini?".into();
    note_app::ui::ask::send(&mut h.state_mut().state);
    wait(&mut h, "Gemini's answer", |st| st.ui.ask.chat.last().is_some_and(|e| e.answer.is_some()));
    let req = last(&seen);
    assert_eq!(req.path, "/v1beta/models/gemini-4-argon:generateContent");
    assert_eq!(req.header("x-goog-api-key"), Some("test-gemini-key"));
    assert!(req.body.pointer("/systemInstruction/parts/0/text").and_then(Value::as_str).unwrap().contains("Trip notes"));
    assert_eq!(req.body["contents"].as_array().unwrap().last().unwrap()["role"], "user");
    assert!(matches!(h.state().state.ui.ask.chat.last().unwrap().answer, Some(Ok(_))));
    let usage = h.state().state.prefs.ai.usage[&this_month()].get("gemini-4-argon").cloned().unwrap();
    assert_eq!(usage.requests, 1);

    // The AI settings, with the meter.
    h.state_mut().state.ui.settings.section = note_app::ui::settings::Section::Ai;
    h.state_mut().state.navigate(note_app::app::Route::Settings);
    h.set_size(egui::vec2(1280.0, 1460.0));
    h.run_steps(4);
    shot(&mut h, "ai-9-settings");
    assert!(!format!("{:?}", h.state().state.ai_keys).contains("test-anthropic-key"), "keys are never shown");
    h.state_mut().state.shutdown();
}
