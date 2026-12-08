//! Setting the voices up from **Settings → Voice → Set up** (a fresh copy of Notes has `voice/`
//! but not its Python): uv (found on the computer, or installed into `voice/.uv/`), a Python 3.11
//! environment in `voice/.venv/`, PyTorch (CUDA's build when an NVIDIA GPU answers), the packages
//! in `requirements.txt`, Qwen3-TTS, then the models (`download.py`). Each step is a program run
//! in turn on a thread of the setup's own; their output goes to `voice-setup.log` and its last
//! line to the settings. Until the last step ends, `.venv/setup-unfinished` says the environment
//! isn't ready ([`unfinished`]), so a setup cut off (cancelled, failed, Notes quit) is offered
//! again rather than started, and running it again picks up where it was (uv and the downloads
//! skip what they have).

use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// In `.venv/` while a setup hasn't finished.
const UNFINISHED: &str = "setup-unfinished";

/// The steps, as the settings name them.
pub const STEPS: [&str; 6] = ["Getting uv", "Making the Python environment", "Installing PyTorch", "Installing the voice packages", "Installing Qwen3-TTS", "Downloading the voice models"];

/// Where a setup is.
#[derive(Clone, Debug, Default)]
pub struct Progress {
    /// Index into [`STEPS`].
    pub step: usize,
    /// The last line the step's program wrote.
    pub line: String,
    /// Ended: fine, or why not.
    pub done: Option<Result<(), String>>,
}

/// A setup running in the background; dropping it stops it.
pub struct Setup {
    progress: Arc<Mutex<Progress>>,
    cancel: Arc<AtomicBool>,
}

