//! One Notes window: a Notes started while another runs hands its file (or nothing, to have the
//! window shown) to the one running and ends, so a file opened from a file manager goes to the
//! open window instead of a second one that couldn't open the vault (`app::vault_lock`). The
//! running one listens on a local TCP port, named with a secret in `<NOTES_HOME>/instance`
//! (readable only by its user); a Notes that finds nothing listening there starts as usual.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use crate::app::State;
use crate::net::Poster;

/// The port this Notes listens on, once it does.
static PORT: OnceLock<u16> = OnceLock::new();

fn file() -> PathBuf {
    crate::prefs::home().join("instance")
}

/// Hands `path` (made absolute here: the running Notes has another working folder) to the Notes
/// already running. Returns whether one took it.
pub fn hand_over(path: Option<&Path>) -> bool {
    let Ok(text) = std::fs::read_to_string(file()) else { return false };
    let mut parts = text.split_whitespace();
    let (Some(port), Some(secret)) = (parts.next().and_then(|p| p.parse::<u16>().ok()), parts.next()) else { return false };
    let path = path.map(|p| std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()).to_string_lossy().into_owned()).unwrap_or_default();
    // One line each: a path can't hold a line break here.
    if path.contains(['\n', '\r']) {
        return false;
    }
    let Ok(mut stream) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(500)) else { return false };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    if write!(stream, "{secret}\n{path}\n").is_err() {
        return false;
    }
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).is_ok() && reply.trim() == "ok"
}

/// Listens for Notes started later ([`hand_over`]): their files open here, and the window comes
/// forward. Called once, by `main.rs` (and tests).
pub fn listen(st: &State) {
    let Ok(listener) = TcpListener::bind(("127.0.0.1", 0)) else { return };
    let Ok(addr) = listener.local_addr() else { return };
    let secret = uuid::Uuid::new_v4().simple().to_string();
    if write_private(&file(), &format!("{} {secret}\n", addr.port())).is_err() {
        return;
    }
    let _ = PORT.set(addr.port());
    let poster = st.net.poster();
    std::thread::Builder::new()
        .name("instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                take(stream, &secret, &poster);
            }
        })
        .ok();
}

/// One Notes handing over: its secret, then its path (empty for none).
fn take(stream: TcpStream, secret: &str, poster: &Poster) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut reader = BufReader::new(&stream);
    let (mut given, mut path) = (String::new(), String::new());
    if reader.read_line(&mut given).is_err() || given.trim_end() != secret || reader.read_line(&mut path).is_err() {
        return;
    }
    let path = path.trim_end_matches(['\n', '\r']).to_owned();
    poster.post(move |st| {
        if !path.is_empty() {
            st.open_path(PathBuf::from(path));
        }
        st.net.ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        st.net.ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    });
    let _ = (&stream).write_all(b"ok\n");
}

/// Lets go of `<NOTES_HOME>/instance` as Notes ends (when it still names this Notes).
pub fn forget() {
    let Some(port) = PORT.get() else { return };
    let ours = std::fs::read_to_string(file()).is_ok_and(|t| t.split_whitespace().next() == Some(port.to_string().as_str()));
    if ours {
        let _ = std::fs::remove_file(file());
    }
}

/// Written beside and moved over, readable only by its user (it holds the secret).
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)
}
