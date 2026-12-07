//! **Host on Wi-Fi**: a page, with the pages inside it, opened to people on the same network
//! through a link of its own (and its QR code, for phones). In a browser it's read live; in Notes
//! people join it and read or edit it with you, as chosen here. Each hosted page has its own port
//! and link, and reaches nothing else of the notes (`note_server::hosted`).

use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use egui::{Align, Color32, CornerRadius, Frame, Key, Layout, Margin, Rect, RichText, Sense, Stroke, Ui, vec2};
use egui_material_icons::icons::*;
use note_core::api::{Id, ShareRole};

use crate::app::State;
use crate::theme::{bold, font, mono};
use crate::ui::settings::parts;
use crate::ui::widgets;

pub struct HostDialog {
    pub page: Id,
    title: String,
    /// Who joins from Notes may do, for starting.
    role: ShareRole,
    /// This computer's address on the network, looked up when the dialog opened.
    ip: Option<IpAddr>,
    /// The link's QR code: the link it's for, its width in modules, and which are dark.
    qr: Option<(String, usize, Vec<bool>)>,
    /// The command letting the network through this computer's firewall, when it has one that
    /// turns away what it isn't told to let in.
    firewall: Option<String>,
}

impl HostDialog {
    pub fn new(st: &State, page: Id) -> HostDialog {
        let ip = crate::ui::settings::server::lan_ip();
        HostDialog { page, title: st.page_title(page), role: ShareRole::Viewer, ip, qr: None, firewall: firewall_command(ip) }
    }
}

/// With ufw on and dropping what no rule lets in (Ubuntu's default once enabled), phones wait and
/// then say "The request timed out": the command that lets this network reach `HOST_PORTS`.
/// Whether a rule already does isn't known (the rules need root to read).
fn firewall_command(ip: Option<IpAddr>) -> Option<String> {
    let enabled = std::fs::read_to_string("/etc/ufw/ufw.conf").ok()?.lines().any(|l| l.trim() == "ENABLED=yes");
    let drops = std::fs::read_to_string("/etc/default/ufw").ok()?.lines().any(|l| matches!(l.trim(), "DEFAULT_INPUT_POLICY=\"DROP\"" | "DEFAULT_INPUT_POLICY=\"REJECT\""));
    if !(enabled && drops) {
        return None;
    }
    let (first, last) = (crate::app::HOST_PORTS.start(), crate::app::HOST_PORTS.end());
    let routes = std::fs::read_to_string("/proc/net/route").unwrap_or_default();
    Some(match ip.and_then(|ip| subnet(&routes, ip)) {
        Some(net) => format!("sudo ufw allow from {net} to any port {first}:{last} proto tcp comment 'Notes hosting'"),
        None => format!("sudo ufw allow {first}:{last}/tcp comment 'Notes hosting'"),
    })
}

/// The network `ip` is on ("192.168.1.0/24"), from the kernel's routes (`/proc/net/route`:
/// addresses in hex, as the machine stores them).
fn subnet(routes: &str, ip: IpAddr) -> Option<String> {
    let IpAddr::V4(ip) = ip else { return None };
    let ip = u32::from(ip);
    let hex = |s: &str| u32::from_str_radix(s, 16).ok().map(|v| u32::from_be_bytes(v.to_le_bytes()));
    routes.lines().skip(1).filter_map(|line| {
        let fields: Vec<&str> = line.split_whitespace().collect();
        let (net, mask) = (hex(fields.get(1)?)?, hex(fields.get(7)?)?);
        (mask != 0 && ip & mask == net).then_some((mask.count_ones(), net))
    }).max().map(|(bits, net)| format!("{}/{bits}", Ipv4Addr::from(net)))
}

/// The modules of `text`'s QR code, row by row.
fn qr_modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let code = qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M).ok()?;
    let colors = code.to_colors();
    Some((code.width(), colors.into_iter().map(|c| c == qrcode::Color::Dark).collect()))
}

