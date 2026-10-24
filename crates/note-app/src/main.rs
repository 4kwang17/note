//! Starts the Notes desktop app. `notes --write-icon DIR` writes the app icon as PNGs (for
//! packaging) and exits. `notes --wifi` first turns on Settings → Server → "Let other devices
//! on your network join" (see `scripts/wifi.sh`).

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

    if args.iter().any(|a| a == "--wifi") {
        let mut prefs = note_app::prefs::Prefs::load();
        if matches!(prefs.server, note_app::prefs::ServerChoice::Remote { .. }) {
            eprintln!("--wifi: this app is connected to another server, so there's nothing to share from here");
        } else if matches!(prefs.server, note_app::prefs::ServerChoice::Vault { .. }) {
            eprintln!("--wifi: a vault is a folder of files, shared by syncing the folder; to write together live, host a server (on the start screen)");
        } else if !prefs.local_network {
            prefs.local_network = true;
            prefs.save();
        }
    }

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "note_app=info,note_server=info".into()))
        .init();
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
            let mut app = note_app::NotesApp::new(cc);
            app.state.open_default_vault();
            // The voices load for a while: start them now, not when first read with.
            note_app::voice::Voice::warm_up(&mut app.state);
            Ok(Box::new(app))
        }),
    )
}
