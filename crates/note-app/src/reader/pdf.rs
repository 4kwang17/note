//! PDFs, drawn page by page by hayro (pure Rust) on a thread of their own. The view asks for
//! the pages it shows at the scale it shows them ([`Document::want`]); the thread draws them in
//! that order, starts over when asked for others, and hands the pictures back
//! ([`Document::take_drawn`]), repainting the window. A page that hayro can't draw (it panics on
//! some broken files) comes back without a picture. PDFs that name Korean, Japanese or Chinese
//! fonts without including them are drawn with the system's Hangul face.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use egui::ColorImage;
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::{FontData, FontQuery};
use hayro::hayro_interpret::hayro_cmap::CidFamily;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{PixmapSettings, RenderCache, RenderSettings};

/// A page drawn at a scale (pixels per PDF point), or `None` when it couldn't be.
pub struct Drawn {
    pub page: usize,
    pub scale: f32,
    pub image: Option<ColorImage>,
}

pub struct Document {
    /// Each page's size in points, as shown (turned pages turned).
    pub sizes: Vec<[f32; 2]>,
    tx: Sender<Vec<(usize, f32)>>,
    drawn: Arc<Mutex<Vec<Drawn>>>,
}

impl Document {
    /// Opens a PDF: its pages' sizes now, the pages themselves when asked for.
    pub fn open(data: Vec<u8>, ctx: &egui::Context) -> Result<Document, String> {
        let (tx, rx) = std::sync::mpsc::channel();
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let drawn = Arc::new(Mutex::new(Vec::new()));
        let (out, ctx) = (drawn.clone(), ctx.clone());
        std::thread::Builder::new().name("pdf".into()).spawn(move || draw_pages(data, &rx, &ready_tx, &out, &ctx)).map_err(|e| e.to_string())?;
        let sizes = ready_rx.recv().map_err(|_| "Notes couldn't read this PDF: it may be damaged.".to_owned())??;
        Ok(Document { sizes, tx, drawn })
    }

    /// The pages to draw next, in order, each at its scale (replacing what was asked before).
    pub fn want(&self, pages: Vec<(usize, f32)>) {
        let _ = self.tx.send(pages);
    }

