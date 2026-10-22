//! Reading pages aloud and dictation, with Notes' voice server (`voice/server.py` in the Notes
//! folder, [`crate::open_with::voice_dir`]; websites in `WEBPAGE/` such as the study site use
//! it too): its character voices read the page sentence by sentence, and Whisper there turns
//! speech into text. Notes starts the server when nothing answers on its port and stops it
//! when Notes quits. Without it, pages are read by the computer's own voice; dictation needs it.
//!
//! Speech is fetched two sentences ahead and played with rodio; the editor highlights the
//! sentence being read ([`crate::editor::PageEditor::reading`]).

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use note_core::api::Id;
use note_core::doc::{BlockType, TextTarget};
use note_core::rich::RichText;
use serde::Deserialize;

use crate::app::State;

/// Where the voice server answers.
pub fn server_url() -> String {
    std::env::var("NOTES_VOICE_URL").unwrap_or_else(|_| "http://127.0.0.1:8765".into())
}

/// The voice id for the computer's own voice.
pub const SYSTEM_VOICE: &str = "system";

/// Reading and dictation settings, kept on this computer.
#[derive(Clone, Debug, PartialEq, serde::Serialize, Deserialize)]
#[serde(default)]
pub struct VoicePrefs {
    /// A voice of the server ([`VoiceInfo::id`]) or [`SYSTEM_VOICE`].
    pub voice: String,
    /// 1 is normal.
    pub speed: f32,
    /// What dictation listens for (`en`, `ko`…); `""` works it out.
    pub dictation_language: String,
}

impl Default for VoicePrefs {
    fn default() -> Self {
        VoicePrefs { voice: "arona".into(), speed: 1.0, dictation_language: String::new() }
    }
}

/// A voice the server offers.
#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct VoiceInfo {
    pub id: String,
    pub label: String,
    pub group: String,
}

/// The voice server, as last seen.
#[derive(Clone, Debug, PartialEq)]
pub enum Server {
    Unknown,
    /// Started by Notes, loading its models.
    Starting(Instant),
    Up,
    /// Not answering, and couldn't be started: why.
    Missing(String),
}

/// One thing to say: a sentence of a block (`range` in its text), or a whole block.
#[derive(Clone, Debug, PartialEq)]
pub struct Utterance {
    pub block: String,
    pub range: Option<Range<usize>>,
    pub text: String,
}

/// A page being read (or, without one, a sample of a voice).
pub struct Reading {
    pub page: Option<Id>,
    pub items: Vec<Utterance>,
    /// The one playing (or next to play).
    pub at: usize,
    pub paused: bool,
    /// Whether `at` was handed to the player.
    started: bool,
    audio: HashMap<usize, Vec<u8>>,
    asked: HashSet<usize>,
    /// The voice and speed the speech was made with.
    voice: String,
    speed: f32,
    player: rodio::Player,
}

/// A recording for dictation.
pub struct Dictation {
    pub started: Instant,
    /// Where the text goes: the caret when recording started.
    pub target: Option<(TextTarget, usize)>,
    pub page: Id,
    on: Arc<AtomicBool>,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: Arc<AtomicU32>,
    /// Loudness of the last moment, 0–1000, for the meter.
    level: Arc<AtomicU32>,
    thread: Option<std::thread::JoinHandle<Result<(), String>>>,
    /// Stopped and waiting for the text.
    pub transcribing: bool,
}

impl Dictation {
    pub fn level(&self) -> f32 {
        self.level.load(Ordering::Relaxed) as f32 / 1000.0
    }
}

#[derive(Default)]
pub struct Voice {
    pub server: ServerSlot,
    pub voices: Vec<VoiceInfo>,
    pub reading: Option<Reading>,
    pub dictation: Option<Dictation>,
    /// The audio output, opened on first use (dropping it ends the sound).
    sink: Option<rodio::MixerDeviceSink>,
    client: reqwest::Client,
}

/// The server's state and, when Notes started it, its process.
pub struct ServerSlot {
    pub state: Server,
    child: Option<Child>,
    /// A question to it is on its way.
    checking: bool,
    checked: Option<Instant>,
}

