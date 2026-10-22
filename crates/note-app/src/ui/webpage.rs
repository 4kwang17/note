//! The Webpage view: a generated webpage in `WEBPAGE/`, now the study site (served on this computer at
//! http://localhost:8080/) shown inside the window by the system's web view (WebView2 on
//! Windows, WKWebView on macOS), laid over the main area. When nothing answers there, Notes
//! starts the site's `serve.py` (found by [`crate::open_with::study_site_dir`]) and stops it
//! when it quits. `NOTES_WEBPAGE` names another address.

use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use egui::{Align, Layout, Rect, RichText, Sense, Ui, UiBuilder};
use egui_material_icons::icons::*;

use crate::app::State;
use crate::open_with::study_site_dir;
use crate::theme::{bold, font};
use crate::ui::widgets;

/// Where the study site's `serve.py` answers.
const DEFAULT_URL: &str = "http://localhost:8080/";
/// How often the address is tried while nothing answers there, and while a server Notes
/// started is coming up.
const RETRY: Duration = Duration::from_secs(2);
const RETRY_STARTING: Duration = Duration::from_millis(300);
/// How long a server Notes started gets to answer before the view says nothing does.
const STARTING: Duration = Duration::from_secs(15);
const PYTHON: &str = if cfg!(windows) { "python" } else { "python3" };

/// The address the view shows.
pub fn url() -> String {
    std::env::var("NOTES_WEBPAGE").unwrap_or_else(|_| DEFAULT_URL.into())
}

#[derive(Default)]
pub struct WebpageState {
    /// Whether something answers at the address, as last tried.
    up: Option<bool>,
    trying: bool,
    tried: Option<Instant>,
    /// Whether Notes already tried starting the site's server (once, until "Try again").
    started: bool,
    /// The site's server, when Notes started it, and when.
    server: Option<(Child, Instant)>,
    /// Why the server couldn't be started, or stopped.
    problem: Option<String>,
    /// Where the web view goes this frame (points); unset when it isn't shown.
    area: Option<Rect>,
    /// The web view couldn't be made (no window, or none on this system).
    no_view: bool,
    reload: bool,
    #[cfg(any(windows, target_os = "macos"))]
    view: Option<View>,
}

#[cfg(any(windows, target_os = "macos"))]
struct View {
    view: wry::WebView,
    _context: wry::WebContext,
    /// Where it was put (and the scale then), unset while hidden.
    shown: Option<(Rect, f32)>,
}

impl WebpageState {
    /// Whether something answers at the address (`None` before the first try).
    pub fn is_up(&self) -> Option<bool> {
        self.up
    }

    /// Whether Notes is running the site's server.
    pub fn runs_server(&self) -> bool {
        self.server.is_some()
    }

