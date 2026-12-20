//! OAuth 2.0 for desktop apps (RFC 8252): the browser signs in, a loopback
//! listener receives the code, and PKCE (RFC 7636) proves the exchange
//! comes from the same app. The services' own app IDs are the user's (Media's
//! Accounts page), so nothing secret ships with wexplorer.

use serde::{Deserialize, Serialize};

/// A service's endpoints and what Media asks it for.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub name: &'static str,
    pub auth_url: &'static str,
    pub token_url: &'static str,
    pub scopes: &'static [&'static str],
    /// The fixed loopback port, when the service wants the redirect URI
    /// registered exactly (Spotify); 0: any free port (Google).
    pub port: u16,
}

pub const GOOGLE: Provider = Provider {
    name: "YouTube",
    auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
    token_url: "https://oauth2.googleapis.com/token",
    scopes: &["https://www.googleapis.com/auth/youtube.readonly"],
    port: 0,
};

pub const SPOTIFY: Provider = Provider {
    name: "Spotify",
    auth_url: "https://accounts.spotify.com/authorize",
    token_url: "https://accounts.spotify.com/api/token",
    scopes: &[
        "user-read-playback-state",
        "user-modify-playback-state",
        "user-read-currently-playing",
        "playlist-read-private",
        "playlist-read-collaborative",
        "user-library-read",
        "user-read-recently-played",
    ],
    port: 43821,
};

/// The redirect URI for a listener on `port`.
pub fn redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}/callback")
}

/// Percent-encodes a query value (RFC 3986 unreserved characters stay).
pub fn encode(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => o.push(b as char),
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

/// Decodes a percent-encoded query value (`+` is a space).
pub fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < b.len() => match u8::from_str_radix(std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("zz"), 16) {
                Ok(v) => {
                    out.push(v);
                    i += 2;
                }
                Err(_) => out.push(b'%'),
            },
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `a=1&b=2` from pairs, encoded.
pub fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

/// The value of `key` in a query string (`code=...&state=...`).
pub fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (decode(k) == key).then(|| decode(v))
    })
}

/// URL-safe base64 without padding.
pub fn base64url(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut o = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(A[(n >> 18) as usize & 63] as char);
        o.push(A[(n >> 12) as usize & 63] as char);
        if c.len() > 1 {
            o.push(A[(n >> 6) as usize & 63] as char);
        }
        if c.len() > 2 {
            o.push(A[n as usize & 63] as char);
        }
    }
    o
}

/// SHA-256 (FIPS 180-4), for the PKCE challenge.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be,
        0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa,
        0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85,
        0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3,
        0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f,
        0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for (i, c) in block.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    let mut out = [0u8; 32];
    for (i, x) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&x.to_be_bytes());
    }
    out
}

/// A PKCE verifier from 32 random bytes, and its S256 challenge.
pub fn pkce(random: &[u8; 32]) -> (String, String) {
    let verifier = base64url(random);
    let challenge = base64url(&sha256(verifier.as_bytes()));
    (verifier, challenge)
}

/// The browser's sign-in URL.
pub fn auth_url(p: &Provider, client_id: &str, redirect: &str, challenge: &str, state: &str) -> String {
    let scope = p.scopes.join(" ");
    let mut q = vec![
        ("client_id", client_id),
        ("response_type", "code"),
        ("redirect_uri", redirect),
        ("scope", scope.as_str()),
        ("code_challenge", challenge),
        ("code_challenge_method", "S256"),
        ("state", state),
    ];
    if p.port == 0 {
        // Google: a refresh token that outlives this session.
        q.push(("access_type", "offline"));
        q.push(("prompt", "consent"));
    }
    format!("{}?{}", p.auth_url, form(&q))
}

/// The token request's body for the code the browser brought back.
pub fn code_body(client_id: &str, secret: &str, code: &str, redirect: &str, verifier: &str) -> String {
    let mut q = vec![
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect),
        ("client_id", client_id),
        ("code_verifier", verifier),
    ];
    if !secret.is_empty() {
        q.push(("client_secret", secret));
    }
    form(&q)
}

