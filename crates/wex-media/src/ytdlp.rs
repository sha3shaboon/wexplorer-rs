//! yt-dlp, the user's own copy: finding it, installing it from its official
//! releases with one click, updating it, and running it (describing videos,
//! searching, downloading). Media never talks to YouTube's video servers
//! any other way than through what yt-dlp hands back.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use wex_core::i18n::tr;

/// No console window for the child.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// yt-dlp's official Windows build.
pub const RELEASE_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";

/// Where a one-click install puts it.
pub fn tools_dir() -> PathBuf {
    crate::library::data_dir().join("tools")
}

/// yt-dlp: installed by Media, beside the program, or on PATH. A self-test
/// may name its own (a stand-in that answers like yt-dlp).
pub fn find() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("WEX_YTDLP").map(PathBuf::from).filter(|p| p.exists()) {
        return Some(p);
    }
    let mut dirs = vec![tools_dir()];
    if let Some(d) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        dirs.push(d.join("tools"));
        dirs.push(d);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs.into_iter().map(|d| d.join("yt-dlp.exe")).find(|p| p.is_file())
}

/// FFmpeg's folder, for yt-dlp to merge streams and write tags and covers
/// (ffmpeg.exe ships there with Media).
pub fn ffmpeg_dir() -> Option<PathBuf> {
    crate::ff::dirs().into_iter().find(|d| d.join("ffmpeg.exe").is_file())
}

fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW).stdin(Stdio::null()).env("PYTHONIOENCODING", "utf-8");
    c
}

/// The last ERROR line of yt-dlp's complaints (or the last line).
fn complaint(stderr: &str) -> String {
    let lines: Vec<&str> = stderr.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let e = lines.iter().rev().find(|l| l.starts_with("ERROR:")).or(lines.last()).copied().unwrap_or("yt-dlp failed");
    e.trim_start_matches("ERROR:").trim().to_string()
}

/// Runs yt-dlp and returns what it printed.
pub fn run(exe: &Path, args: &[String]) -> Result<String, String> {
    let out = command(exe).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| format!("yt-dlp: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() && stdout.trim().is_empty() {
        return Err(complaint(&String::from_utf8_lossy(&out.stderr)));
    }
    Ok(stdout)
}

pub fn version(exe: &Path) -> Option<String> {
    run(exe, &["--version".into()]).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// Downloads yt-dlp from its official releases into the tools folder.
pub fn install(progress: &dyn Fn(u64, u64)) -> Result<PathBuf, String> {
    let to = tools_dir().join("yt-dlp.exe");
    crate::net::download(RELEASE_URL, &to, progress)?;
    if version(&to).is_none() {
        let _ = std::fs::remove_file(&to);
        return Err(tr("The downloaded yt-dlp doesn't run.").into());
    }
    Ok(to)
}

/// `yt-dlp -U`: yt-dlp updates itself; returns its last word on it.
pub fn update(exe: &Path) -> Result<String, String> {
    let out = command(exe).arg("-U").stdout(Stdio::piped()).stderr(Stdio::piped()).output().map_err(|e| e.to_string())?;
    let text = format!("{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let last = text.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("").to_string();
    if out.status.success() {
        Ok(last)
    } else {
        Err(complaint(&text))
    }
}

/// A download running: yt-dlp's output comes line by line.
pub struct Running {
    pub child: Child,
}

impl Running {
    pub fn start(exe: &Path, args: &[String], on_line: impl Fn(&str) + Send + Sync + 'static) -> Result<Running, String> {
        let mut child =
            command(exe).args(args).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("yt-dlp: {e}"))?;
        let on_line = std::sync::Arc::new(on_line);
        if let Some(out) = child.stdout.take() {
            let f = on_line.clone();
            std::thread::spawn(move || {
                for line in BufReader::new(out).lines().map_while(Result::ok) {
                    f(&line);
                }
            });
        }
        if let Some(mut err) = child.stderr.take() {
            let f = on_line;
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = err.read_to_string(&mut s);
                for line in s.lines().filter(|l| l.starts_with("ERROR:")) {
                    f(line);
                }
            });
        }
        Ok(Running { child })
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Finished: Some(succeeded).
    pub fn finished(&mut self) -> Option<bool> {
        self.child.try_wait().ok().flatten().map(|s| s.success())
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.finished().is_none() {
            self.stop();
        }
    }
}
