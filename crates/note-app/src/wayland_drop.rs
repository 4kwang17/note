//! Files dropped on the window under Wayland, which winit doesn't report (it does on X11,
//! Windows and macOS). A thread listens for the drag on winit's own connection, on an event
//! queue of its own, and `fill` hands what it heard to egui as ordinary dropped files.
//! Forcing X11 instead would also drop files, but moves typing onto XIM, away from the
//! compositor's input methods.

use std::ffi::OsStr;
use std::io::Read;
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use raw_window_handle::{HasDisplayHandle, RawDisplayHandle};
use wayland_client::backend::{Backend, WaylandError};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::wl_registry::WlRegistry;
use wayland_client::protocol::wl_seat::WlSeat;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};

const URI_LIST: &str = "text/uri-list";
/// How long the thread waits for events before checking whether to stop.
const POLL_MS: i32 = 200;

/// What the drag did since the last frame.
#[derive(Default)]
struct Pending {
    hovering: bool,
    /// Where it is, in the surface's coordinates (the pointer isn't reported during a drag).
    over: Option<(f64, f64)>,
    /// It left the window without being dropped.
    left: bool,
    dropped: Vec<PathBuf>,
}

impl Pending {
    fn fill(&mut self, zoom: f32, raw: &mut egui::RawInput) {
        if let Some((x, y)) = self.over.take() {
            raw.events.push(egui::Event::PointerMoved(egui::pos2(x as f32 / zoom, y as f32 / zoom)));
        }
        if std::mem::take(&mut self.left) {
            raw.events.push(egui::Event::PointerGone);
        }
        if self.hovering {
            raw.hovered_files.push(egui::HoveredFile { path: None, mime: String::new() });
        }
        raw.dropped_files.extend(self.dropped.drain(..).map(|path| Arc::new(DroppedPath(path)) as _));
    }
}

#[derive(Debug)]
struct DroppedPath(PathBuf);

impl egui::DroppedFile for DroppedPath {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// The paths of a `text/uri-list`: its `file:` lines, percent-decoded.
fn parse_uri_list(list: &str) -> Vec<PathBuf> {
    list.lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let rest = line.strip_prefix("file://")?;
            let path = rest.strip_prefix("localhost").unwrap_or(rest);
            path.starts_with('/').then(|| PathBuf::from(OsStr::from_bytes(&percent_decode(path))))
        })
        .collect()
}

fn percent_decode(s: &str) -> Vec<u8> {
    let raw = s.as_bytes();
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        let hex = (raw[i] == b'%').then(|| raw.get(i + 1..i + 3)).flatten().and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(raw[i]);
                i += 1;
            }
        }
    }
    out
}