pub fn refresh_body(client_id: &str, secret: &str, refresh: &str) -> String {
    let mut q = vec![("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", client_id)];
    if !secret.is_empty() {
        q.push(("client_secret", secret));
    }
    form(&q)
}

/// What the loopback listener got: the code, or the service's error.
#[derive(Debug, Clone, PartialEq)]
pub enum Callback {
    Code(String),
    Denied(String),
    /// Not the request we wait for (a favicon, a wrong state).
    Other,
}

/// Reads the first line of the browser's request (`GET /callback?code=..&state=.. HTTP/1.1`).
pub fn callback(request_line: &str, state: &str) -> Callback {
    let mut parts = request_line.split_whitespace();
    let (Some("GET"), Some(target)) = (parts.next(), parts.next()) else { return Callback::Other };
    let Some(query) = target.strip_prefix("/callback?") else { return Callback::Other };
    if query_value(query, "state").as_deref() != Some(state) {
        return Callback::Other;
    }
    if let Some(e) = query_value(query, "error") {
        return Callback::Denied(e);
    }
    match query_value(query, "code") {
        Some(c) if !c.is_empty() => Callback::Code(c),
        _ => Callback::Other,
    }
}

/// A signed-in account's tokens (kept encrypted by the app).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub access: String,
    #[serde(default)]
    pub refresh: String,
    /// Unix seconds when `access` stops working.
    #[serde(default)]
    pub expires: u64,
}

impl Tokens {
    /// From the token endpoint's JSON at `now` (Unix seconds); a refresh
    /// response without a new refresh token keeps `previous`'s.
    pub fn from_response(json: &str, now: u64, previous: Option<&Tokens>) -> Result<Tokens, String> {
        let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        if let Some(e) = v.get("error") {
            let d = v.get("error_description").and_then(|d| d.as_str()).unwrap_or("");
            return Err(format!("{} {d}", e.as_str().unwrap_or("error")).trim().to_string());
        }
        let access = v.get("access_token").and_then(|a| a.as_str()).ok_or("no access token")?.to_string();
        let refresh = v
            .get("refresh_token")
            .and_then(|r| r.as_str())
            .map(str::to_string)
            .or_else(|| previous.map(|p| p.refresh.clone()))
            .unwrap_or_default();
        let life = v.get("expires_in").and_then(|e| e.as_u64()).unwrap_or(3600);
        Ok(Tokens { access, refresh, expires: now + life })
    }

    /// Whether to refresh before using it (a minute's margin).
    pub fn stale(&self, now: u64) -> bool {
        self.access.is_empty() || now + 60 >= self.expires
    }
}

/// One signed-in account.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub tokens: Tokens,
    /// The name the service shows for it.
    #[serde(default)]
    pub name: String,
}

/// The app's keys and accounts, kept encrypted for the Windows user.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Accounts {
    #[serde(default)]
    pub google_client_id: String,
    #[serde(default)]
    pub google_client_secret: String,
    #[serde(default)]
    pub spotify_client_id: String,
    #[serde(default)]
    pub google: Option<Account>,
    #[serde(default)]
    pub spotify: Option<Account>,
}

