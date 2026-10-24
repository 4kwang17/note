//! Typeset equations, rendered headlessly to check the layout by eye:
//! `cargo test -p note-app --test math_screens -- --nocapture`. Set `NOTES_SCREENS` to choose
//! where the PNG goes.

use std::path::PathBuf;

use egui::{Color32, RichText};
use egui_kittest::Harness;
use note_app::editor::math;

const SAMPLES: &[&str] = &[
    "E = mc^2",
    "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}",
    "\\sum_{i=1}^{n} i = \\frac{n(n+1)}{2}",
    "\\int_0^\\infty e^{-x^2}\\, dx = \\frac{\\sqrt{\\pi}}{2}",
    "\\lim_{x \\to 0} \\frac{\\sin x}{x} = 1",
    "A = \\begin{pmatrix} a_{11} & a_{12} \\\\ a_{21} & a_{22} \\end{pmatrix}, \\quad \\det \\begin{vmatrix} 1 & 2 \\\\ 3 & 4 \\end{vmatrix} = -2",
    "f(x) = \\begin{cases} x^2 & \\text{if } x \\ge 0 \\\\ -x & \\text{otherwise} \\end{cases}",
    "\\mathbb{R}^n, \\; \\mathcal{A}, \\; \\mathbf{v} \\in \\mathbb{Z}",
    "\\hat{y} = \\bar{x} + \\vec{v} + \\tilde{a} + \\dot{q} + \\overline{AB}",
    "\\left( \\frac{a}{b} \\right)^2 = \\left[ \\frac{a^2}{b^2} \\right] \\quad \\left\\{ x \\mid x > 0 \\right\\}",
    "\\binom{n}{k} = \\frac{n!}{k!\\,(n-k)!}, \\quad \\sqrt[3]{x + 1}",
    "\\begin{aligned} (a+b)^2 &= a^2 + 2ab + b^2 \\\\ &\\ge 4ab \\end{aligned}",
    "e^{i\\pi} + 1 = 0, \\quad f'(x) = \\prod_{k=1}^{\\infty} \\left(1 - \\frac{x^2}{k^2 \\pi^2}\\right)",
    "\\underbrace{1 + 2 + \\cdots + n}_{n \\text{ terms}} \\quad \\nabla \\cdot \\vec{E} = \\frac{\\rho}{\\varepsilon_0}",
    "\\unknowncmd{x} + \\frac{1}{1 + \\frac{1}{1 + \\frac{1}{x}}}",
    "a_1, \\ldots, a_n \\quad x \\notin \\emptyset \\quad f \\circ g \\quad a \\oplus b \\quad A \\setminus B \\quad \\langle u, v \\rangle \\quad \\lfloor x \\rfloor \\quad \\|v\\|",
    "x \\mapsto x^2 \\quad p \\implies q \\Longleftarrow r \\quad a \\cong b \\quad \\vdots \\; \\ddots \\quad \\pm \\mp",
    "\\Big( \\frac{1}{2} \\Big) \\quad \\bigg[ x \\bigg] \\quad \\overset{\\text{def}}{=} \\quad \\boxed{x = 1} \\quad \\not\\equiv",
];

#[test]
fn equations() {
    let mut h = Harness::builder().with_size([960.0, 1700.0]).with_theme(egui::Theme::Light).with_context_setup(|ctx| ctx.set_fonts(note_app::theme::fonts())).build_ui(|ui| {
        ui.painter().rect_filled(ui.max_rect(), 0.0, Color32::WHITE);
        ui.spacing_mut().item_spacing.y = 6.0;
        for source in SAMPLES {
            ui.label(RichText::new(*source).size(11.0).color(Color32::GRAY));
            ui.vertical_centered(|ui| {
                let r = math::show(ui, source, 22.0, Color32::BLACK);
                assert!(r.rect.width() > 0.0 && r.rect.height() > 0.0);
            });
            ui.add_space(8.0);
        }
    });
    h.run_steps(3);
    let dir = std::env::var("NOTES_SCREENS").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("screens"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("math.png");
    h.render().expect("render").save(&path).unwrap();
    println!("screenshot: {}", path.display());
}
