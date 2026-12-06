//! On Windows, gives `notes.exe` the app icon (the one the window shows, `assets/icon.png`
//! scaled by `src/icon/sized.rs`), so Explorer, the taskbar and shortcuts show it too.

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/icon/sized.rs");
    println!("cargo:rerun-if-changed=assets/icon.png");
    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows::embed_icon();
    }
}

#[cfg(windows)]
mod windows {
    #[allow(dead_code)]
    #[path = "../src/icon/sized.rs"]
    mod sized;

    use image::codecs::ico::{IcoEncoder, IcoFrame};

    /// Writes `notes.ico` (16 to 256 px) into OUT_DIR and links it in as the exe's icon.
    pub fn embed_icon() {
        let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
        let ico = out.join("notes.ico");
        let frames: Vec<IcoFrame> = [16, 24, 32, 48, 64, 128, 256].into_iter().map(|size| IcoFrame::as_png(sized::render(size).as_raw(), size, size, image::ExtendedColorType::Rgba8).unwrap()).collect();
        IcoEncoder::new(std::fs::File::create(&ico).unwrap()).encode_images(&frames).unwrap();
        let mut res = winresource::WindowsResource::new();
        res.set_icon(ico.to_str().unwrap()).set("ProductName", "Notes").set("FileDescription", "Notes");
        res.compile().expect("couldn't add the icon to notes.exe (needs the Windows SDK's rc.exe, installed with the C++ build tools)");
    }
}
