//! The Sharp style (the study site's look), picked in Settings → Appearance: the study site's font, greys and
//! accent across the app. Saves screenshots of a page and the settings in both styles, light
//! and dark: `cargo test -p note-app --test style_screens -- --nocapture` (`NOTES_SCREENS`
//! picks the folder).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use note_app::NotesApp;
use note_app::app::{Route, State};
use note_app::prefs::Prefs;
use note_app::theme::{Accent, Style, ThemePref};
use note_app::ui::settings::Section;

fn screens_dir() -> PathBuf {
    std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("style-screens"))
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
    h.run_steps(4);
}

fn has_font(h: &Harness<'_, NotesApp>, name: &str) -> bool {
    h.ctx.fonts(|f| f.definitions().font_data.contains_key(name))
}

fn set_theme(h: &mut Harness<'_, NotesApp>, theme: ThemePref) {
    let st = &mut h.state_mut().state;
    st.prefs.theme = theme;
    st.apply_theme();
    h.run_steps(3);
}

/// The open page, then Settings → Appearance, in light and dark.
fn shots(h: &mut Harness<'_, NotesApp>, prefix: &str) {
    for (theme, name) in [(ThemePref::Light, "light"), (ThemePref::Dark, "dark")] {
        set_theme(h, theme);
        h.state_mut().state.go_back();
        h.run_steps(4);
        shot(h, &format!("{prefix}-page-{name}"));
        h.state_mut().state.navigate(Route::Settings);
        h.state_mut().state.ui.settings.section = Section::Appearance;
        h.run_steps(4);
        shot(h, &format!("{prefix}-settings-{name}"));
    }
    set_theme(h, ThemePref::Light);
}

#[test]
fn study_site_style() {
    let home = tempfile::tempdir().unwrap();
    let docs = tempfile::tempdir().unwrap();
    // SAFETY: the only test in this binary.
    unsafe {
        std::env::set_var("NOTES_HOME", home.path());
        std::env::set_var("NOTES_FILES_HOME", home.path().join("Home"));
    }
    let mut h = Harness::builder().with_size([1280.0, 820.0]).with_theme(egui::Theme::Light).build_eframe(|cc| NotesApp::new(cc));
    h.state_mut().state.open_vault(docs.path().join("Garden")).expect("vault");
    wait(&mut h, "the welcome page", |st| st.editor.as_ref().is_some_and(|e| e.synced));
    h.state_mut().state.navigate(Route::Settings);
    h.state_mut().state.ui.settings.section = Section::Appearance;
    h.run_steps(4);
    assert!(!has_font(&h, "ui-geist"));
    shots(&mut h, "1-notes");

    // Picked in Settings: the study site's font and accent; the icons stay.
    h.get_by_label("Sharp").click();
    h.run_steps(4);
    let st = &h.state().state;
    assert_eq!(st.prefs.style, Style::Study);
    assert_eq!(st.prefs.accent, Accent::Indigo, "the study site's accent instead of Neutral");
    assert_eq!(st.palette.style, Style::Study);
    assert!(has_font(&h, "ui-geist") && has_font(&h, "ui-geist-bold"));
    assert!(has_font(&h, egui_material_icons::font_insert().name.as_str()), "icons survive the font change");
    assert_eq!(Prefs::load().style, Style::Study, "kept for next time");
    shots(&mut h, "2-study");

    // Back to Notes' own look; the accent picked stays.
    h.get_by_label("Mute").click();
    h.run_steps(4);
    assert_eq!(h.state().state.prefs.style, Style::Notes);
    assert_eq!(h.state().state.prefs.accent, Accent::Indigo);
    assert!(!has_font(&h, "ui-geist"));
    h.state_mut().state.shutdown();
}