impl Default for ServerSlot {
    fn default() -> Self {
        ServerSlot { state: Server::Unknown, child: None, checking: false, checked: None }
    }
}

impl Drop for ServerSlot {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

// ---------------------------------------------------------------------------
// Sentences
// ---------------------------------------------------------------------------

/// Where sentences end in `text`: char ranges, each without its leading spaces. Long
/// sentences are cut at a comma or a space so no piece is much over `max` chars.
pub fn sentences(text: &str, max: usize) -> Vec<Range<usize>> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let push = |out: &mut Vec<Range<usize>>, a: usize, b: usize| {
        let a = (a..b).find(|&k| !chars[k].is_whitespace()).unwrap_or(b);
        let b = (a..b).rev().find(|&k| !chars[k].is_whitespace()).map_or(a, |k| k + 1);
        if b > a {
            out.push(a..b);
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let end_mark = matches!(c, '.' | '!' | '?' | '…' | '。' | '！' | '？') || c == '\n';
        let next_blank = chars.get(i + 1).is_none_or(|n| n.is_whitespace() || matches!(n, '"' | '\'' | ')' | '”' | '’'));
        // "3.5" and "e.g. for" aren't ends: a full stop ends a sentence when a space follows
        // it and the next word doesn't start in lower case.
        let next_word = chars[i + 1..].iter().find(|n| !n.is_whitespace());
        let abbreviation = c == '.' && next_word.is_some_and(|n| n.is_lowercase());
        if end_mark && !abbreviation && (next_blank ||matches!(c, '。' | '！' | '？' | '\n')) {
            let mut j = i + 1;
            while j < chars.len() && matches!(chars[j], '"' | '\'' | ')' | '”' | '’') {
                j += 1;
            }
            push(&mut out, start, j);
            start = j;
            i = j;
            continue;
        }
        if i - start >= max {
            // Cut at the last comma, else the last space.
            let cut = (start..i).rev().find(|&k| matches!(chars[k], ',' | ';' | ':')).map(|k| k + 1).or_else(|| (start..i).rev().find(|&k| chars[k] == ' '));
            if let Some(k) = cut.filter(|&k| k > start + max / 3) {
                push(&mut out, start, k);
                start = k;
            }
        }
        i += 1;
    }
    push(&mut out, start, chars.len());
    out
}

/// Text as it should be said: inline equations as readable symbols.
fn spoken(rich: &RichText) -> String {
    rich.segments().map(|s| if s.marks.math { note_core::math::latex_to_unicode(s.text) } else { s.text.to_owned() }).collect()
}

/// What reading a page says, from the block `from` (or the top): each sentence of its text
/// blocks; a quiz block's question and options. Code, equations, pictures and files are
/// skipped.
pub fn utterances(rows: &[crate::editor::Row], from: Option<&str>) -> Vec<Utterance> {
    let start = from.and_then(|id| rows.iter().position(|r| r.block.id == id)).unwrap_or(0);
    let mut out = Vec::new();
    for r in &rows[start..] {
        let b = &r.block;
        match b.kind {
            BlockType::Code | BlockType::Equation | BlockType::Divider | BlockType::Image | BlockType::File | BlockType::Subpage | BlockType::Table => {}
            BlockType::Quiz => {
                let Ok(q) = note_core::quiz::parse(b.text.as_str()) else { continue };
                let plain = |md: &str| note_core::doc::parse::markdown_to_blocks(md).iter().map(|b| spoken(&b.text)).collect::<Vec<_>>().join(" ");
                let mut text = plain(&q.stem);
                const LETTERS: &str = "ABCDEFGHIJ";
                for (k, c) in q.choices.iter().enumerate() {
                    text.push_str(&format!(" {}: {}.", LETTERS.chars().nth(k).unwrap_or('?'), plain(&c.text)));
                }
                if !text.trim().is_empty() {
                    out.push(Utterance { block: b.id.clone(), range: None, text });
                }
            }
            _ => {
                for range in sentences(b.text.as_str(), 280) {
                    let text = spoken(&b.text.slice(range.clone()));
                    // Only words are worth saying ("•", "—" aren't).
                    if text.chars().any(char::is_alphanumeric) {
                        out.push(Utterance { block: b.id.clone(), range: Some(range), text });
                    }
                }
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Audio
// ---------------------------------------------------------------------------

/// Mono samples as a 16-bit PCM WAV.
pub fn wav(samples: &[f32], rate: u32) -> Vec<u8> {
    let data_len = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_len as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&rate.to_le_bytes());
    out.extend_from_slice(&(rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for s in samples {
        out.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    out
}

/// The computer's own voice saying `text`, as a WAV (Windows' speech, macOS `say`, or
/// espeak elsewhere). `speed` 1 is normal.
fn system_speech(text: &str, speed: f32) -> Result<Vec<u8>, String> {
    let dir = std::env::temp_dir().join("notes-voice");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let out = dir.join(format!("{}.wav", uuid::Uuid::new_v4()));
    let mut cmd;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // -10..10; 1× is 0, 2× about 6.
        let rate = ((speed - 1.0) * 6.0).round().clamp(-10.0, 10.0) as i32;
        let script = format!(
            "Add-Type -AssemblyName System.Speech; $t = [Console]::In.ReadToEnd(); $s = New-Object System.Speech.Synthesis.SpeechSynthesizer; $s.Rate = {rate}; $s.SetOutputToWaveFile('{}'); $s.Speak($t); $s.Dispose()",
            out.display().to_string().replace('\'', "''")
        );
        cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script]);
        cmd.creation_flags(0x0800_0000); // no console window
    }
    #[cfg(target_os = "macos")]
    {
        cmd = Command::new("say");
        cmd.args(["-r", &((175.0 * speed) as u32).to_string(), "--data-format=LEI16@22050", "-o"]).arg(&out).arg("-f").arg("-");
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        cmd = Command::new("espeak-ng");
        cmd.args(["-s", &((170.0 * speed) as u32).to_string(), "--stdin", "-w"]).arg(&out);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| format!("The computer's voice isn't available: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        let _ = stdin.write_all(text.as_bytes());
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let data = std::fs::read(&out).map_err(|e| format!("The computer's voice said nothing ({status}): {e}"))?;
    let _ = std::fs::remove_file(&out);
    Ok(data)
}

/// The server's Python and script, in Notes' `voice/` folder.
fn server_command() -> Option<(PathBuf, PathBuf)> {
    let dir = crate::open_with::voice_dir();
    let python = if cfg!(windows) { dir.join(".venv").join("Scripts").join("python.exe") } else { dir.join(".venv").join("bin").join("python") };
    (python.is_file() && dir.join("server.py").is_file()).then(|| (python, dir.join("server.py")))
}

/// The port in the server's address.
fn server_port() -> u16 {
    server_url().rsplit(':').next().and_then(|p| p.trim_end_matches('/').parse().ok()).unwrap_or(8765)
}

impl Voice {
    fn client(&mut self) -> reqwest::Client {
        self.client.clone()
    }

    /// Asks the server for its voices; with `start`, starts it when nothing answers.
    pub fn check(st: &mut State, start: bool) {
        if st.voice.server.checking {
            return;
        }
        st.voice.server.checking = true;
        st.voice.server.checked = Some(Instant::now());
        let client = st.voice.client();
        let url = format!("{}/voices", server_url());
        st.net.spawn(
            async move {
                let res = client.get(&url).timeout(Duration::from_secs(3)).send().await.map_err(|e| e.to_string())?;
                res.error_for_status().map_err(|e| e.to_string())?.json::<Vec<VoiceInfo>>().await.map_err(|e| e.to_string())
            },
            move |st, res| match res {
                _ if !std::mem::replace(&mut st.voice.server.checking, false) => {}
                Ok(voices) => {
                    st.voice.voices = voices;
                    st.voice.server.state = Server::Up;
                }
                Err(_) if matches!(st.voice.server.state, Server::Starting(_)) => {}
                Err(_) if start => Voice::start_server(st),
                Err(_) => st.voice.server.state = Server::Missing("The voice server isn't running.".into()),
            },
        );
    }

    /// Starts the voice server, which then loads its models (about 30 s).
    fn start_server(st: &mut State) {
        let Some((python, script)) = server_command() else {
            st.voice.server.state = Server::Missing("The voices aren't set up (voice/.venv in the Notes folder; see voice/README.md).".into());
            return;
        };
        let log = crate::prefs::home().join("voice.log");
        let errors = std::fs::File::create(&log).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut cmd = Command::new(python);
        // It exits when its stdin closes: when Notes quits, however it quits.
        cmd.arg(&script).args(["--port", &server_port().to_string(), "--exit-with-parent"]).current_dir(script.parent().unwrap_or(&script)).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(errors);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.spawn() {
            Ok(child) => {
                st.voice.server.child = Some(child);
                st.voice.server.state = Server::Starting(Instant::now());
            }
            Err(e) => st.voice.server.state = Server::Missing(format!("Couldn't start the voice server: {e}")),
        }
    }

    /// Stops a server Notes started.
    pub fn stop_server(&mut self) {
        if let Some(mut c) = self.server.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.server.state = Server::Unknown;
    }

    fn sink(&mut self) -> Result<&rodio::MixerDeviceSink, String> {
        if self.sink.is_none() {
            let mut sink = rodio::DeviceSinkBuilder::open_default_sink().map_err(|e| format!("No sound output: {e}"))?;
            sink.log_on_drop(false);
            self.sink = Some(sink);
        }
        Ok(self.sink.as_ref().expect("opened"))
    }

    /// Reading, but the sentence's speech isn't there yet (a voice loads for a while the
    /// first time).
    pub fn waiting(&self) -> bool {
        self.reading.as_ref().is_some_and(|r| !r.started && !r.paused)
    }

    pub fn is_reading(&self, page: Id) -> bool {
        self.reading.as_ref().is_some_and(|r| r.page == Some(page))
    }

    /// The sentence being read on `page`: its block and range (`None`: the whole block).
    pub fn current(&self, page: Id) -> Option<(String, Option<Range<usize>>)> {
        let r = self.reading.as_ref().filter(|r| r.page == Some(page))?;
        r.items.get(r.at).map(|u| (u.block.clone(), u.range.clone()))
    }

    pub fn stop_reading(&mut self) {
        if let Some(r) = self.reading.take() {
            r.player.stop();
        }
    }

    pub fn toggle_pause(&mut self) {
        if let Some(r) = &mut self.reading {
            r.paused = !r.paused;
            if r.paused { r.player.pause() } else { r.player.play() }
        }
    }

    /// Skips to the next (or previous) sentence.
    pub fn skip(&mut self, forward: bool) {
        if let Some(r) = &mut self.reading {
            r.player.clear();
            r.player.play();
            r.paused = false;
            r.started = false;
            r.at = if forward { (r.at + 1).min(r.items.len()) } else { r.at.saturating_sub(1) };
        }
    }
}

/// The voice to read with: the chosen one when the server has it, else the computer's.
fn reading_voice(st: &State) -> String {
    let chosen = st.prefs.voice.voice.as_str();
    if chosen != SYSTEM_VOICE && st.voice.server.state == Server::Up && st.voice.voices.iter().any(|v| v.id == chosen) {
        return chosen.to_owned();
    }
    SYSTEM_VOICE.to_owned()
}

/// Reads the open page aloud, from the block with the caret (or the top).
pub fn read_page(st: &mut State) {
    let Some(ed) = &st.editor else { return };
    let page = ed.page_id;
    let from = ed.caret.as_ref().map(|(t, _, _)| t.block.clone());
    let items = utterances(&ed.rows, from.as_deref());
    if items.is_empty() {
        st.toast("There's nothing to read on this page.");
        return;
    }
    read(st, Some(page), items);
}

/// Says a line in the chosen voice, to try it.
pub fn sample(st: &mut State) {
    let line = Utterance { block: String::new(), range: None, text: "Hello! This is how your pages will sound when they're read aloud.".into() };
    read(st, None, vec![line]);
}

fn read(st: &mut State, page: Option<Id>, items: Vec<Utterance>) {
    st.voice.stop_reading();
    // A character voice wants the server: start it if needed, reading with the computer's
    // voice until it's up.
    if st.prefs.voice.voice != SYSTEM_VOICE && st.voice.server.state != Server::Up {
        Voice::check(st, true);
    }
    let player = match st.voice.sink() {
        Ok(sink) => rodio::Player::connect_new(sink.mixer()),
        Err(e) => return st.error(e),
    };
    let voice = reading_voice(st);
    let speed = st.prefs.voice.speed.clamp(0.5, 2.0);
    st.voice.reading = Some(Reading { page, items, at: 0, paused: false, started: false, audio: HashMap::new(), asked: HashSet::new(), voice, speed, player });
}

/// Moves reading along and tells the editor where it is. Runs every frame (see
/// [`State::tick`]).
pub fn tick(st: &mut State) {
    advance(st);
    let current = st.editor.as_ref().and_then(|ed| st.voice.current(ed.page_id));
    if let Some(ed) = st.editor.as_mut() {
        ed.reading = current;
    }
}

/// Fetches speech ahead, and plays the next sentence when one ends.
fn advance(st: &mut State) {
    // A server Notes started: asked every 2 s until it answers.
    if let Server::Starting(since) = st.voice.server.state {
        if since.elapsed() > Duration::from_secs(120) {
            st.voice.server.state = Server::Missing(format!("The voice server didn't start; see {}.", crate::prefs::home().join("voice.log").display()));
        } else if st.voice.server.checked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            Voice::check(st, false);
        }
        st.ctx().request_repaint_after(Duration::from_millis(250));
    }
    // The page went away: stop.
    if let Some(page) = st.voice.reading.as_ref().and_then(|r| r.page)
        && st.editor.as_ref().is_none_or(|e| e.page_id != page)
    {
        st.voice.stop_reading();
    }
    // The server came up while the computer's voice was reading: switch for what's next.
    let wanted = reading_voice(st);
    let Some(r) = &mut st.voice.reading else { return };
    if r.voice != wanted {
        r.voice = wanted;
        let keep = if r.started { Some(r.at) } else { None };
        r.audio.retain(|k, _| Some(*k) == keep);
        r.asked.retain(|k| Some(*k) == keep);
    }
    if r.at >= r.items.len() {
        st.voice.stop_reading();
        return;
    }
    if r.started && r.player.empty() {
        r.audio.remove(&r.at);
        r.at += 1;
        r.started = false;
        if r.at >= r.items.len() {
            st.voice.stop_reading();
            return;
        }
    }
    if !r.started && !r.paused
        && let Some(data) = r.audio.get(&r.at).cloned()
    {
        match rodio::Decoder::new_wav(std::io::Cursor::new(data)) {
            Ok(source) => {
                r.player.append(source);
                r.started = true;
            }
            // Unplayable: skip it.
            Err(_) => r.at += 1,
        }
    }
    // Fetch two ahead.
    let wanted: Vec<(usize, String)> = (r.at..(r.at + 3).min(r.items.len())).filter(|k| !r.asked.contains(k)).map(|k| (k, r.items[k].text.clone())).collect();
    let (voice, speed, page) = (r.voice.clone(), r.speed, r.page);
    for (k, text) in wanted {
        r.asked.insert(k);
        let client = st.voice.client.clone();
        let (voice, voice2) = (voice.clone(), voice.clone());
        st.net.spawn(
            async move {
                if voice2 == SYSTEM_VOICE {
                    return tokio::task::spawn_blocking(move || system_speech(&text, speed)).await.map_err(|e| e.to_string())?;
                }
                let res = client.get(format!("{}/tts", server_url())).query(&[("voice", voice2.as_str()), ("text", text.as_str()), ("speed", &speed.to_string())]).timeout(Duration::from_secs(60)).send().await.map_err(|e| e.to_string())?;
                let res = res.error_for_status().map_err(|e| e.to_string())?;
                res.bytes().await.map(|b| b.to_vec()).map_err(|e| e.to_string())
            },
            move |st, res| {
                let Some(r) = st.voice.reading.as_mut().filter(|r| r.page == page && r.voice == voice) else { return };
                match res {
                    Ok(data) => {
                        r.audio.insert(k, data);
                    }
                    Err(e) => {
                        st.voice.stop_reading();
                        st.error(format!("Couldn't read aloud: {e}"));
                    }
                }
            },
        );
    }
    st.ctx().request_repaint_after(Duration::from_millis(80));
}

// ---------------------------------------------------------------------------
// Dictation
// ---------------------------------------------------------------------------

/// Starts recording: what's said goes in at the caret (or at the end of the page).
pub fn start_dictation(st: &mut State) {
    let Some(ed) = &st.editor else { return };
    if st.voice.dictation.is_some() {
        return;
    }
    let page = ed.page_id;
    let target = ed.caret.as_ref().map(|(t, at, _)| (t.clone(), *at));
    // Whisper loads while you speak.
    if st.voice.server.state != Server::Up {
        Voice::check(st, true);
    }
    let client = st.voice.client.clone();
    st.net.spawn(async move { client.get(format!("{}/stt", server_url())).timeout(Duration::from_secs(120)).send().await.map(|_| ()) }, |_, _| {});

    let on = Arc::new(AtomicBool::new(true));
    let samples = Arc::new(Mutex::new(Vec::new()));
    let rate = Arc::new(AtomicU32::new(0));
    let level = Arc::new(AtomicU32::new(0));
    let (on2, samples2, rate2, level2) = (on.clone(), samples.clone(), rate.clone(), level.clone());
    let ctx = st.ctx();
    let thread = std::thread::spawn(move || -> Result<(), String> {
        use rodio::Source;
        let mic = rodio::microphone::MicrophoneBuilder::new()
            .default_device()
            .map_err(|e| format!("No microphone: {e}"))?
            .default_config()
            .map_err(|e| format!("The microphone can't be used: {e}"))?
            .open_stream()
            .map_err(|e| format!("The microphone can't be used: {e}"))?;
        let channels = mic.channels().get() as usize;
        rate2.store(mic.sample_rate().get(), Ordering::Relaxed);
        let mut frame = Vec::with_capacity(channels);
        let mut chunk: Vec<f32> = Vec::with_capacity(4096);
        for s in mic {
            if !on2.load(Ordering::Relaxed) {
                break;
            }
            frame.push(s);
            if frame.len() == channels {
                chunk.push(frame.iter().sum::<f32>() / channels as f32);
                frame.clear();
            }
            if chunk.len() >= 2048 {
                let rms = (chunk.iter().map(|x| x * x).sum::<f32>() / chunk.len() as f32).sqrt();
                level2.store(((rms * 8.0).min(1.0) * 1000.0) as u32, Ordering::Relaxed);
                samples2.lock().expect("samples").extend_from_slice(&chunk);
                chunk.clear();
                ctx.request_repaint();
            }
        }
        samples2.lock().expect("samples").extend_from_slice(&chunk);
        Ok(())
    });
    st.voice.dictation = Some(Dictation { started: Instant::now(), target, page, on, samples, rate, level, thread: Some(thread), transcribing: false });
}

/// Stops recording and types what was said.
pub fn stop_dictation(st: &mut State) {
    let Some(d) = &mut st.voice.dictation else { return };
    if d.transcribing {
        return;
    }
    d.on.store(false, Ordering::Relaxed);
    let result = d.thread.take().map(|t| t.join().unwrap_or_else(|_| Err("The recording stopped unexpectedly.".into()))).unwrap_or(Ok(()));
    if let Err(e) = result {
        st.voice.dictation = None;
        return st.error(e);
    }
    let samples = std::mem::take(&mut *d.samples.lock().expect("samples"));
    let rate = d.rate.load(Ordering::Relaxed);
    if samples.len() < (rate as usize / 4).max(1) {
        st.voice.dictation = None;
        return st.toast("Nothing was recorded.");
    }
    transcribe(st, samples, rate);
}

/// Types what's said in a recording made elsewhere, where the caret is, as dictation does.
pub fn dictate_recording(st: &mut State, samples: Vec<f32>, rate: u32) {
    let Some(ed) = &st.editor else { return };
    let (page, target) = (ed.page_id, ed.caret.as_ref().map(|(t, at, _)| (t.clone(), *at)));
    let none = || Arc::new(AtomicU32::new(0));
    st.voice.dictation = Some(Dictation { started: Instant::now(), target, page, on: Arc::new(AtomicBool::new(false)), samples: Arc::new(Mutex::new(Vec::new())), rate: none(), level: none(), thread: None, transcribing: false });
    transcribe(st, samples, rate);
}

/// Sends a recording to Whisper and types what it heard where the dictation was going.
fn transcribe(st: &mut State, samples: Vec<f32>, rate: u32) {
    let Some(d) = &mut st.voice.dictation else { return };
    d.transcribing = true;
    let body = wav(&samples, rate);
    let client = st.voice.client.clone();
    let lang = st.prefs.voice.dictation_language.clone();
    st.net.spawn(
        async move {
            let mut req = client.post(format!("{}/stt", server_url())).header("Content-Type", "audio/wav").body(body).timeout(Duration::from_secs(180));
            if !lang.is_empty() {
                req = req.query(&[("lang", lang.as_str())]);
            }
            #[derive(Deserialize)]
            struct Heard {
                text: String,
            }
            let res = req.send().await.map_err(|e| e.to_string())?;
            let res = res.error_for_status().map_err(|e| e.to_string())?;
            res.json::<Heard>().await.map(|h| h.text).map_err(|e| e.to_string())
        },
        |st, res| {
            let Some(d) = st.voice.dictation.take() else { return };
            match res {
                Ok(text) if text.trim().is_empty() => st.toast("No words were heard."),
                Ok(text) => match st.editor.as_mut().filter(|e| e.page_id == d.page) {
                    Some(ed) => ed.insert_dictation(d.target, text.trim()),
                    None => {
                        st.ctx().copy_text(text.trim().to_owned());
                        st.toast("The page was closed: what you said is on the clipboard.");
                    }
                },
                Err(_) if !matches!(st.voice.server.state, Server::Up) => {
                    st.error("Dictation needs the voice server (Whisper). It's starting; try again in a moment.");
                }
                Err(e) => st.error(format!("Couldn't turn speech into text: {e}")),
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str, max: usize) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        sentences(text, max).into_iter().map(|r| chars[r].iter().collect()).collect()
    }

    #[test]
    fn splits_sentences_but_not_numbers_or_abbreviations() {
        assert_eq!(cut("A process runs. It waits, e.g. for I/O! Then 3.5 seconds pass?  Done", 280), ["A process runs.", "It waits, e.g. for I/O!", "Then 3.5 seconds pass?", "Done"]);
        assert_eq!(cut("He said \"stop.\" Then left.", 280), ["He said \"stop.\"", "Then left."]);
        assert_eq!(cut("첫 문장입니다. 두 번째。三つ目！", 280), ["첫 문장입니다.", "두 번째。", "三つ目！"]);
        assert_eq!(cut("line one\nline two", 280), ["line one", "line two"]);
        assert!(cut("   ", 280).is_empty());
    }

    #[test]
    fn long_sentences_are_cut_at_commas() {
        let long = "one two three four five, six seven eight nine ten, eleven twelve thirteen fourteen";
        let parts = cut(long, 30);
        assert!(parts.len() >= 2 && parts.iter().all(|p| p.chars().count() <= 45), "{parts:?}");
        assert_eq!(parts.join(" "), long);
    }

    #[test]
    fn wav_header_and_samples() {
        let w = wav(&[0.0, 1.0, -1.0], 16000);
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(&w[8..16], b"WAVEfmt ");
        assert_eq!(u32::from_le_bytes(w[24..28].try_into().unwrap()), 16000);
        assert_eq!(u32::from_le_bytes(w[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes([w[46], w[47]]), 32767);
        assert_eq!(w.len(), 50);
        // rodio reads it back.
        assert!(rodio::Decoder::new_wav(std::io::Cursor::new(w)).is_ok());
    }
}
