//! A hosted page read aloud in browsers (**Read aloud** on the page phones open): the pieces
//! Notes itself would read, in the voice chosen here, made by the voice program Notes runs and
//! saved with its own speech. The app keeps [`Shared`] up to date every frame ([`share`]) and
//! starts the voices when a browser wants them.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::BoxFuture;
use note_core::doc::Block;
use note_server::hosted::{Speech, Spoken, Unspoken, VoiceChoice};

use super::{Engine, ReadingSettings, Server, Utterance, Voice, VoiceInfo, bytes_of, cache, page_utterances, tts_request};
use crate::app::State;

/// How to read aloud, as the app last saw it.
#[derive(Default)]
pub struct Shared {
    /// The voice program, once its voices have loaded.
    engine: Option<Arc<Engine>>,
    starting: bool,
    /// Why the voices can't run.
    missing: Option<String>,
    /// A browser wants the voices: the app starts them on its next frame.
    wanted: bool,
    settings: Option<ReadingSettings>,
    voices: Vec<VoiceInfo>,
}

pub(super) struct HostedVoice {
    pub(super) shared: Arc<Mutex<Shared>>,
    pub(super) cleared: Arc<AtomicBool>,
    pub(super) ctx: egui::Context,
}

impl HostedVoice {
    fn want(&self, s: &mut Shared) {
        s.wanted = true;
        self.ctx.request_repaint();
    }
}

impl Speech for HostedVoice {
    fn start(&self) {
        let mut s = self.shared.lock().expect("voice");
        if s.engine.is_none() {
            self.want(&mut s);
        }
    }

    fn voices(&self) -> (Vec<VoiceChoice>, String) {
        let s = self.shared.lock().expect("voice");
        let voices = s.voices.iter().map(|v| VoiceChoice { id: v.id.clone(), label: v.label.clone(), group: v.group.clone() }).collect();
        (voices, s.settings.as_ref().map(|s| s.voice.clone()).unwrap_or_default())
    }

    fn pieces(&self, title: &str, blocks: &[Block]) -> Vec<Spoken> {
        let language = self.shared.lock().expect("voice").settings.as_ref().map(|s| s.language.clone()).unwrap_or_default();
        let rows = crate::editor::rows(blocks, &HashSet::new());
        page_utterances(&rows, None, &language, title, &HashMap::new()).into_iter().map(|u| Spoken { block: u.block, text: u.text, lang: u.lang }).collect()
    }

    fn audio(&self, piece: Spoken, voice: Option<String>) -> BoxFuture<'static, Result<Vec<u8>, Unspoken>> {
        let mut s = self.shared.lock().expect("voice");
        let (Some(engine), Some(mut settings)) = (s.engine.clone(), s.settings.clone()) else {
            let why = s.missing.clone().filter(|_| !s.wanted && !s.starting);
            if why.is_none() && !s.wanted && !s.starting {
                self.want(&mut s);
            }
            return Box::pin(async move { Err(why.map_or(Unspoken::Starting, Unspoken::Failed)) });
        };
        if let Some(voice) = voice.filter(|v| s.voices.iter().any(|known| known.id == *v)) {
            settings.voice = voice;
        }
        drop(s);
        let cleared = self.cleared.clone();
        Box::pin(async move {
            let u = Utterance { block: piece.block, range: None, text: piece.text, lang: piece.lang };
            let path = cache::dir().join(cache::filename(&settings, &u));
            let saved = path.clone();
            if let Some(data) = cache::worker(move || if cache::touch(&saved) { cache::load(&saved).ok() } else { None }).await {
                return Ok(data);
            }
            let reply = engine.call(tts_request(&settings, &u), Duration::from_secs(600)).await.map_err(Unspoken::Failed)?;
            let data = bytes_of(&reply, "audio").map_err(Unspoken::Failed)?;
            let copy = data.clone();
            let _ = cache::worker(move || cache::save(&path, &copy, &cleared)).await;
            Ok(data)
        })
    }
}

/// Tells the hosted pages how to read aloud now, and starts the voices a browser wants.
pub(super) fn share(st: &mut State) {
    if st.hosting.is_empty() {
        return;
    }
    let wanted = std::mem::take(&mut st.voice.hosted.lock().expect("voice").wanted);
    if wanted && !matches!(st.voice.server.state, Server::Up | Server::Starting(_)) {
        Voice::check(st, true);
    }
    let settings = ReadingSettings::current(st);
    let server = &st.voice.server;
    let mut s = st.voice.hosted.lock().expect("voice");
    s.engine = server.engine.clone().filter(|_| server.state == Server::Up);
    s.starting = matches!(server.state, Server::Starting(_)) || server.checking;
    s.missing = match &server.state {
        Server::Missing(why) => Some(why.clone()),
        _ => None,
    };
    s.settings = Some(settings);
    if s.voices != st.voice.voices {
        s.voices = st.voice.voices.clone();
    }
}
