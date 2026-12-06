//! Which server the app uses, letting other devices on the network join the built-in one,
//! and the account signed in.

use std::net::{IpAddr, SocketAddr, UdpSocket};

use egui::{CornerRadius, Frame, Margin, RichText, Stroke, Ui};
use egui_material_icons::MaterialIcon;
use egui_material_icons::icons::*;

use super::parts;
use crate::app::State;
use crate::prefs::ServerChoice;
use crate::theme::{Palette, bold, font, mono};

/// This computer's address on the local network, looked up once per visit.
#[derive(Default)]
pub struct Network {
    lan: Option<Option<IpAddr>>,
}

impl Network {
    pub fn lan_ip(&mut self) -> Option<IpAddr> {
        *self.lan.get_or_insert_with(lan_ip)
    }
}

/// The address other devices reach this computer at: the one it would use to go out to the
/// internet. Connecting a UDP socket only picks a route; nothing is sent. `NOTES_LAN_IP`
/// stands in for it (tests and screenshots).
pub fn lan_ip() -> Option<IpAddr> {
    if let Some(ip) = std::env::var("NOTES_LAN_IP").ok().and_then(|ip| ip.parse().ok()) {
        return Some(ip);
    }
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    let ip = socket.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

/// The address to give people for the built-in server.
pub fn share_address(ip: IpAddr, port: u16) -> String {
    format!("http://{}", SocketAddr::new(ip, port))
}

pub fn show(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    if let Some(path) = st.vault_path() {
        vault(ui, st, &path);
        return;
    }
    if st.is_guest() {
        guest(ui, st);
        return;
    }
    parts::title(ui, &p, "Server & account", "Where your notes are kept, and the account you're signed in with.");

    parts::group(ui, &p, "Server");
    if st.prefs.server == ServerChoice::Local {
        let folder = crate::prefs::local_data_dir().display().to_string();
        server_card(ui, &p, ICON_LAPTOP_MAC, "On this computer", "The server built into Notes. Your notes are kept in:", Some(&folder));
        sharing(ui, st);
        let mut moving = false;
        parts::row(ui, &p, "Move to a vault", "Copies this workspace's pages, files, calendar and health logs into a folder of Markdown files, and opens it.", |ui| {
            moving = parts::button(ui, format!("{}  Move…", ICON_DRIVE_FILE_MOVE.codepoint), st.workspace.is_some()).clicked();
        });
        if moving && let Some(dir) = rfd::FileDialog::new().set_title("Choose an empty folder for the vault").pick_folder() {
            st.move_to_vault(dir);
        }
    } else {
        let base = st.net.api.base();
        let host = base.trim_start_matches("http://").trim_start_matches("https://").to_owned();
        server_card(ui, &p, ICON_CLOUD, &host, "A Notes server you connect to over the network.", None);
    }
    let mut change = false;
    parts::row(ui, &p, "Use a different server", "Signs you out here, then lets you pick another server or the one built into Notes.", |ui| {
        change = parts::button(ui, format!("{}  Change server", ICON_SWAP_HORIZ.codepoint), true).clicked();
    });

    parts::group(ui, &p, "Account");
    let email = st.me.as_ref().map(|u| u.email.clone()).unwrap_or_default();
    let mut sign_out = false;
    parts::row(ui, &p, "Signed in as", email.as_str(), |ui| {
        sign_out = parts::button(ui, format!("{}  Sign out", ICON_LOGOUT.codepoint), true).clicked();
    });
    if change {
        st.change_server();
    } else if sign_out {
        st.sign_out();
    }
}

/// Where the vault is, and switching to another.
fn vault(ui: &mut Ui, st: &mut State, path: &std::path::Path) {
    let p = st.palette;
    parts::title(ui, &p, "Vault", "Your notes are Markdown files in a folder. Other apps can open and change them too.");
    let folder = crate::ui::welcome::short_path(path);
    server_card(ui, &p, ICON_FOLDER, path.file_name().and_then(|n| n.to_str()).unwrap_or("Vault"), "Pages, files, the calendar and health logs are kept in:", Some(&folder));
    let (mut reveal, mut other, mut close) = (false, false, false);
    let manager = crate::ui::sidebar::file_manager();
    parts::row(ui, &p, "Show the folder", format!("Open it in {manager}. Put it in iCloud Drive, Dropbox or a git repository to keep it on other computers too."), |ui| {
        reveal = parts::button(ui, format!("{}  Show in {manager}", ICON_FOLDER_OPEN.codepoint), true).clicked();
    });
    parts::row(ui, &p, "Open another vault", "Closes this one, then opens another folder of notes.", |ui| {
        other = parts::button(ui, format!("{}  Open…", ICON_SWAP_HORIZ.codepoint), true).clicked();
    });
    parts::row(ui, &p, "Close vault", "Back to the start screen, to open or create a vault or connect to a server.", |ui| {
        close = parts::button(ui, format!("{}  Close", ICON_LOGOUT.codepoint), true).clicked();
    });
    parts::hint(ui, &p, format!("A cache of the vault, for search and links, is kept in {}. It can be deleted; the vault is read in again.", crate::ui::welcome::short_path(&crate::prefs::vault_cache_dir(path))));
    if reveal {
        crate::ui::sidebar::reveal(path);
    } else if other {
        if let Some(dir) = rfd::FileDialog::new().set_title("Open a folder as a vault").pick_folder()
            && let Err(e) = st.open_vault(dir)
        {
            st.error(format!("Couldn't open the vault: {e}"));
        }
    } else if close {
        st.close_vault();
    }
}

/// The page someone hosts, joined as a guest: whose it is, and leaving it.
fn guest(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    parts::title(ui, &p, "Hosted page", "A page someone is hosting on this Wi-Fi. It stays on their computer, and goes when they stop hosting it.");
    let address = st.net.api.base().trim_start_matches("http://").trim_start_matches("https://").to_owned();
    let about = format!("Hosted by {}", st.guest_host());
    server_card(ui, &p, ICON_WIFI_TETHERING, &st.guest_title(), &about, Some(&address));
    let name = st.me.as_ref().map(|u| u.display_name().to_owned()).unwrap_or_default();
    parts::row(ui, &p, "Your name", format!("The others see you as {name}."), |_| {});
    let mut leave = false;
    parts::row(ui, &p, "Leave", "Back to your own notes. You can join again with the link while it's hosted.", |ui| {
        leave = parts::button(ui, format!("{}  Leave", ICON_LOGOUT.codepoint), true).clicked();
    });
    if leave {
        st.leave_hosted(None);
    }
}

/// The server in use, as a card like the ones on the welcome screen.
fn server_card(ui: &mut Ui, p: &Palette, icon: MaterialIcon, title: &str, about: &str, detail: Option<&str>) {
    Frame::new().stroke(Stroke::new(1.0, p.border)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.label(icon.rich_text().size(26.0).color(p.muted));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(bold(15.0)).color(p.text));
                ui.label(RichText::new(about).font(font(12.5)).color(p.muted));
                if let Some(detail) = detail {
                    ui.add(egui::Label::new(RichText::new(detail).font(mono(12.0)).color(p.muted)).wrap());
                }
            });
        });
    });
    ui.add_space(14.0);
}

