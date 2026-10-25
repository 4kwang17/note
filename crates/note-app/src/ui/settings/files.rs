//! Files: the programs that open the PDFs, spreadsheets and slide decks attached to pages, kept
//! in the Notes folder.

use egui::{RichText, Ui};
use egui_material_icons::icons::*;

use super::parts;
use crate::app::State;
use crate::open_with::{Program, chosen_program, programs_dir};

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    parts::title(
        ui,
        &p,
        "Files",
        "PDFs, spreadsheets and slide decks attached to pages open in PdfCraft, GridCraft and DeckCraft. What you save there goes back into the page. Other files are downloaded.",
    );

    for program in Program::ALL {
        let chosen = st.prefs.programs.get(program.key()).cloned();
        let found = program.find(chosen.as_deref());
        let installing = st.installing.get(&program).cloned();
        let unusable = chosen.as_deref().filter(|path| chosen_program(path).is_none());
        let about = match (&installing, unusable, &found) {
            (Some(progress), ..) => format!("{}. {}", program.kinds(), progress.line()),
            (None, Some(path), Some(found)) => format!("{}. {path} isn't a program; using {}.", program.kinds(), found.display()),
            (None, Some(path), None) => format!("{}. {path} isn't a program.", program.kinds()),
            (None, None, Some(path)) => format!("{}. {}", program.kinds(), path.display()),
            (None, None, None) => format!("{}. Not downloaded yet.", program.kinds()),
        };
        let (mut choose, mut get, mut reset) = (false, false, false);
        parts::row(ui, &p, program.name(), about, |ui| {
            if installing.is_some() {
                ui.spinner();
                return;
            }
            let (icon, color) = if found.is_some() { (ICON_CHECK_CIRCLE, p.link) } else { (ICON_ERROR, p.muted) };
            ui.label(RichText::new(icon.codepoint).size(18.0).color(color));
            choose = parts::button(ui, "Choose…", true).on_hover_text("Choose the program yourself").clicked();
            if chosen.is_some() {
                reset = parts::button(ui, "Use downloaded", true).on_hover_text("Use the one in the Notes folder instead").clicked();
            } else {
                let label = if found.is_some() { "Update" } else { "Download" };
                get = parts::button(ui, label, true).on_hover_text("The latest version, into the Notes folder").clicked();
            }
        });
        let pick = || {
            let dialog = rfd::FileDialog::new().set_title(format!("Where is {}?", program.name()));
            if cfg!(windows) { dialog.add_filter("Programs", &["exe"]) } else { dialog }.pick_file()
        };
        if choose && let Some(path) = pick() {
            let path = path.display().to_string();
            if chosen_program(&path).is_some() {
                st.prefs.programs.insert(program.key().to_owned(), path);
                st.prefs.save();
            } else {
                st.error(format!("{path} isn't a program. Choose {} itself.", program.name()));
            }
        }
        if get {
            st.install_program(program, None);
        }
        if reset {
            st.prefs.programs.remove(program.key());
            st.prefs.save();
        }
    }
    if !st.installing.is_empty() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
    }
    parts::hint(ui, &p, format!("Downloaded programs go into {}. A file opens as a copy on this computer; each time you save it, Notes puts it back into the page (for pages you can edit).", programs_dir().display()));
}
