//! What reaches the app from outside: a download handed over (by the
//! browser extension through the native messaging host, a second start
//! with `--add`, or the shell's palette), and the host's loop over stdin
//! and stdout, independent of Windows.

use std::io::{Read, Write};

use serde::{Deserialize, Serialize};
use wex_core::downloads::{self as dl, Origin, Reply, Request};

/// A download handed to the running app (`WM_COPYDATA` as JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddMsg {
    pub url: String,
    #[serde(default)]
    pub referrer: String,
    /// The name the browser chose.
    #[serde(default)]
    pub filename: String,
    #[serde(default)]
    pub cookies: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default)]
    pub origin: Origin,
    #[serde(default)]
    pub dir: Option<String>,
}

impl AddMsg {
    pub fn from_request(r: &Request) -> Option<AddMsg> {
        match r {
            Request::Download { url, referrer, filename, cookies, user_agent, .. } => Some(AddMsg {
                url: url.clone(),
                referrer: referrer.clone(),
                // The browser's name may hold its folder: keep the last part.
                filename: filename.replace('\\', "/").rsplit('/').next().unwrap_or("").to_owned(),
                cookies: cookies.clone(),
                user_agent: user_agent.clone(),
                origin: Origin::Browser,
                dir: None,
            }),
            Request::Ping => None,
        }
    }
}

/// Read every message from `input` and answer each on `output` with
/// `handle`, until the browser closes the pipe.
pub fn serve(input: &mut impl Read, output: &mut impl Write, mut handle: impl FnMut(&Request) -> Reply) -> Result<(), String> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        // Whole messages first.
        while let Some((json, used)) = dl::unframe(&buf)? {
            buf.drain(..used);
            let reply = match serde_json::from_str::<Request>(&json) {
                Ok(req) => handle(&req),
                Err(e) => Reply { ok: false, reason: format!("not understood: {e}"), ..Default::default() },
            };
            let text = serde_json::to_string(&reply).map_err(|e| e.to_string())?;
            output.write_all(&dl::frame(&text)).map_err(|e| e.to_string())?;
            output.flush().map_err(|e| e.to_string())?;
        }
        let n = input.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Decide a request with the settings, and hand an accepted download on
/// with `deliver`, which says whether the app took it.
pub fn decide(req: &Request, enabled: bool, exclude: &str, deliver: impl FnOnce(&AddMsg) -> bool) -> Reply {
    let mut r = dl::answer(req, enabled, exclude);
    if r.ok {
        if let Some(msg) = AddMsg::from_request(req) {
            if !deliver(&msg) {
                r = Reply { ok: false, enabled, reason: "the download manager didn't answer".into(), ..Default::default() };
            }
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn msg(json: &str) -> Vec<u8> {
        dl::frame(json)
    }

    fn replies(out: &[u8]) -> Vec<Reply> {
        let mut v = Vec::new();
        let mut rest = out;
        while let Ok(Some((json, used))) = dl::unframe(rest) {
            v.push(serde_json::from_str(&json).unwrap());
            rest = &rest[used..];
        }
        v
    }

    #[test]
    fn the_host_answers_each_message() {
        let mut input = Vec::new();
        input.extend(msg(r#"{"type":"ping"}"#));
        input.extend(msg(r#"{"type":"download","url":"https://example.com/a.zip","filename":"C:\\Users\\x\\Downloads\\a.zip"}"#));
        input.extend(msg(r#"{"type":"download","url":"https://bank.example.org/s.pdf"}"#));
        input.extend(msg("not json"));
        let mut out = Vec::new();
        let mut got: Vec<AddMsg> = Vec::new();
        serve(&mut Cursor::new(input), &mut out, |r| {
            decide(r, true, "bank.example.org", |m| {
                got.push(m.clone());
                true
            })
        })
        .unwrap();
        let r = replies(&out);
        assert_eq!(r.len(), 4);
        assert!(r[0].ok && r[0].enabled && r[0].exclude == "bank.example.org");
        assert!(r[1].ok);
        assert!(!r[2].ok && r[2].reason == "this site is excluded");
        assert!(!r[3].ok && r[3].reason.starts_with("not understood"));
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].filename, "a.zip");
        assert_eq!(got[0].origin, Origin::Browser);
    }

    #[test]
    fn the_browser_keeps_a_download_the_app_missed() {
        let req = Request::Download {
            url: "https://example.com/a".into(),
            referrer: String::new(),
            filename: String::new(),
            mime: String::new(),
            size: None,
            cookies: String::new(),
            user_agent: String::new(),
        };
        let r = decide(&req, true, "", |_| false);
        assert!(!r.ok && r.reason.contains("didn't answer"));
        assert!(!decide(&req, false, "", |_| panic!("not delivered when off")).ok);
    }

    #[test]
    fn messages_split_across_reads() {
        // A reader handing out one byte at a time.
        struct Trickle(Vec<u8>, usize);
        impl Read for Trickle {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                if self.1 >= self.0.len() {
                    return Ok(0);
                }
                b[0] = self.0[self.1];
                self.1 += 1;
                Ok(1)
            }
        }
        let mut out = Vec::new();
        serve(&mut Trickle(msg(r#"{"type":"ping"}"#), 0), &mut out, |r| dl::answer(r, false, "")).unwrap();
        assert_eq!(replies(&out).len(), 1);
    }

    #[test]
    fn oversized_messages_stop_the_host() {
        let mut input = (u32::MAX).to_le_bytes().to_vec();
        input.extend([0u8; 16]);
        assert!(serve(&mut Cursor::new(input), &mut Vec::new(), |r| dl::answer(r, true, "")).is_err());
    }

    #[test]
    fn add_messages_round_trip() {
        let m = AddMsg { url: "https://x/y".into(), origin: Origin::Palette, ..Default::default() };
        let j = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<AddMsg>(&j).unwrap(), m);
        let bare: AddMsg = serde_json::from_str(r#"{"url":"https://x/y"}"#).unwrap();
        assert_eq!(bare.origin, Origin::Pasted);
    }
}
