//! A small web server on 127.0.0.1 for the self-test: files with and
//! without byte ranges, a slow one, one with its name in the headers, a
//! redirect, a missing one, and one that drops its first connections. It
//! counts connections so the test can see several at once.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// The bytes of every test file: a pattern that shows misplaced parts.
pub fn content(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| ((i as u32).wrapping_mul(2_654_435_761) >> 13) as u8 ^ seed ^ (i / 4093) as u8).collect()
}

pub const BIG: usize = 8 << 20;
pub const SMALL: usize = 1_500_000;

#[derive(Default)]
pub struct Stats {
    /// Requests per path.
    pub hits: Mutex<HashMap<String, usize>>,
    /// Ranges asked per path (start byte).
    pub ranges: Mutex<HashMap<String, Vec<u64>>>,
    live: Mutex<HashMap<String, usize>>,
    /// The most connections open at once per path.
    pub peak: Mutex<HashMap<String, usize>>,
    flaky_left: AtomicUsize,
}

impl Stats {
    pub fn peak(&self, path: &str) -> usize {
        self.peak.lock().map(|m| m.get(path).copied().unwrap_or(0)).unwrap_or(0)
    }

    pub fn hits(&self, path: &str) -> usize {
        self.hits.lock().map(|m| m.get(path).copied().unwrap_or(0)).unwrap_or(0)
    }

    pub fn ranges(&self, path: &str) -> Vec<u64> {
        self.ranges.lock().map(|m| m.get(path).cloned().unwrap_or_default()).unwrap_or_default()
    }
}

pub struct Server {
    pub port: u16,
    pub stats: Arc<Stats>,
}

impl Server {
    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

pub fn start() -> std::io::Result<Server> {
    let l = TcpListener::bind("127.0.0.1:0")?;
    let port = l.local_addr()?.port();
    let stats = Arc::new(Stats::default());
    stats.flaky_left.store(2, Ordering::SeqCst);
    let s2 = stats.clone();
    std::thread::Builder::new().name("test server".into()).spawn(move || {
        for c in l.incoming().flatten() {
            let s = s2.clone();
            std::thread::spawn(move || {
                let _ = serve(c, &s);
            });
        }
    })?;
    Ok(Server { port, stats })
}

fn serve(mut c: TcpStream, stats: &Stats) -> std::io::Result<()> {
    c.set_read_timeout(Some(Duration::from_secs(10)))?;
    let mut r = BufReader::new(c.try_clone()?);
    let mut line = String::new();
    r.read_line(&mut line)?;
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut range: Option<(u64, Option<u64>)> = None;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h)? == 0 || h.trim().is_empty() {
            break;
        }
        if let Some((k, v)) = h.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                let v = v.trim().trim_start_matches("bytes=");
                if let Some((a, b)) = v.split_once('-') {
                    range = a.trim().parse().ok().map(|a| (a, b.trim().parse().ok()));
                }
            }
        }
    }
    let name = path.split('?').next().unwrap_or("").to_owned();
    *stats.hits.lock().unwrap().entry(name.clone()).or_default() += 1;
    if let Some((a, _)) = range {
        stats.ranges.lock().unwrap().entry(name.clone()).or_default().push(a);
    }
    {
        let mut live = stats.live.lock().unwrap();
        let n = live.entry(name.clone()).or_default();
        *n += 1;
        let mut peak = stats.peak.lock().unwrap();
        let p = peak.entry(name.clone()).or_default();
        *p = (*p).max(*n);
    }
    let r = respond(&mut c, &name, range, stats);
    *stats.live.lock().unwrap().entry(name).or_default() -= 1;
    r
}

