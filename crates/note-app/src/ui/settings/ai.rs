//! AI: which provider answers, its models, writing suggestions, and what requests used.
//! The API keys aren't settings: they stay in `.env`.

use egui::{RichText, Ui};
use egui_material_icons::icons::*;

use super::parts;
use crate::ai::{self, Provider};
use crate::app::State;
use crate::theme::font;

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    parts::title(
        ui,
        &p,
        "AI",
        "Ask about your pages and get writing suggestions from Claude or Gemini, with your own API keys. Nothing is sent until you ask, and requests go straight from this computer to the provider.",
    );

    let mut provider = None;
    parts::row(ui, &p, "Provider", "Questions and rewriting use its main model; autocomplete and continuing to write use its cheap one.", |ui| {
        let options = [(Provider::Claude, ICON_AUTO_AWESOME, "Claude"), (Provider::Gemini, ICON_DIAMOND, "Gemini")];
        provider = parts::segmented(ui, &p, st.prefs.ai.provider, &options);
    });
    if let Some(v) = provider {
        st.prefs.ai.provider = v;
        st.prefs.save();
    }

    parts::group(ui, &p, "API keys");
    for provider in Provider::ALL {
        let found = st.ai_keys.has(provider);
        let about = if found { "Found.".to_owned() } else { format!("Not set: add {}=… to .env.", provider.key_var()) };
        parts::row(ui, &p, provider.label(), about, |ui| {
            let (icon, color) = if found { (ICON_CHECK_CIRCLE, p.link) } else { (ICON_ERROR, p.muted) };
            ui.label(RichText::new(icon.codepoint).size(18.0).color(color));
        });
    }
    let home = crate::prefs::home().join(".env");
    parts::hint(ui, &p, format!("Notes reads ANTHROPIC_API_KEY and GEMINI_API_KEY from the environment, or from a file named .env in {} or the folder Notes runs from. Keys stay on this computer and aren't shown here.", home.display()));
    if !st.ai_keys.files.is_empty() {
        let files: Vec<String> = st.ai_keys.files.iter().map(|f| f.display().to_string()).collect();
        parts::hint(ui, &p, format!("Read from: {}", files.join(", ")));
    }
    ui.add_space(6.0);
    if parts::button(ui, "Read keys again", true).clicked() {
        st.reload_ai_keys();
        st.toast(if st.ai_keys.any() { "Keys read" } else { "No keys found" });
    }

    parts::group(ui, &p, "Models");
    let mut changed = false;
    let ai = &mut st.prefs.ai;
    for (name, value, default) in [
        ("Claude: questions and rewriting", &mut ai.claude_model, ai::CLAUDE_MODEL),
        ("Claude: autocomplete and continuing to write", &mut ai.claude_cheap_model, ai::CLAUDE_CHEAP),
        ("Gemini: questions and rewriting", &mut ai.gemini_model, ai::GEMINI_MODEL),
        ("Gemini: autocomplete and continuing to write", &mut ai.gemini_cheap_model, ai::GEMINI_CHEAP),
    ] {
        parts::field_label(ui, &p, name);
        ui.horizontal(|ui| {
            let width = ui.available_width().clamp(160.0, 320.0);
            changed |= parts::field(ui, &p, value, default, width, false).changed();
        });
        ui.add_space(8.0);
    }
    parts::hint(ui, &p, "An empty field uses the default model.");
    if changed {
        st.prefs.save();
    }

    parts::group(ui, &p, "Writing suggestions");
    parts::hint(ui, &p, "Select text and use Edit with AI in its toolbar to rewrite it. These two are off until you turn them on:");
    ui.add_space(4.0);
    let mut changed = false;
    let ai = &mut st.prefs.ai;
    parts::row(ui, &p, "Autocomplete", "⌃Space, or the ✨ beside the caret, suggests how your sentence goes on; Tab takes it. Uses the cheap model.", |ui| {
        changed |= parts::switch(ui, &p, &mut ai.autocomplete).changed();
    });
    parts::row(ui, &p, "Continue writing", "Adds Continue writing to the / menu and the block menu. Uses the cheap model.", |ui| {
        changed |= parts::switch(ui, &p, &mut ai.continue_writing).changed();
    });
    if changed {
        st.prefs.save();
    }

    parts::group(ui, &p, "Usage");
    let month = ai::this_month();
    let total = st.prefs.ai.month_total(&month);
    parts::row(ui, &p, "This month", format!("{} request{}", total.requests, if total.requests == 1 { "" } else { "s" }), |ui| {
        ui.label(RichText::new(ai::usage_line(&total)).font(font(14.0)).color(p.text));
    });
    let mut rows = Vec::new();
    for (m, models) in st.prefs.ai.usage.iter().rev() {
        for (model, u) in models {
            rows.push(format!("{m}   {model}   {} request{}   {}", u.requests, if u.requests == 1 { "" } else { "s" }, ai::usage_line(u)));
        }
    }
    if rows.is_empty() {
        parts::hint(ui, &p, "No requests yet.");
    } else {
        for row in rows.iter().take(24) {
            ui.label(RichText::new(row).font(font(12.5)).color(p.muted));
        }
        ui.add_space(4.0);
        parts::hint(ui, &p, "Estimated from list prices; your provider's bill is what counts.");
        ui.add_space(6.0);
        if parts::danger(ui, &p, "Reset usage", true).clicked() {
            st.prefs.ai.usage.clear();
            st.prefs.save();
        }
    }
}
