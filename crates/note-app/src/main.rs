//! Starts the Notes desktop app. `notes FILE` (or a folder, or a `file://` URL, as a file
//! manager's "Open with" passes) starts on it in the file browser instead of the notes.
//! `notes --write-icon DIR` writes the app icon as PNGs (for packaging) and exits;
//! `notes --register-file-types` does what each start does on Linux (`file_types`) and exits.
//! While a Notes runs, another started hands it its file and ends (`instance`).

// A window, without a console beside it, on Windows (debug builds keep the console's logs).
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--write-icon") {
        let dir = std::path::PathBuf::from(args.get(i + 1).map(String::as_str).unwrap_or("icon"));
        let _ = std::fs::create_dir_all(&dir);
        for size in [16, 32, 64, 128, 256, 512, 1024] {
            let path = dir.join(format!("icon_{size}.png"));
            if let Err(e) = note_app::icon::render(size).save(&path) {
                eprintln!("couldn't write {}: {e}", path.display());
            }
        }
        return Ok(());
    }

    if args.iter().any(|a| a == "--register-file-types") {
        note_app::file_types::register();
        return Ok(());
    }
    // The first argument that isn't an option is a file or folder to open (a file manager may
    // pass several: the rest are in its folder, in the tree).
    let target = args.iter().skip(1).find(|a| !a.starts_with("--")).map(|a| note_app::reader::path_of_arg(a));
    if note_app::instance::hand_over(target.as_deref()) {
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "note_app=info,note_server=info".into()))
        .init();
    std::thread::spawn(note_app::file_types::register);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Notes")
            .with_app_id("app.notes.Notes")
            .with_inner_size([1200.0, 800.0])
            .with_min_inner_size([640.0, 420.0])
            .with_icon(note_app::icon::icon_data()),
        ..Default::default()
    };
    eframe::run_native(
        "Notes",
        options,
        Box::new(|cc| {
            let mut app = note_app::NotesApp::open(cc, None);
            note_app::instance::listen(&app.state);
            app.state.open_default_vault();
            if let Some(target) = target {
                app.state.open_path(target);
            }
            // The voices load for a while: start them now, not when first read with.
            note_app::voice::Voice::warm_up(&mut app.state);
            Ok(Box::new(app))
        }),
    )
}