    /// Stops the site's server if Notes started it.
    pub fn stop_server(&mut self) {
        if let Some((mut child, _)) = self.server.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for WebpageState {
    fn drop(&mut self) {
        self.stop_server();
    }
}

pub fn show(ui: &mut Ui, st: &mut State) {
    check(st);
    let p = st.palette;
    let url = url();
    widgets::top_bar(ui, st, |ui, st| {
        ui.label(ICON_LANGUAGE.rich_text().size(16.0).color(p.muted));
        ui.label(RichText::new("Webpage").font(font(13.5)).color(p.text));
        ui.add_space(8.0);
        ui.label(RichText::new(&url).font(font(12.5)).color(p.faint));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(6.0);
            if widgets::icon_button(ui, ICON_OPEN_IN_NEW, "Open in browser", &p).clicked() {
                open_in_browser(st, &url);
            }
            if widgets::icon_button(ui, ICON_REFRESH, "Reload", &p).clicked() {
                st.ui.webpage.reload = true;
                st.ui.webpage.tried = None;
            }
        });
    });
    let rect = ui.available_rect_before_wrap();
    ui.allocate_rect(rect, Sense::hover());
    // Dialogs over the main area would be under the web view.
    let covered = st.ui.search.is_some() || st.ui.confirm.is_some() || st.ui.share.is_some() || st.ui.import.is_some();
    let w = &st.ui.webpage;
    if w.up == Some(true) && !w.no_view {
        if !covered {
            st.ui.webpage.area = Some(rect);
        }
        return;
    }
    let starting = w.server.as_ref().is_some_and(|(_, at)| at.elapsed() < STARTING);
    let mut ui = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Center)));
    ui.add_space(96.0);
    if w.up.is_none() || (w.up == Some(false) && starting) {
        ui.spinner();
        if starting {
            ui.add_space(6.0);
            ui.label(RichText::new("Starting the study site…").size(13.0).color(p.muted));
        }
        return;
    }
    ui.label(ICON_LANGUAGE.rich_text().size(40.0).color(p.faint));
    ui.add_space(6.0);
    if w.up == Some(true) {
        ui.label(RichText::new("The page can't be shown inside Notes here").font(bold(16.0)).color(p.muted));
        ui.add_space(8.0);
        if ui.button("Open in browser").clicked() {
            open_in_browser(st, &url);
        }
        return;
    }
    ui.label(RichText::new(format!("Nothing answers at {url}")).font(bold(16.0)).color(p.muted));
    let hint = match (&w.problem, study_site_dir()) {
        (Some(problem), _) => problem.clone(),
        (None, Some(_)) if w.server.is_some() => "The study site's server was started but doesn't answer yet.".into(),
        (None, _) => "Start the study site (python serve.py in WEBPAGE/study-site/) to see it here.".into(),
    };
    ui.label(RichText::new(hint).size(13.0).color(p.muted));
    ui.add_space(8.0);
    if ui.button("Try again").clicked() {
        let w = &mut st.ui.webpage;
        w.started = false;
        w.problem = None;
        w.tried = None;
    }
}

/// Tries the address (off the UI thread) when it's due, and notices a server Notes started
/// stopping (the site isn't built, the port is taken…).
fn check(st: &mut State) {
    let w = &mut st.ui.webpage;
    if let Some((child, _)) = &mut w.server
        && let Ok(Some(status)) = child.try_wait()
    {
        let said = std::fs::read_to_string(log_path()).ok().and_then(|s| s.lines().rev().find(|l| !l.trim().is_empty()).map(str::to_owned));
        w.problem = Some(match said {
            Some(said) => format!("The study site's server stopped: {said}"),
            None => format!("The study site's server stopped ({status})."),
        });
        w.server = None;
    }
    let every = if w.server.is_some() { RETRY_STARTING } else { RETRY };
    let due = w.tried.is_none() || (w.up != Some(true) && w.tried.is_some_and(|t| t.elapsed() >= every));
    let (busy, waiting) = (w.trying || !due, w.up != Some(true));
    if waiting {
        st.ctx().request_repaint_after(every);
    }
    if busy {
        return;
    }
    st.ui.webpage.trying = true;
    let url = url();
    st.net.spawn(async move { tokio::task::spawn_blocking(move || answers(&url)).await.unwrap_or(false) }, |st, up| {
        let w = &mut st.ui.webpage;
        w.trying = false;
        w.tried = Some(Instant::now());
        w.up = Some(up);
        if !up && w.server.is_none() && !w.started {
            w.start_server();
        }
    });
}