fn respond(c: &mut TcpStream, name: &str, range: Option<(u64, Option<u64>)>, stats: &Stats) -> std::io::Result<()> {
    let (data, ranges, extra, delay, break_after): (Vec<u8>, bool, String, u64, Option<usize>) = match name {
        "/file.bin" | "/second.bin" => (content(BIG, 1), true, "ETag: \"v1\"\r\n".into(), 0, None),
        "/noranges.bin" => (content(SMALL, 2), false, String::new(), 0, None),
        // About 640 KB/s however many connections share it, so it can be
        // paused partway through.
        "/slow.bin" => (content(3 << 20, 3), true, "ETag: \"slow\"\r\n".into(), 25, None),
        // As slow, for pausing: started only when the test is ready to pause it.
        "/pausable.bin" => (content(3 << 20, 4), true, "ETag: \"pausable\"\r\n".into(), 25, None),
        "/limited.bin" => (content(SMALL, 4), true, String::new(), 0, None),
        "/named" => (
            content(300_000, 5),
            true,
            "Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"resume.pdf\"; filename*=UTF-8''r%C3%A9sum%C3%A9.pdf\r\n".into(),
            0,
            None,
        ),
        "/flaky.bin" => {
            let left = stats.flaky_left.load(Ordering::SeqCst);
            let brk = (left > 0).then(|| {
                stats.flaky_left.fetch_sub(1, Ordering::SeqCst);
                400_000
            });
            (content(3 << 20, 6), true, String::new(), 0, brk)
        }
        "/redirect" => {
            return c.write_all(b"HTTP/1.1 302 Found\r\nLocation: /file.bin\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        _ => return c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"),
    };
    let total = data.len() as u64;
    let (status, from, to) = match range {
        Some((a, b)) if ranges && a < total => ("206 Partial Content", a, b.map_or(total, |b| (b + 1).min(total))),
        Some(_) if ranges => {
            return c.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
        }
        _ => ("200 OK", 0, total),
    };
    let mut head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{extra}", to - from);
    if ranges {
        head.push_str("Accept-Ranges: bytes\r\n");
    }
    if status.starts_with("206") {
        head.push_str(&format!("Content-Range: bytes {from}-{}/{total}\r\n", to - 1));
    }
    head.push_str("\r\n");
    c.write_all(head.as_bytes())?;
    let body = &data[from as usize..to as usize];
    for (k, chunk) in body.chunks(16 * 1024).enumerate() {
        if break_after.is_some_and(|b| k * 16 * 1024 >= b) {
            // Drop the connection mid-file.
            return c.shutdown(std::net::Shutdown::Both);
        }
        c.write_all(chunk)?;
        if delay > 0 {
            // The delay is for the file as a whole: each of n connections waits n times as long.
            let sharing = stats.live.lock().unwrap().get(name).copied().unwrap_or(1).max(1) as u64;
            std::thread::sleep(Duration::from_millis(delay * sharing));
        }
    }
    c.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn get(port: u16, path: &str, range: Option<&str>) -> (String, Vec<u8>) {
        let mut c = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let r = range.map(|r| format!("Range: bytes={r}\r\n")).unwrap_or_default();
        write!(c, "GET {path} HTTP/1.1\r\nHost: x\r\n{r}\r\n").unwrap();
        let mut all = Vec::new();
        let _ = c.read_to_end(&mut all);
        let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        (String::from_utf8_lossy(&all[..split]).into_owned(), all[split + 4..].to_vec())
    }

    #[test]
    fn ranges_and_files() {
        let s = start().unwrap();
        let (h, b) = get(s.port, "/file.bin", Some("100-199"));
        assert!(h.starts_with("HTTP/1.1 206") && h.contains(&format!("Content-Range: bytes 100-199/{BIG}")), "{h}");
        assert_eq!(b, content(BIG, 1)[100..200]);
        let (h, b) = get(s.port, "/noranges.bin", Some("100-"));
        assert!(h.starts_with("HTTP/1.1 200"));
        assert_eq!(b.len(), SMALL);
        let (h, _) = get(s.port, "/named", None);
        assert!(h.contains("filename*=UTF-8''r%C3%A9sum%C3%A9.pdf"));
        assert!(get(s.port, "/redirect", None).0.contains("Location: /file.bin"));
        assert!(get(s.port, "/nothing", None).0.starts_with("HTTP/1.1 404"));
        assert!(get(s.port, "/file.bin", Some(&format!("{BIG}-"))).0.starts_with("HTTP/1.1 416"));
        // The first two flaky answers are cut short.
        assert!(get(s.port, "/flaky.bin", None).1.len() < 3 << 20);
        assert!(get(s.port, "/flaky.bin", None).1.len() < 3 << 20);
        assert_eq!(get(s.port, "/flaky.bin", None).1.len(), 3 << 20);
        assert_eq!(s.stats.hits("/flaky.bin"), 3);
        assert_eq!(s.stats.ranges("/file.bin"), vec![100, BIG as u64]);
    }

    /// HTTP/1.1 over a plain socket, for the engine (no redirects).
    struct Tcp;

    struct TcpBody(TcpStream, Vec<u8>);

    impl crate::engine::Body for TcpBody {
        fn read(&mut self, buf: &mut [u8]) -> Result<usize, String> {
            if !self.1.is_empty() {
                let n = buf.len().min(self.1.len());
                buf[..n].copy_from_slice(&self.1[..n]);
                self.1.drain(..n);
                return Ok(n);
            }
            self.0.read(buf).map_err(|e| e.to_string())
        }
    }

    impl crate::engine::Transport for Tcp {
        fn open(&self, req: &crate::engine::Req) -> Result<(crate::engine::Head, Box<dyn crate::engine::Body>), String> {
            let rest = req.url.split_once("://").unwrap().1;
            let (auth, path) = rest.split_at(rest.find('/').unwrap());
            let mut c = TcpStream::connect(auth).map_err(|e| e.to_string())?;
            let range = match req.range {
                Some((a, Some(b))) => format!("Range: bytes={a}-{b}\r\n"),
                Some((a, None)) => format!("Range: bytes={a}-\r\n"),
                None => String::new(),
            };
            write!(c, "GET {path} HTTP/1.1\r\nHost: {auth}\r\n{range}\r\n").map_err(|e| e.to_string())?;
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            let split = loop {
                let n = c.read(&mut buf).map_err(|e| e.to_string())?;
                if n == 0 {
                    return Err("closed".into());
                }
                got.extend_from_slice(&buf[..n]);
                if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
                    break i;
                }
            };
            let head = String::from_utf8_lossy(&got[..split]).into_owned();
            let rest = got[split + 4..].to_vec();
            let mut h = crate::engine::Head { final_url: req.url.clone(), ..Default::default() };
            for (i, line) in head.lines().enumerate() {
                if i == 0 {
                    h.status = line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
                } else if let Some((k, v)) = line.split_once(':') {
                    let v = v.trim().to_owned();
                    match k.trim().to_ascii_lowercase().as_str() {
                        "content-length" => h.content_length = v.parse().ok(),
                        "content-range" => h.content_range = Some(v),
                        "etag" => h.etag = v,
                        "content-disposition" => h.disposition = Some(v),
                        "content-type" => h.mime = v,
                        _ => {}
                    }
                }
            }
            Ok((h, Box::new(TcpBody(c, rest))))
        }
    }

    #[test]
    fn the_engine_over_real_sockets() {
        use crate::engine::{Add, Engine, Settings};
        use wex_core::downloads::State;
        let s = start().unwrap();
        let dir = std::env::temp_dir().join(format!("wexdl-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let st = Settings { dir: dir.to_string_lossy().into(), connections: 6, ..Default::default() };
        let e = Engine::new(Arc::new(Tcp), st, None, Box::new(|_| {}));
        let big = e.add(&s.url("/file.bin"), Add::default()).unwrap();
        let named = e.add(&s.url("/named"), Add::default()).unwrap();
        let flat = e.add(&s.url("/noranges.bin"), Add::default()).unwrap();
        let t = std::time::Instant::now();
        while e.snapshot().iter().any(|d| d.state.pending()) || !e.idle() {
            e.tick(600);
            assert!(t.elapsed() < Duration::from_secs(30), "{:?}", e.snapshot());
            std::thread::sleep(Duration::from_millis(10));
        }
        for id in [big, named, flat] {
            let d = e.get(id).unwrap();
            assert_eq!(d.state, State::Done, "{d:?}");
        }
        assert_eq!(std::fs::read(dir.join("file.bin")).unwrap(), content(BIG, 1));
        assert_eq!(std::fs::read(dir.join("résumé.pdf")).unwrap(), content(300_000, 5));
        assert_eq!(std::fs::read(dir.join("noranges.bin")).unwrap(), content(SMALL, 2));
        assert!(s.stats.peak("/file.bin") >= 3, "several connections at once: {}", s.stats.peak("/file.bin"));
        assert_eq!(s.stats.hits("/noranges.bin"), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