/// The switch letting other devices join, and the address they use.
fn sharing(ui: &mut Ui, st: &mut State) {
    let p = st.palette;
    let mut on = st.prefs.local_network;
    parts::row(
        ui,
        &p,
        "Let other devices on your network join",
        "People you invite (under Invites) can then join from their devices on the same Wi-Fi or network; no one else can create an account. Takes effect after you restart Notes.",
        |ui| {
            parts::switch(ui, &p, &mut on);
        },
    );
    if on != st.prefs.local_network {
        st.prefs.local_network = on;
        st.prefs.save();
    }
    let Some((shared, port)) = st.local.as_ref().map(|l| (l.addr.ip().is_unspecified(), l.addr.port())) else { return };
    if !on && !shared {
        return;
    }
    let ip = st.ui.settings.network.lan_ip();
    let mut copy = None;
    Frame::new().fill(p.code_bg).corner_radius(CornerRadius::same(8)).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let Some(ip) = ip else {
            ui.label(RichText::new("This computer doesn't seem to be on a network right now.").font(font(13.0)).color(p.muted));
            return;
        };
        let address = share_address(ip, port);
        ui.label(RichText::new("Address for other devices").font(font(12.5)).color(p.muted));
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&address).font(mono(15.0)).color(p.text));
            ui.add_space(6.0);
            if parts::card_button(ui, &p, format!("{}  Copy", ICON_CONTENT_COPY.codepoint)).clicked() {
                copy = Some(address.clone());
            }
        });
        let status = match (on, shared) {
            (true, true) => RichText::new("Others can join now: in Notes, they choose Connect to a server and enter this address.").color(p.muted),
            (true, false) => RichText::new("Restart Notes to start letting others join.").color(p.text),
            (false, _) => RichText::new("Others can still join until you restart Notes.").color(p.muted),
        };
        ui.label(status.font(font(12.5)));
    });
    if let Some(address) = copy {
        ui.ctx().copy_text(address);
        st.toast("Address copied");
    }
    ui.add_space(10.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn share_addresses() {
        assert_eq!(share_address(IpAddr::from([192, 168, 0, 12]), 7878), "http://192.168.0.12:7878");
        assert_eq!(share_address("fe80::1".parse().unwrap(), 7878), "http://[fe80::1]:7878");
    }
}
