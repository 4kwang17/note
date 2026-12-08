//! Voice: the voice that reads pages aloud and its speed, what dictation listens for, and the
//! voice program they use (Notes' own, in `voice/`).

use egui::{ComboBox, RichText, Ui};
use egui_material_icons::icons::*;

use super::parts;
use crate::app::State;
use crate::theme::font;
use crate::voice::{self, SPEEDS, Server, Voice};

const LANGUAGES: [(&str, &str); 6] = [("", "Work it out"), ("en", "English"), ("ko", "Korean (한국어)"), ("ja", "Japanese (日本語)"), ("zh", "Chinese (中文)"), ("es", "Spanish")];
const READING_LANGUAGES: [(&str, &str); 5] = [("", "Automatic"), ("en", "English"), ("ko", "Korean"), ("ja", "Japanese"), ("zh", "Chinese")];

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    parts::title(
        ui,
        &p,
        "Voice",
        "Read pages aloud (🔊 on a page) and type by speaking (🎤). The voices and dictation come from Notes' own voice program, which runs inside Notes on this computer (no network needed); Notes starts it when it's needed.",
    );
    if let Some(setup) = &st.voice.setup {
        let progress = setup.progress();
        let about = format!("Step {} of {}: {}…\n{}", progress.step + 1, voice::setup::STEPS.len(), voice::setup::STEPS[progress.step], progress.line);
        let mut cancel = false;
        parts::row(ui, &p, "Voices", about, |ui| {
            ui.spinner();
            cancel = parts::button(ui, "Cancel", true).clicked();
        });
        if cancel {
            setup.cancel();
        }
        parts::hint(ui, &p, format!("Everything the setup does is written to {}.", voice::setup_log().display()));
    } else if !voice::set_up() {
        let mut start = false;
        parts::row(ui, &p, "Voices", "Not set up on this computer yet. Setting up downloads Python, PyTorch and the voice models (10–15 GB) and takes a while; then the voices work offline.", |ui| {
            start = parts::button(ui, if st.voice.setup_error.is_some() { "Try again" } else { "Set up" }, true).clicked();
        });
        parts::error_line(ui, &p, st.voice.setup_error.as_deref());
        if start {
            voice::start_setup(st);
        }
    } else {
        if st.voice.server.state == Server::Unknown {
            Voice::check(st, false);
        }
        let mut start = false;
        parts::row(ui, &p, "Voices", server_about(&st.voice.server.state, st.voice.voices.len()), |ui| match &st.voice.server.state {
            Server::Up => {
                ui.label(RichText::new(ICON_CHECK_CIRCLE.codepoint).size(18.0).color(p.link));
            }
            Server::Starting(_) => {
                ui.spinner();
            }
            _ => start = parts::button(ui, "Start", true).clicked(),
        });
        if start {
            Voice::check(st, true);
        }
    }

    parts::group(ui, &p, "Reading aloud");
    let mut picked: Option<String> = None;
    parts::row(ui, &p, "Voice", "New speech may take about 45 seconds while the voices start.", |ui| {
        let current = st.prefs.voice.voice.clone();
        let label = st.voice.voices.iter().find(|v| v.id == current).map_or_else(|| current.clone(), |v| format!("{} · {}", v.label, v.group));
        ComboBox::from_id_salt("read-voice").selected_text(label).width(230.0).height(360.0).show_ui(ui, |ui| {
            let mut group = "";
            for v in &st.voice.voices {
                if v.group != group {
                    group = &v.group;
                    ui.label(RichText::new(group).font(font(11.5)).color(p.muted));
                }
                if ui.selectable_label(current == v.id, &v.label).clicked() {
                    picked = Some(v.id.clone());
                }
            }
        });
    });
    if let Some(v) = picked {
        st.prefs.voice.voice = v;
        st.prefs.save();
    }
    let mut language = None;
    parts::row(ui, &p, "Reading language", "Automatic reads each word in its language, even on mixed-language lines.", |ui| {
        let current = st.prefs.voice.reading_language.as_str();
        let label = READING_LANGUAGES.iter().find(|(code, _)| *code == current).map_or("Automatic", |(_, name)| *name);
        ComboBox::from_id_salt("read-lang").selected_text(label).width(160.0).show_ui(ui, |ui| {
            for (code, name) in READING_LANGUAGES {
                if ui.selectable_label(current == code, name).clicked() {
                    language = Some(code.to_owned());
                }
            }
        });
    });
    if let Some(l) = language {
        st.prefs.voice.reading_language = l;
        st.prefs.save();
    }
    let mut speed = None;
    parts::row(ui, &p, "Speed", "", |ui| {
        let current = st.prefs.voice.speed;
        ComboBox::from_id_salt("read-speed").selected_text(format!("{current}×")).width(90.0).show_ui(ui, |ui| {
            for s in SPEEDS {
                if ui.selectable_label((s - current).abs() < 0.01, format!("{s}×")).clicked() {
                    speed = Some(s);
                }
            }
        });
    });
    if let Some(s) = speed {
        st.prefs.voice.speed = s;
        st.prefs.save();
    }
    parts::row(ui, &p, "Accent", "How the voices sound reading English, from American to strong Japanese.", |ui| crate::ui::voice::accent_slider(ui, st, 150.0, true));
    voice::saved_audio(st, false);
    let size = st.voice.saved_size.map_or_else(|| "…".into(), crate::reader::size_label);
    parts::row(ui, &p, "Saved audio", "Speech kept on this computer for replay, up to 1 GB.", |ui| {
        if let Some(e) = &st.voice.size_error {
            ui.label("Size unavailable").on_hover_text(e);
        } else {
            ui.label(&size).widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("Saved audio · {size}")));
        }
        if parts::button(ui, "Clear", st.voice.saved_size.is_some_and(|n| n > 0) || st.voice.size_error.is_some()).clicked() {
            voice::saved_audio(st, true);
        }
    });
    let mut try_it = false;
    parts::row(ui, &p, "Try it", "Plays a line in the selected voice and reading language.", |ui| try_it = parts::button(ui, format!("{}  Play a sample", ICON_VOLUME_UP.codepoint), true).clicked());
    if try_it {
        voice::sample(st);
    }

    parts::group(ui, &p, "Dictation");
    let mut lang = None;
    parts::row(ui, &p, "Language", "What you speak; Whisper can also work it out.", |ui| {
        let current = st.prefs.voice.dictation_language.clone();
        let label = LANGUAGES.iter().find(|(code, _)| *code == current).map_or(current.as_str(), |(_, l)| l).to_owned();
        ComboBox::from_id_salt("dictation-lang").selected_text(label).width(160.0).show_ui(ui, |ui| {
            for (code, name) in LANGUAGES {
                if ui.selectable_label(current == code, name).clicked() {
                    lang = Some(code.to_owned());
                }
            }
        });
    });
    if let Some(l) = lang {
        st.prefs.voice.dictation_language = l;
        st.prefs.save();
    }
    parts::hint(ui, &p, "Click 🎤 in a page's top bar, speak, then click it again (or Done): the words go where the cursor was. On Windows, its own voice typing (Win+H) works too.");
}

fn server_about(state: &Server, voices: usize) -> String {
    match state {
        Server::Up => format!("Running, with {voices} voices."),
        Server::Starting(_) => "Starting: loading its voices takes about 45 seconds.".into(),
        Server::Missing(why) => why.clone(),
        Server::Unknown => "Checking…".into(),
    }
}