    /// Pages drawn since last asked.
    pub fn take_drawn(&self) -> Vec<Drawn> {
        std::mem::take(&mut *self.drawn.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

fn message(e: &LoadPdfError) -> String {
    match e {
        LoadPdfError::Decryption(hayro::hayro_syntax::DecryptionError::PasswordProtected) => "This PDF is protected by a password. Open it in another app.".into(),
        LoadPdfError::Decryption(_) => "This PDF is encrypted in a way Notes can't read. Open it in another app.".into(),
        LoadPdfError::Invalid => "Notes couldn't read this PDF: it may be damaged.".into(),
    }
}

/// The system's Hangul face for a font the PDF names but doesn't include.
fn font_settings() -> InterpreterSettings {
    let face = |bold| crate::theme::cjk_face(bold).map(|(bytes, index)| (Arc::new(bytes) as FontData, index));
    let (regular, bold) = (face(false), face(true));
    let defaults = InterpreterSettings::default();
    let standard = defaults.font_resolver.clone();
    InterpreterSettings {
        font_resolver: Arc::new(move |query: &FontQuery| {
            if let FontQuery::Fallback(f) = query
                && let Some(cc) = &f.character_collection
                && matches!(cc.family, CidFamily::AdobeKorea1 | CidFamily::AdobeJapan1 | CidFamily::AdobeGB1 | CidFamily::AdobeCNS1)
            {
                let face = if f.is_bold || f.font_weight >= 600 { bold.clone().or_else(|| regular.clone()) } else { regular.clone() };
                if face.is_some() {
                    return face;
                }
            }
            standard(query)
        }),
        ..defaults
    }
}

fn draw_pages(data: Vec<u8>, rx: &Receiver<Vec<(usize, f32)>>, ready: &Sender<Result<Vec<[f32; 2]>, String>>, out: &Mutex<Vec<Drawn>>, ctx: &egui::Context) {
    let pdf = match catch_unwind(move || Pdf::new(data)) {
        Ok(Ok(pdf)) => pdf,
        Ok(Err(e)) => {
            let _ = ready.send(Err(message(&e)));
            return;
        }
        Err(_) => {
            let _ = ready.send(Err("Notes couldn't read this PDF: it may be damaged.".into()));
            return;
        }
    };
    let pages = pdf.pages();
    if pages.is_empty() {
        let _ = ready.send(Err("This PDF has no pages.".into()));
        return;
    }
    let sizes = pages.iter().map(|p| catch_unwind(AssertUnwindSafe(|| p.render_dimensions())).map_or([612.0, 792.0], |(w, h)| [w.max(1.0), h.max(1.0)])).collect();
    if ready.send(Ok(sizes)).is_err() {
        return;
    }
    let settings = font_settings();
    let cache = RenderCache::new();
    let mut queue: VecDeque<(usize, f32)> = VecDeque::new();
    loop {
        if queue.is_empty() {
            // Nothing to do until asked; the view going away ends the thread.
            match rx.recv() {
                Ok(want) => queue = want.into(),
                Err(_) => return,
            }
        }
        // The newest ask wins; the view gone (another file shown) ends the thread.
        loop {
            match rx.try_recv() {
                Ok(want) => queue = want.into(),
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
            }
        }
        let Some((i, scale)) = queue.pop_front() else { continue };
        let Some(page) = pages.get(i) else { continue };
        let image = catch_unwind(AssertUnwindSafe(|| {
            let pixmap = hayro::render(page, &cache, &settings, &RenderSettings::default(), &PixmapSettings { x_scale: scale, y_scale: scale, bg_color: WHITE });
            ColorImage::from_rgba_premultiplied([pixmap.width() as usize, pixmap.height() as usize], pixmap.data_as_u8_slice())
        }))
        .ok();
        out.lock().unwrap_or_else(|e| e.into_inner()).push(Drawn { page: i, scale, image });
        ctx.request_repaint();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait(doc: &Document, n: usize) -> Vec<Drawn> {
        let start = std::time::Instant::now();
        let mut all = Vec::new();
        while all.len() < n {
            all.extend(doc.take_drawn());
            assert!(start.elapsed().as_secs() < 20, "pages never drawn");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        all
    }

    #[test]
    fn pages_are_drawn_when_asked_at_their_scale() {
        let ctx = egui::Context::default();
        let doc = Document::open(super::super::samples::pdf(&["One", "Two (2)"]), &ctx).unwrap();
        assert_eq!(doc.sizes, vec![[612.0, 792.0], [612.0, 792.0]]);
        doc.want(vec![(1, 0.5), (0, 1.0)]);
        let drawn = wait(&doc, 2);
        assert_eq!((drawn[0].page, drawn[0].scale), (1, 0.5));
        assert_eq!(drawn[0].image.as_ref().unwrap().size, [306, 396]);
        assert_eq!(drawn[1].image.as_ref().unwrap().size, [612, 792]);
        // The text is drawn (Helvetica isn't in the file): dark pixels where it is.
        let image = drawn[1].image.as_ref().unwrap();
        let dark = image.pixels.iter().filter(|p| p.r() < 80 && p.g() < 80 && p.b() < 80).count();
        assert!(dark > 200, "only {dark} dark pixels");
        // Asking for a page that isn't there is nothing.
        doc.want(vec![(7, 1.0), (0, 0.25)]);
        assert_eq!(wait(&doc, 1)[0].page, 0);
    }

    #[test]
    fn broken_and_locked_pdfs_say_so() {
        let ctx = egui::Context::default();
        assert!(Document::open(b"%PDF-1.7\nnothing here".to_vec(), &ctx).is_err());
        assert!(Document::open(Vec::new(), &ctx).is_err());
    }
}