impl WebpageState {
    /// Starts the study site's `serve.py` on this computer only, at the address's port, when
    /// the address is on this computer and the site is found.
    fn start_server(&mut self) {
        self.started = true;
        let url = url();
        let (Some(dir), Some((host, port))) = (study_site_dir(), host_port(&url)) else { return };
        if !matches!(host.as_str(), "localhost" | "127.0.0.1") {
            return;
        }
        let log = log_path();
        if let Some(parent) = log.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let errors = std::fs::File::create(&log).map(Stdio::from).unwrap_or_else(|_| Stdio::null());
        let mut cmd = Command::new(PYTHON);
        // The site's character voices are Notes' voice server; it starts it when Notes hasn't.
        cmd.args(["serve.py", "--host", "127.0.0.1", "--port", &port.to_string(), "--no-qr"]).env("NOTES_VOICE_DIR", crate::open_with::voice_dir()).current_dir(&dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(errors);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        match cmd.spawn() {
            Ok(child) => self.server = Some((child, Instant::now())),
            Err(e) => self.problem = Some(format!("Couldn't start the study site ({PYTHON} serve.py in {}): {e}", dir.display())),
        }
    }
}

/// What the site's server last wrote to its error output.
fn log_path() -> PathBuf {
    crate::prefs::home().join("study-site.log")
}

/// The host and port of an `http://` address.
pub fn host_port(url: &str) -> Option<(String, u16)> {
    let rest = url.strip_prefix("http://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => (host, port.parse().ok()?),
        None => (authority, 80),
    };
    (!host.is_empty()).then(|| (host.to_owned(), port))
}

/// Whether something takes connections at the address.
fn answers(url: &str) -> bool {
    let Some((host, port)) = host_port(url) else { return false };
    let Ok(addrs) = (host.as_str(), port).to_socket_addrs() else { return false };
    addrs.into_iter().any(|a| TcpStream::connect_timeout(&a, Duration::from_millis(300)).is_ok())
}

fn open_in_browser(st: &mut State, url: &str) {
    if let Err(e) = webbrowser::open(url) {
        st.error(format!("Couldn't open {url}: {e}"));
    }
}

/// Puts the web view where [`show`] left room for it this frame (making it the first time),
/// or hides it. Runs after the frame is drawn.
#[cfg(any(windows, target_os = "macos"))]
pub fn place(st: &mut State, frame: &eframe::Frame) {
    let ppp = st.ctx().pixels_per_point();
    let clicked = st.ctx().input(|i| i.pointer.any_pressed());
    let w = &mut st.ui.webpage;
    let area = w.area.take();
    if w.view.is_none() {
        let Some(rect) = area.filter(|_| !w.no_view) else { return };
        let mut context = wry::WebContext::new(Some(crate::prefs::home().join("webview")));
        let made = wry::WebViewBuilder::new_with_web_context(&mut context).with_url(url()).with_bounds(bounds(rect, ppp)).build_as_child(frame);
        match made {
            Ok(view) => w.view = Some(View { view, _context: context, shown: Some((rect, ppp)) }),
            Err(e) => {
                tracing::warn!("no web view: {e}");
                w.no_view = true;
            }
        }
        w.reload = false;
        return;
    }
    let Some(v) = &mut w.view else { return };
    let at = area.map(|r| (r, ppp));
    if at != v.shown {
        match at {
            Some((rect, ppp)) => {
                let _ = v.view.set_bounds(bounds(rect, ppp));
                if v.shown.is_none() {
                    let _ = v.view.set_visible(true);
                }
            }
            None => {
                let _ = v.view.set_visible(false);
                let _ = v.view.focus_parent();
            }
        }
        v.shown = at;
    }
    if std::mem::take(&mut w.reload) {
        let _ = v.view.reload();
    }
    // A click elsewhere in the window gives the keyboard back to Notes.
    if clicked && at.is_some() {
        let _ = v.view.focus_parent();
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn place(st: &mut State, _frame: &eframe::Frame) {
    if st.ui.webpage.area.take().is_some() {
        st.ui.webpage.no_view = true;
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn bounds(rect: Rect, ppp: f32) -> wry::Rect {
    use wry::dpi::{PhysicalPosition, PhysicalSize};
    let px = |v: f32| (v * ppp).round();
    wry::Rect {
        position: PhysicalPosition::new(px(rect.left()) as i32, px(rect.top()) as i32).into(),
        size: PhysicalSize::new(px(rect.width()).max(1.0) as u32, px(rect.height()).max(1.0) as u32).into(),
    }
}

#[cfg(test)]
mod tests {
    use super::host_port;

    #[test]
    fn host_and_port_of_an_address() {
        assert_eq!(host_port("http://localhost:8080/"), Some(("localhost".into(), 8080)));
        assert_eq!(host_port("http://127.0.0.1:9000/#/u/os"), Some(("127.0.0.1".into(), 9000)));
        assert_eq!(host_port("http://example.com/path"), Some(("example.com".into(), 80)));
        assert_eq!(host_port("https://example.com/"), None);
        assert_eq!(host_port("http://:80/"), None);
    }
}