/// The listening thread, stopped before winit closes the connection it borrows.
pub struct Drops {
    pending: Arc<Mutex<Pending>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Drops {
    /// Starts listening when the window is on Wayland.
    pub fn start(cc: &eframe::CreationContext<'_>) -> Option<Drops> {
        let RawDisplayHandle::Wayland(handle) = cc.display_handle().ok()?.as_raw() else { return None };
        // SAFETY: winit's display lives until the app ends, and `stop` (from `on_exit`) ends
        // the thread first. A foreign display isn't closed with this backend.
        let backend = unsafe { Backend::from_foreign_display(handle.display.as_ptr().cast()) };
        let conn = Connection::from_backend(backend);
        let pending = Arc::new(Mutex::new(Pending::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let (ctx, shared, stopping) = (cc.egui_ctx.clone(), pending.clone(), stop.clone());
        let thread = std::thread::Builder::new().name("wayland-drops".into()).spawn(move || {
            if let Err(e) = listen(conn, ctx, shared, &stopping) {
                tracing::warn!("file drops stopped: {e}");
            }
        });
        Some(Drops { pending, stop, thread: thread.ok() })
    }

    /// Puts what the drag did into this frame's input.
    pub fn fill(&self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.fill(ctx.zoom_factor(), raw);
        }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn listen(conn: Connection, ctx: egui::Context, pending: Arc<Mutex<Pending>>, stop: &AtomicBool) -> Result<(), String> {
    let (globals, mut queue) = registry_queue_init::<Listener>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let manager: WlDataDeviceManager = globals.bind(&qh, 1..=3, ()).map_err(|e| e.to_string())?;
    let seat: WlSeat = globals.bind(&qh, 1..=1, ()).map_err(|e| e.to_string())?;
    let _device = manager.get_data_device(&seat, &qh, ());
    let mut listener = Listener { conn: conn.clone(), ctx, pending, offer: None };
    while !stop.load(Ordering::Relaxed) {
        queue.dispatch_pending(&mut listener).map_err(|e| e.to_string())?;
        ok_if_busy(conn.flush())?;
        let Some(guard) = queue.prepare_read() else { continue };
        let mut fd = libc::pollfd { fd: guard.connection_fd().as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd, which outlives the call.
        if unsafe { libc::poll(&mut fd, 1, POLL_MS) } > 0 {
            ok_if_busy(guard.read().map(|_| ()))?;
        }
    }
    Ok(())
}

fn ok_if_busy(res: Result<(), WaylandError>) -> Result<(), String> {
    match res {
        Err(WaylandError::Io(e)) if e.kind() == std::io::ErrorKind::WouldBlock => Ok(()),
        other => other.map_err(|e| e.to_string()),
    }
}

struct Listener {
    conn: Connection,
    ctx: egui::Context,
    pending: Arc<Mutex<Pending>>,
    /// The offer of the drag over the window, when it has files.
    offer: Option<WlDataOffer>,
}

impl Listener {
    fn change(&self, f: impl FnOnce(&mut Pending)) {
        if let Ok(mut pending) = self.pending.lock() {
            f(&mut pending);
        }
        self.ctx.request_repaint();
    }

    /// Reads the dropped paths off the thread: the sender may answer only after other events.
    fn receive(&self, offer: WlDataOffer) {
        let Ok((mut reader, writer)) = std::io::pipe() else { return };
        offer.receive(URI_LIST.to_owned(), writer.as_fd());
        drop(writer);
        let _ = self.conn.flush();
        let (conn, ctx, pending) = (self.conn.clone(), self.ctx.clone(), self.pending.clone());
        std::thread::spawn(move || {
            let mut list = String::new();
            let read = reader.read_to_string(&mut list);
            if offer.version() >= 3 {
                offer.finish();
            }
            offer.destroy();
            let _ = conn.flush();
            if read.is_ok()
                && let Ok(mut pending) = pending.lock()
            {
                pending.dropped.extend(parse_uri_list(&list));
            }
            ctx.request_repaint();
        });
    }
}

/// Whether an offer has files.
#[derive(Default)]
struct OfferFiles(AtomicBool);

impl Dispatch<WlDataOffer, OfferFiles> for Listener {
    fn event(_: &mut Self, _: &WlDataOffer, event: wl_data_offer::Event, files: &OfferFiles, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_data_offer::Event::Offer { mime_type } = event
            && mime_type == URI_LIST
        {
            files.0.store(true, Ordering::Relaxed);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for Listener {
    fn event(st: &mut Self, _: &WlDataDevice, event: wl_data_device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
        match event {
            wl_data_device::Event::Enter { serial, x, y, id: Some(offer), .. } => {
                if !offer.data::<OfferFiles>().is_some_and(|files| files.0.load(Ordering::Relaxed)) {
                    offer.accept(serial, None);
                    offer.destroy();
                    return;
                }
                offer.accept(serial, Some(URI_LIST.to_owned()));
                if offer.version() >= 3 {
                    offer.set_actions(DndAction::Copy | DndAction::Move, DndAction::Copy);
                }
                st.offer = Some(offer);
                st.change(|p| {
                    p.hovering = true;
                    p.left = false;
                    p.over = Some((x, y));
                });
            }
            wl_data_device::Event::Motion { x, y, .. } if st.offer.is_some() => st.change(|p| p.over = Some((x, y))),
            wl_data_device::Event::Leave => {
                // After a drop too, with the offer already taken: the place stays for the drop.
                if let Some(offer) = st.offer.take() {
                    offer.destroy();
                    st.change(|p| {
                        p.hovering = false;
                        p.left = true;
                        p.over = None;
                    });
                }
            }
            wl_data_device::Event::Drop => {
                if let Some(offer) = st.offer.take() {
                    st.change(|p| p.hovering = false);
                    st.receive(offer);
                }
            }
            // The clipboard's offers come here too; the app reads the clipboard elsewhere.
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(Listener, WlDataDevice, [wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, OfferFiles::default())]);
}

impl Dispatch<WlRegistry, GlobalListContents> for Listener {
    fn event(_: &mut Self, _: &WlRegistry, _: <WlRegistry as Proxy>::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlSeat, ()> for Listener {
    fn event(_: &mut Self, _: &WlSeat, _: <WlSeat as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

impl Dispatch<WlDataDeviceManager, ()> for Listener {
    fn event(_: &mut Self, _: &WlDataDeviceManager, _: <WlDataDeviceManager as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_lists_become_paths() {
        let list = "# a comment\r\nfile:///home/kim/My%20Paper.pdf\r\nfile://localhost/tmp/a.png\r\nhttps://example.com/b.png\r\nfile://otherhost/c.png\r\nfile:///tmp/%EC%82%AC%EC%A7%84.png\r\nfile:///tmp/100%.txt\r\n";
        let got = parse_uri_list(list);
        let want = ["/home/kim/My Paper.pdf", "/tmp/a.png", "/tmp/사진.png", "/tmp/100%.txt"].map(PathBuf::from);
        assert_eq!(got, want);
    }

    #[test]
    fn a_drag_reaches_egui_as_hovered_then_dropped_files() {
        let mut pending = Pending { hovering: true, over: Some((200.0, 100.0)), ..Default::default() };
        let mut raw = egui::RawInput::default();
        pending.fill(2.0, &mut raw);
        assert_eq!(raw.hovered_files.len(), 1);
        assert!(raw.dropped_files.is_empty());
        assert!(matches!(raw.events.as_slice(), [egui::Event::PointerMoved(p)] if *p == egui::pos2(100.0, 50.0)), "{:?}", raw.events);

        pending.hovering = false;
        pending.dropped.push(PathBuf::from("/tmp/a.png"));
        let mut raw = egui::RawInput::default();
        pending.fill(1.0, &mut raw);
        assert!(raw.hovered_files.is_empty());
        assert_eq!(raw.dropped_files[0].path(), Path::new("/tmp/a.png"));
        assert!(raw.events.is_empty(), "the place stays for the drop");

        pending.left = true;
        let mut raw = egui::RawInput::default();
        pending.fill(1.0, &mut raw);
        assert!(matches!(raw.events.as_slice(), [egui::Event::PointerGone]));
        assert!(raw.dropped_files.is_empty(), "given once");
    }
}