impl Accounts {
    pub fn from_json(s: &str) -> Accounts {
        serde_json::from_str(s).unwrap_or_default()
    }
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// An http(s) URL's parts: secure, host, port, path with query.
pub fn split_url(url: &str) -> Option<(bool, String, u16, String)> {
    let (secure, rest) = if let Some(r) = url.strip_prefix("https://") { (true, r) } else { (false, url.strip_prefix("http://")?) };
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => (h, p.parse().ok()?),
        _ => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return None;
    }
    Some((secure, host.to_string(), port, path.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha256_vectors() {
        assert_eq!(hex(&sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(hex(&sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let long = b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq";
        assert_eq!(hex(&sha256(long)), "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1");
    }

    #[test]
    fn pkce_rfc7636_example() {
        // RFC 7636 appendix B.
        let random: [u8; 32] = [
            116, 24, 223, 180, 151, 153, 224, 37, 79, 250, 96, 125, 216, 173, 187, 186, 22, 212, 37, 77, 105, 214, 191, 240, 91, 88, 5, 88,
            83, 132, 141, 121,
        ];
        let (v, c) = pkce(&random);
        assert_eq!(v, "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(c, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn urls_and_queries() {
        assert_eq!(encode("a b/c?d"), "a%20b%2Fc%3Fd");
        assert_eq!(decode("a%20b+c%2F"), "a b c/");
        assert_eq!(decode("100%"), "100%");
        let u = auth_url(&SPOTIFY, "cid", &redirect_uri(43821), "chal", "st8");
        assert!(u.starts_with("https://accounts.spotify.com/authorize?client_id=cid&response_type=code"));
        assert!(u.contains("redirect_uri=http%3A%2F%2F127.0.0.1%3A43821%2Fcallback"));
        assert!(u.contains("code_challenge_method=S256") && u.contains("state=st8") && !u.contains("access_type"));
        assert!(auth_url(&GOOGLE, "cid", &redirect_uri(5000), "c", "s").contains("access_type=offline"));
        assert_eq!(query_value("code=4%2F0A&state=x", "code").as_deref(), Some("4/0A"));
        assert!(code_body("id", "", "c", "r", "v").ends_with("code_verifier=v"));
        assert!(code_body("id", "sec", "c", "r", "v").ends_with("client_secret=sec"));
    }

    #[test]
    fn callbacks() {
        assert_eq!(callback("GET /callback?code=abc&state=s1 HTTP/1.1", "s1"), Callback::Code("abc".into()));
        assert_eq!(callback("GET /callback?error=access_denied&state=s1 HTTP/1.1", "s1"), Callback::Denied("access_denied".into()));
        assert_eq!(callback("GET /callback?code=abc&state=evil HTTP/1.1", "s1"), Callback::Other);
        assert_eq!(callback("GET /favicon.ico HTTP/1.1", "s1"), Callback::Other);
    }

    #[test]
    fn tokens() {
        let t = Tokens::from_response(r#"{"access_token":"a1","refresh_token":"r1","expires_in":3600}"#, 1000, None).unwrap();
        assert_eq!(t, Tokens { access: "a1".into(), refresh: "r1".into(), expires: 4600 });
        assert!(!t.stale(4000) && t.stale(4550));
        let t2 = Tokens::from_response(r#"{"access_token":"a2","expires_in":60}"#, 5000, Some(&t)).unwrap();
        assert_eq!(t2.refresh, "r1");
        let e = Tokens::from_response(r#"{"error":"invalid_grant","error_description":"Bad Request"}"#, 0, None).unwrap_err();
        assert_eq!(e, "invalid_grant Bad Request");
    }

    #[test]
    fn urls_and_accounts() {
        assert_eq!(split_url("https://api.spotify.com/v1/me?x=1"), Some((true, "api.spotify.com".into(), 443, "/v1/me?x=1".into())));
        assert_eq!(split_url("http://127.0.0.1:43821/callback"), Some((false, "127.0.0.1".into(), 43821, "/callback".into())));
        assert_eq!(split_url("https://example.com"), Some((true, "example.com".into(), 443, "/".into())));
        assert_eq!(split_url("ftp://x/y"), None);
        let mut a = Accounts { spotify_client_id: "cid".into(), ..Default::default() };
        a.google = Some(Account { tokens: Tokens { access: "a".into(), refresh: "r".into(), expires: 9 }, name: "Me".into() });
        assert_eq!(Accounts::from_json(&a.to_json()), a);
        assert_eq!(Accounts::from_json("not json"), Accounts::default());
    }
}