/// Draws a QR code on white, with the quiet border scanners need.
fn draw_qr(ui: &mut Ui, width: usize, dark: &[bool], size: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(6), Color32::WHITE);
    let quiet = 3.0;
    let cell = size / (width as f32 + quiet * 2.0);
    let origin = rect.min + vec2(cell * quiet, cell * quiet);
    for y in 0..width {
        for x in 0..width {
            if dark[y * width + x] {
                let min = origin + vec2(x as f32 * cell, y as f32 * cell);
                // A hair over a cell, so neighbours meet without seams.
                painter.rect_filled(Rect::from_min_size(min, vec2(cell + 0.4, cell + 0.4)), CornerRadius::ZERO, Color32::BLACK);
            }
        }
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let Some(d) = &mut st.ui.host else { return };
    let p = st.palette;
    let page = d.page;
    let hosted = st.hosting.get(&page);
    let mut close = false;
    let mut start: Option<ShareRole> = None;
    let mut role_change: Option<ShareRole> = None;
    let mut stop = false;
    let mut copy: Option<String> = None;
    let mut open_link: Option<String> = None;
    let link = hosted.map(|h| h.link(d.ip.unwrap_or(IpAddr::from([127, 0, 0, 1]))));
    if let Some(link) = &link
        && d.qr.as_ref().is_none_or(|(l, ..)| l != link)
    {
        d.qr = qr_modules(link).map(|(w, m)| (link.clone(), w, m));
    }
    let modal = egui::Modal::new(egui::Id::unique("host")).frame(widgets::dialog_frame(ui)).show(ui.ctx(), |ui| {
        ui.set_width(500.0);
        ui.horizontal(|ui| {
            ui.label(ICON_WIFI_TETHERING.rich_text().size(20.0).color(if hosted.is_some() { p.accent } else { p.muted }));
            ui.label(RichText::new(format!("Host \u{201c}{}\u{201d} on Wi-Fi", d.title)).font(bold(16.0)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if widgets::icon_button(ui, ICON_CLOSE, "Close", &p).clicked() {
                    close = true;
                }
            });
        });
        ui.add_space(4.0);
        ui.label(RichText::new("People on the same Wi-Fi who have the link can open this page and the pages inside it, and nothing else in your notes.").font(font(13.0)).color(p.muted));
        ui.add_space(14.0);
        let current = hosted.map(note_server::hosted::Hosted::role).unwrap_or(d.role);
        ui.horizontal(|ui| {
            ui.label(RichText::new("People who join from Notes").font(font(13.5)).color(p.text));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(picked) = parts::segmented(ui, &p, current, &[(ShareRole::Editor, ICON_EDIT, "Can edit"), (ShareRole::Viewer, ICON_VISIBILITY, "Can view")]) {
                    if hosted.is_some() {
                        role_change = Some(picked);
                    } else {
                        d.role = picked;
                    }
                }
            });
        });
        ui.label(RichText::new("In a browser the page is read-only. Changes show up there as they're made.").font(font(12.0)).color(p.faint));
        ui.add_space(14.0);
        let Some(hosted) = hosted else {
            if widgets::primary_button(ui, "Start hosting", &p, true).clicked() {
                start = Some(d.role);
            }
            return;
        };
        let link = link.clone().unwrap_or_default();
        Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                if let Some((_, width, dark)) = &d.qr {
                    draw_qr(ui, *width, dark, 132.0);
                    ui.add_space(14.0);
                }
                ui.vertical(|ui| {
                    ui.label(RichText::new("Link").font(font(12.5)).color(p.muted));
                    ui.add(egui::Label::new(RichText::new(&link).font(mono(13.5)).color(p.text)).wrap());
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if parts::card_button(ui, &p, format!("{}  Copy link", ICON_CONTENT_COPY.codepoint)).clicked() {
                            copy = Some(link.clone());
                        }
                        if parts::card_button(ui, &p, format!("{}  Open", ICON_OPEN_IN_NEW.codepoint)).on_hover_text("See what others see, in your browser").clicked() {
                            open_link = Some(link.clone());
                        }
                    });
                    ui.add_space(6.0);
                    let how = if d.ip.is_some() {
                        "Scan the code with a phone's camera, or send the link. In Notes, people choose Connect to a server and paste it."
                    } else {
                        "This computer doesn't seem to be on a network right now: the link works on this computer only until it is."
                    };
                    ui.add(egui::Label::new(RichText::new(how).font(font(12.0)).color(p.muted)).wrap());
                });
            });
        });
        if let Some(command) = &d.firewall {
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new("If phones and other computers can't open it (\u{201c}The request timed out\u{201d}), this computer's firewall is turning them away. To let your network in, run this once in a terminal:").font(font(12.0)).color(p.muted)).wrap());
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if parts::card_button(ui, &p, format!("{}  Copy", ICON_CONTENT_COPY.codepoint)).clicked() {
                    copy = Some(command.clone());
                }
                ui.add(egui::Label::new(RichText::new(command).font(mono(12.0)).color(p.text)).wrap());
            });
        }
        ui.add_space(12.0);
        let guests = hosted.guests();
        let readers = hosted.readers();
        let here = match (guests.is_empty(), readers) {
            (true, 0) => "No one has opened it yet.".to_owned(),
            (true, n) => format!("{} reading in a browser.", plural(n, "person", "people")),
            (false, 0) => format!("In Notes: {}.", guests.join(", ")),
            (false, n) => format!("In Notes: {}. {} reading in a browser.", guests.join(", "), plural(n, "person", "people")),
        };
        ui.horizontal(|ui| {
            ui.label(ICON_GROUP.rich_text().size(16.0).color(p.muted));
            ui.add(egui::Label::new(RichText::new(here).font(font(13.0)).color(p.text)).wrap());
        });
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if parts::danger(ui, &p, "Stop hosting", true).clicked() {
                stop = true;
            }
            ui.add_space(8.0);
            ui.label(RichText::new("Hosting also stops when Notes closes.").font(font(12.0)).color(p.faint));
        });
        // Who's here changes without anything else happening.
        ui.ctx().request_repaint_after(Duration::from_secs(1));
    });
    if modal.should_close() || ui.input(|i| i.key_pressed(Key::Escape)) {
        close = true;
    }
    if let Some(role) = start {
        st.start_hosting(page, role);
    }
    if let Some(role) = role_change {
        st.set_hosting_role(page, role);
    }
    if stop {
        st.stop_hosting(page);
        st.toast("Stopped hosting the page");
    }
    if let Some(text) = copy {
        st.toast(if text.starts_with("sudo") { "Command copied" } else { "Link copied" });
        ui.ctx().copy_text(text);
    }
    if let Some(link) = open_link
        && let Err(e) = webbrowser::open(&link)
    {
        st.error(format!("Couldn't open the browser: {e}"));
    }
    if close {
        st.ui.host = None;
    }
}

/// The small button on a hosted page's top bar, which opens this dialog.
pub fn badge(ui: &mut Ui, st: &mut State, page: Id) {
    if !st.hosting.contains_key(&page) {
        return;
    }
    let p = st.palette;
    let text = RichText::new(format!("{}  On Wi-Fi", ICON_WIFI_TETHERING.codepoint)).font(font(13.0)).color(p.accent);
    let resp = ui.add(egui::Button::new(text).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, p.accent.gamma_multiply(0.45)))).on_hover_text("This page is hosted on the Wi-Fi");
    if resp.clicked() {
        st.ui.host = Some(HostDialog::new(st, page));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_network_comes_from_the_kernels_routes() {
        let routes = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\nwlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0\ndocker0\t000011AC\t00000000\t0001\t0\t0\t0\t0000FFFF\t0\t0\t0\nwlan0\t0001A8C0\t00000000\t0001\t0\t0\t600\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(subnet(routes, IpAddr::from([192, 168, 1, 101])).as_deref(), Some("192.168.1.0/24"), "not the default route");
        assert_eq!(subnet(routes, IpAddr::from([10, 0, 0, 5])), None);
    }
}