impl Setup {
    /// Starts setting the voices up in `dir`, writing what the steps say to `log`; `wake` is
    /// called when there's news (a line, the end).
    pub fn start(dir: PathBuf, log: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Setup {
        let progress = Arc::new(Mutex::new(Progress::default()));
        let cancel = Arc::new(AtomicBool::new(false));
        let (p, c) = (progress.clone(), cancel.clone());
        let wake = Arc::new(wake);
        std::thread::spawn(move || {
            let result = run(&dir, &log, &p, &c, &*wake);
            p.lock().expect("progress").done = Some(result);
            wake();
        });
        Setup { progress, cancel }
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().expect("progress").clone()
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Drop for Setup {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// `dir`'s environment was made by a setup that hasn't finished.
pub fn unfinished(dir: &Path) -> bool {
    dir.join(".venv").join(UNFINISHED).exists()
}

/// The environment's Python.
pub fn venv_python(dir: &Path) -> PathBuf {
    if cfg!(windows) { dir.join(".venv").join("Scripts").join("python.exe") } else { dir.join(".venv").join("bin").join("python") }
}

fn run(dir: &Path, log: &Path, progress: &Mutex<Progress>, cancel: &AtomicBool, wake: &(dyn Fn() + Send + Sync)) -> Result<(), String> {
    if !dir.join("server.py").is_file() || !dir.join("requirements.txt").is_file() {
        return Err(format!("{} isn't Notes' voice folder (it has no server.py and requirements.txt). It comes with Notes: get Notes again with its voice folder.", dir.display()));
    }
    let log = Arc::new(Mutex::new(File::create(log).map_err(|e| format!("Couldn't write {}: {e}", log.display()))?));
    let python = venv_python(dir);
    let py = python.to_string_lossy().into_owned();
    let mut uv = find_uv(dir);
    for (step, what) in STEPS.iter().enumerate() {
        if cancel.load(Ordering::SeqCst) {
            return Err("Setup cancelled.".into());
        }
        *progress.lock().expect("progress") = Progress { step, ..Progress::default() };
        wake();
        let _ = writeln!(log.lock().expect("log"), "== {what}");
        let uv_cmd = |args: &[&str]| {
            let mut c = Command::new(uv.as_ref().expect("uv found"));
            c.args(args);
            c
        };
        let mut cmd = match step {
            0 if uv.is_some() => continue,
            0 => install_uv(dir),
            1 => uv_cmd(&["venv", "--python", "3.11", "--allow-existing", ".venv"]),
            2 if nvidia() => uv_cmd(&["pip", "install", "--python", &py, "torch", "torchaudio", "--index-url", "https://download.pytorch.org/whl/cu128"]),
            2 => uv_cmd(&["pip", "install", "--python", &py, "torch", "torchaudio"]),
            3 => uv_cmd(&["pip", "install", "--python", &py, "-r", "requirements.txt"]),
            // Its own requirements pin versions the rest doesn't work with.
            4 => uv_cmd(&["pip", "install", "--python", &py, "--no-deps", "qwen-tts==0.1.1", "accelerate==1.12.0", "sox", "onnxruntime"]),
            _ => {
                let mut c = Command::new(&python);
                c.arg("download.py").env("PYTHONUNBUFFERED", "1");
                c
            }
        };
        cmd.current_dir(dir).env("PATH", search_path(dir));
        run_step(cmd, what, &log, progress, cancel, wake)?;
        match step {
            0 => uv = Some(find_uv(dir).ok_or("uv was installed, but Notes can't find it.")?),
            1 => File::create(dir.join(".venv").join(UNFINISHED)).map(drop).map_err(|e| format!("Couldn't write in {}: {e}", dir.display()))?,
            _ => {}
        }
    }
    std::fs::remove_file(dir.join(".venv").join(UNFINISHED)).map_err(|e| format!("Couldn't finish the setup: {e}"))
}

/// Runs one step's program until it ends, or is cancelled.
fn run_step(mut cmd: Command, what: &str, log: &Arc<Mutex<File>>, progress: &Mutex<Progress>, cancel: &AtomicBool, wake: &(dyn Fn() + Send + Sync)) -> Result<(), String> {
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child: Child = cmd.spawn().map_err(|e| format!("{what}: couldn't start {} ({e}).", cmd.get_program().to_string_lossy()))?;
    let last = Arc::new(Mutex::new(String::new()));
    let readers: Vec<_> = [child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>), child.stderr.take().map(|e| Box::new(e) as Box<dyn Read + Send>)]
        .into_iter()
        .flatten()
        .map(|out| {
            let (log, last) = (log.clone(), last.clone());
            std::thread::spawn(move || lines(out, |line| {
                let _ = writeln!(log.lock().expect("log"), "{line}");
                *last.lock().expect("line") = line.to_owned();
            }))
        })
        .collect();
    let status = loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Setup cancelled.".into());
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(e) => return Err(format!("{what}: {e}")),
        }
        let line = last.lock().expect("line").clone();
        let mut p = progress.lock().expect("progress");
        if p.line != line {
            p.line = line;
            drop(p);
            wake();
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    for r in readers {
        let _ = r.join();
    }
    if status.success() {
        return Ok(());
    }
    let line = last.lock().expect("line").clone();
    Err(if line.is_empty() { format!("{what} failed ({status}).") } else { format!("{what} failed: {line}") })
}

/// Calls `each` with the lines read from `out`: ended by a newline or, as progress bars redraw
/// theirs, a carriage return; blank ones left out.
fn lines(mut out: impl Read, mut each: impl FnMut(&str)) {
    let mut buf = [0u8; 4096];
    let mut line = Vec::new();
    while let Ok(n) = out.read(&mut buf)
        && n > 0
    {
        for &b in &buf[..n] {
            if b == b'\n' || b == b'\r' {
                let text = String::from_utf8_lossy(&line);
                if !text.trim().is_empty() {
                    each(text.trim_end());
                }
                line.clear();
            } else {
                line.push(b);
            }
        }
    }
    let text = String::from_utf8_lossy(&line);
    if !text.trim().is_empty() {
        each(text.trim_end());
    }
}

/// uv's official installer, putting it in `voice/.uv/` without changing the shell's settings.
fn install_uv(dir: &Path) -> Command {
    let to = dir.join(".uv");
    if cfg!(windows) {
        let mut c = Command::new("powershell");
        c.args(["-NoProfile", "-ExecutionPolicy", "ByPass", "-Command", "irm https://astral.sh/uv/install.ps1 | iex"]);
        c.env("UV_INSTALL_DIR", &to).env("INSTALLER_NO_MODIFY_PATH", "1");
        c
    } else {
        let mut c = Command::new("sh");
        c.args(["-c", "curl -LsSf https://astral.sh/uv/install.sh | sh"]);
        c.env("UV_INSTALL_DIR", &to).env("INSTALLER_NO_MODIFY_PATH", "1");
        c
    }
}

/// Folders programs are looked for in: the uv a setup installed, `PATH`, then where uv, Homebrew
/// and the like put them (an app opened from the Finder gets only the system's folders in its
/// `PATH`).
fn search_path(dir: &Path) -> std::ffi::OsString {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from);
    let mut dirs = vec![dir.join(".uv"), dir.join(".uv").join("bin")];
    dirs.extend(std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect::<Vec<_>>()).unwrap_or_default());
    if let Some(home) = home {
        dirs.extend([home.join(".local").join("bin"), home.join(".cargo").join("bin")]);
    }
    if !cfg!(windows) {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// uv on this computer, or the one a setup installed.
fn find_uv(dir: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) { "uv.exe" } else { "uv" };
    std::env::split_paths(&search_path(dir)).map(|d| d.join(name)).find(|p| p.is_file())
}

/// An NVIDIA GPU answers (never on a Mac).
fn nvidia() -> bool {
    !cfg!(target_os = "macos") && Command::new("nvidia-smi").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn script(path: &Path, body: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn finish(dir: &Path) -> Result<(), String> {
        let setup = Setup::start(dir.to_owned(), dir.join("setup.log"), || {});
        loop {
            if let Some(done) = setup.progress().done {
                return done;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// A setup cut off leaves the environment unfinished, so it isn't taken as set up; run
    /// again, it finishes. Progress bars' lines (ended by a carriage return) are lines.
    #[test]
    fn a_setup_counts_only_once_finished() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        std::fs::write(dir.join("server.py"), "").unwrap();
        std::fs::write(dir.join("requirements.txt"), "").unwrap();
        // uv's venv makes a Python that runs download.py: failing while `offline` is there.
        script(&dir.join(".uv").join("uv"), "[ \"$1\" = venv ] && mkdir -p .venv/bin && cp \"$0.python\" .venv/bin/python; echo \"uv $1\"");
        script(&dir.join(".uv").join("uv.python"), "printf 'Fetching 10%%\\rFetching 90%%\\r'; [ -e offline ] && { echo 'no network' >&2; exit 1; }; echo done");
        std::fs::write(dir.join("offline"), "").unwrap();
        assert_eq!(finish(dir), Err("Downloading the voice models failed: no network".into()));
        assert!(unfinished(dir) && venv_python(dir).is_file());
        std::fs::remove_file(dir.join("offline")).unwrap();
        assert_eq!(finish(dir), Ok(()));
        assert!(!unfinished(dir));
        let log = std::fs::read_to_string(dir.join("setup.log")).unwrap();
        assert!(log.contains("== Downloading the voice models\nFetching 10%\nFetching 90%\ndone\n"), "{log}");
    }
}
