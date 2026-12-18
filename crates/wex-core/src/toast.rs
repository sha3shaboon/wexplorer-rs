//! Toast notification payloads (the XML apps hand to Windows) and the
//! notification center's model: parsing, grouping by app, ages.
//!
//! The XML parser is deliberately small: elements, attributes, text,
//! entities, comments, CDATA and the declaration. That is all toast
//! payloads use.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Element(Element),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Element {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

impl Element {
    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn elements(&self) -> impl Iterator<Item = &Element> {
        self.children.iter().filter_map(|n| match n {
            Node::Element(e) => Some(e),
            Node::Text(_) => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&Element> {
        self.elements().find(|e| e.name.eq_ignore_ascii_case(name))
    }

    /// All text inside, concatenated.
    pub fn text(&self) -> String {
        let mut s = String::new();
        for n in &self.children {
            match n {
                Node::Text(t) => s.push_str(t),
                Node::Element(e) => s.push_str(&e.text()),
            }
        }
        s
    }
}

fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|&e| e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let c = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match c {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

struct Parser<'a> {
    s: &'a str,
    i: usize,
}

impl<'a> Parser<'a> {
    fn rest(&self) -> &'a str {
        &self.s[self.i..]
    }

    fn skip_ws(&mut self) {
        let t = self.rest();
        self.i += t.len() - t.trim_start().len();
    }

    /// Skips declarations, processing instructions and comments.
    fn skip_misc(&mut self) -> Option<()> {
        loop {
            self.skip_ws();
            let r = self.rest();
            if r.starts_with("<?") {
                self.i += r.find("?>")? + 2;
            } else if r.starts_with("<!--") {
                self.i += r.find("-->")? + 3;
            } else if r.starts_with("<!") && !r.starts_with("<![CDATA[") {
                self.i += r.find('>')? + 1;
            } else {
                return Some(());
            }
        }
    }

    fn name(&mut self) -> Option<String> {
        let r = self.rest();
        let n = r.find(|c: char| c.is_whitespace() || c == '>' || c == '/' || c == '=').unwrap_or(r.len());
        if n == 0 {
            return None;
        }
        self.i += n;
        Some(r[..n].to_owned())
    }

    fn element(&mut self, depth: usize) -> Option<Element> {
        if depth > 64 || !self.rest().starts_with('<') {
            return None;
        }
        self.i += 1;
        let name = self.name()?;
        let mut el = Element { name, ..Default::default() };
        loop {
            self.skip_ws();
            let r = self.rest();
            if r.starts_with("/>") {
                self.i += 2;
                return Some(el);
            }
            if r.starts_with('>') {
                self.i += 1;
                break;
            }
            let key = self.name()?;
            self.skip_ws();
            if !self.rest().starts_with('=') {
                el.attrs.push((key, String::new()));
                continue;
            }
            self.i += 1;
            self.skip_ws();
            let q = self.rest().chars().next()?;
            if q != '"' && q != '\'' {
                return None;
            }
            self.i += 1;
            let end = self.rest().find(q)?;
            el.attrs.push((key, decode_entities(&self.rest()[..end])));
            self.i += end + 1;
        }
        // Content.
        loop {
            let r = self.rest();
            if r.is_empty() {
                return None;
            }
            if r.starts_with("</") {
                self.i += r.find('>')? + 1;
                return Some(el);
            }
            if r.starts_with("<!--") {
                self.i += r.find("-->")? + 3;
            } else if let Some(cdata) = r.strip_prefix("<![CDATA[") {
                let end = cdata.find("]]>")?;
                el.children.push(Node::Text(cdata[..end].to_owned()));
                self.i += 9 + end + 3;
            } else if r.starts_with("<?") {
                self.i += r.find("?>")? + 2;
            } else if r.starts_with('<') {
                let child = self.element(depth + 1)?;
                el.children.push(Node::Element(child));
            } else {
                let end = r.find('<').unwrap_or(r.len());
                el.children.push(Node::Text(decode_entities(&r[..end])));
                self.i += end;
            }
        }
    }
}

/// Parses an XML document's root element.
pub fn parse_xml(s: &str) -> Option<Element> {
    let s = s.strip_prefix('\u{feff}').unwrap_or(s);
    let mut p = Parser { s, i: 0 };
    p.skip_misc()?;
    p.element(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Activation {
    #[default]
    Foreground,
    Background,
    Protocol,
    System,
}

impl Activation {
    fn parse(s: Option<&str>) -> Activation {
        match s.map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("background") => Activation::Background,
            Some("protocol") => Activation::Protocol,
            Some("system") => Activation::System,
            _ => Activation::Foreground,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    pub content: String,
    pub arguments: String,
    pub activation: Activation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub title: Option<String>,
    /// 0..=1, or None for an indeterminate bar.
    pub value: Option<f32>,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Toast {
    pub launch: String,
    pub activation: Activation,
    /// reminder, alarm, incomingCall, urgent…
    pub scenario: Option<String>,
    /// `duration="long"`: stays 25 s instead of 5.
    pub long: bool,
    pub title: String,
    pub body: Vec<String>,
    pub attribution: Option<String>,
    pub app_logo: Option<String>,
    pub hero: Option<String>,
    /// The first inline image.
    pub image: Option<String>,
    pub actions: Vec<Action>,
    pub progress: Option<Progress>,
    pub silent: bool,
}

impl Toast {
    /// How long a pop-up stays, in milliseconds (None: until dismissed).
    pub fn popup_ms(&self) -> Option<u64> {
        match self.scenario.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("reminder") | Some("alarm") | Some("incomingcall") => None,
            _ if self.long => Some(25_000),
            _ => Some(5_000),
        }
    }
}

fn binding<'a>(visual: &'a Element) -> Option<&'a Element> {
    // ToastGeneric first, then any (legacy ToastText02 etc.).
    visual
        .elements()
        .find(|b| b.name.eq_ignore_ascii_case("binding") && b.attr("template").is_some_and(|t| t.eq_ignore_ascii_case("ToastGeneric")))
        .or_else(|| visual.child("binding"))
}

/// Reads a toast payload.
pub fn parse_toast(xml: &str) -> Option<Toast> {
    let root = parse_xml(xml)?;
    if !root.name.eq_ignore_ascii_case("toast") {
        return None;
    }
    let mut t = Toast {
        launch: root.attr("launch").unwrap_or("").to_owned(),
        activation: Activation::parse(root.attr("activationType")),
        scenario: root.attr("scenario").map(str::to_owned),
        long: root.attr("duration").is_some_and(|d| d.eq_ignore_ascii_case("long")),
        ..Default::default()
    };
    if let Some(b) = root.child("visual").and_then(binding) {
        let mut texts = Vec::new();
        for e in b.elements() {
            match e.name.to_ascii_lowercase().as_str() {
                "text" => {
                    let s = e.text().trim().to_owned();
                    if e.attr("placement").is_some_and(|p| p.eq_ignore_ascii_case("attribution")) {
                        t.attribution = Some(s);
                    } else if !s.is_empty() {
                        texts.push(s);
                    }
                }
                "image" => {
                    let src = e.attr("src").unwrap_or("").to_owned();
                    match e.attr("placement").map(|p| p.to_ascii_lowercase()).as_deref() {
                        Some("applogooverride") => t.app_logo = Some(src),
                        Some("hero") => t.hero = Some(src),
                        _ if t.image.is_none() => t.image = Some(src),
                        _ => {}
                    }
                }
                "progress" => {
                    let v = e.attr("value").unwrap_or("");
                    t.progress = Some(Progress {
                        title: e.attr("title").map(str::to_owned),
                        value: v.parse::<f32>().ok().map(|f| f.clamp(0.0, 1.0)),
                        status: e.attr("status").unwrap_or("").to_owned(),
                    });
                }
                "group" | "subgroup" => {
                    // Adaptive content: take its text in order.
                    for s in e.text().lines().map(str::trim).filter(|s| !s.is_empty()) {
                        texts.push(s.to_owned());
                    }
                }
                _ => {}
            }
        }
        let mut it = texts.into_iter();
        t.title = it.next().unwrap_or_default();
        t.body = it.collect();
    }
    if let Some(actions) = root.child("actions") {
        for a in actions.elements().filter(|a| a.name.eq_ignore_ascii_case("action")) {
            if a.attr("placement").is_some_and(|p| p.eq_ignore_ascii_case("contextMenu")) {
                continue;
            }
            t.actions.push(Action {
                content: a.attr("content").unwrap_or("").to_owned(),
                arguments: a.attr("arguments").unwrap_or("").to_owned(),
                activation: Activation::parse(a.attr("activationType")),
            });
        }
    }
    t.silent = root.child("audio").is_some_and(|a| a.attr("silent").is_some_and(|s| s.eq_ignore_ascii_case("true")));
    Some(t)
}

/// One notification from the store.
#[derive(Debug, Clone, PartialEq)]
pub struct Notification {
    /// The store's notification id (unique).
    pub id: i64,
    /// The sender's AppUserModelID.
    pub app: String,
    /// FILETIME (100 ns since 1601).
    pub arrival: i64,
    pub tag: String,
    pub group: String,
    pub toast: Toast,
}

/// Notifications grouped by app: the app with the newest first, each
/// group newest first.
pub fn group_by_app(list: &[Notification]) -> Vec<(String, Vec<&Notification>)> {
    let mut sorted: Vec<&Notification> = list.iter().collect();
    sorted.sort_by(|a, b| b.arrival.cmp(&a.arrival).then(b.id.cmp(&a.id)));
    let mut groups: Vec<(String, Vec<&Notification>)> = Vec::new();
    for n in sorted {
        match groups.iter_mut().find(|(app, _)| app.eq_ignore_ascii_case(&n.app)) {
            Some((_, v)) => v.push(n),
            None => groups.push((n.app.clone(), vec![n])),
        }
    }
    groups
}

pub const FILETIME_PER_SEC: i64 = 10_000_000;

/// "Now", "5m", "3h", "Yesterday" or "N days ago".
pub fn age_text(now: i64, arrival: i64) -> String {
    let secs = ((now - arrival) / FILETIME_PER_SEC).max(0);
    match secs {
        0..=59 => "Now".to_owned(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        86_400..=172_799 => "Yesterday".to_owned(),
        _ => format!("{} days ago", secs / 86_400),
    }
}

/// Ids in `list` that are new: not in `seen` and arrived after `since`.
pub fn fresh(list: &[Notification], seen: &[i64], since: i64) -> Vec<i64> {
    let mut v: Vec<&Notification> = list.iter().filter(|n| n.arrival >= since && !seen.contains(&n.id)).collect();
    v.sort_by_key(|n| n.arrival);
    v.into_iter().map(|n| n.id).collect()
}

/// A readable app name for an AppUserModelID when nothing better is known.
pub fn fallback_app_name(aumid: &str) -> String {
    let tail = aumid.rsplit(['\\', '/']).next().unwrap_or(aumid);
    let tail = tail.strip_suffix(".exe").or_else(|| tail.strip_suffix(".EXE")).unwrap_or(tail);
    if let Some((pkg, app)) = tail.split_once('!') {
        let name = pkg.split('_').next().unwrap_or(pkg);
        let short = name.rsplit('.').next().unwrap_or(name);
        return if app.eq_ignore_ascii_case("App") { short.to_owned() } else { app.rsplit('.').next().unwrap_or(app).to_owned() };
    }
    tail.rsplit('.').next().filter(|s| !s.is_empty()).unwrap_or(tail).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xml_basics() {
        let e = parse_xml("<?xml version=\"1.0\"?><!-- hi --><a x='1' y=\"&lt;2&gt;\"><b/>t&amp;u<![CDATA[<raw>]]><c k=\"v\">in</c></a>")
            .unwrap();
        assert_eq!(e.name, "a");
        assert_eq!(e.attr("y"), Some("<2>"));
        assert_eq!(e.text(), "t&u<raw>in");
        assert_eq!(e.child("c").and_then(|c| c.attr("k")), Some("v"));
        assert!(parse_xml("<a><b></a").is_none());
        assert_eq!(decode_entities("&#65;&#x42;&bogus; & x"), "AB&bogus; & x");
    }

    #[test]
    fn generic_toast() {
        let xml = r#"<toast launch="action=open&amp;id=7" scenario="reminder" duration="long">
          <visual><binding template="ToastGeneric">
            <text>Meeting</text><text>In 5 minutes</text><text>Room 2</text>
            <text placement="attribution">via Calendar</text>
            <image placement="appLogoOverride" src="file:///c:/a.png"/>
            <image src="https://x/hero.png" placement="hero"/>
            <image src="inline.png"/>
            <progress title="Upload" value="0.6" status="Uploading"/>
          </binding></visual>
          <actions>
            <action content="Snooze" arguments="snooze" activationType="background"/>
            <action content="Open site" arguments="https://example.com" activationType="protocol"/>
            <action content="Ctx" arguments="c" placement="contextMenu"/>
          </actions>
          <audio silent="true"/>
        </toast>"#;
        let t = parse_toast(xml).unwrap();
        assert_eq!(t.launch, "action=open&id=7");
        assert_eq!(t.title, "Meeting");
        assert_eq!(t.body, vec!["In 5 minutes", "Room 2"]);
        assert_eq!(t.attribution.as_deref(), Some("via Calendar"));
        assert_eq!(t.app_logo.as_deref(), Some("file:///c:/a.png"));
        assert_eq!(t.hero.as_deref(), Some("https://x/hero.png"));
        assert_eq!(t.image.as_deref(), Some("inline.png"));
        assert_eq!(t.actions.len(), 2);
        assert_eq!(t.actions[1].activation, Activation::Protocol);
        assert_eq!(t.progress.as_ref().and_then(|p| p.value), Some(0.6));
        assert!(t.silent);
        assert_eq!(t.popup_ms(), None);
    }

    #[test]
    fn legacy_and_odd_toasts() {
        let t = parse_toast(r#"<toast><visual><binding template="ToastText02"><text id="1">Hello</text><text id="2">World</text></binding></visual></toast>"#).unwrap();
        assert_eq!((t.title.as_str(), t.body.len()), ("Hello", 1));
        assert_eq!(t.popup_ms(), Some(5000));
        let t = parse_toast(r#"<toast activationType="protocol" launch="ms-settings:" duration="long"><visual><binding template="ToastGeneric"/></visual></toast>"#).unwrap();
        assert_eq!(t.activation, Activation::Protocol);
        assert_eq!(t.popup_ms(), Some(25_000));
        assert!(t.title.is_empty());
        assert!(parse_toast("<tile/>").is_none());
        assert!(parse_toast("not xml").is_none());
    }

    fn n(id: i64, app: &str, arrival: i64) -> Notification {
        Notification { id, app: app.into(), arrival, tag: String::new(), group: String::new(), toast: Toast::default() }
    }

    #[test]
    fn grouping_and_ages() {
        let list = vec![n(1, "A", 10), n(2, "B", 30), n(3, "a", 20), n(4, "B", 5)];
        let g = group_by_app(&list);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].0, "B");
        assert_eq!(g[0].1.iter().map(|n| n.id).collect::<Vec<_>>(), vec![2, 4]);
        assert_eq!(g[1].1.iter().map(|n| n.id).collect::<Vec<_>>(), vec![3, 1]);
        let s = FILETIME_PER_SEC;
        assert_eq!(age_text(100 * s, 90 * s), "Now");
        assert_eq!(age_text(1000 * s, 100 * s), "15m ago");
        assert_eq!(age_text(10_000 * s, 0), "2h ago");
        assert_eq!(age_text(100_000 * s, 0), "Yesterday");
        assert_eq!(age_text(400_000 * s, 0), "4 days ago");
        assert_eq!(fresh(&list, &[2], 10), vec![1, 3]);
    }

    #[test]
    fn app_names() {
        assert_eq!(fallback_app_name(r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\WindowsPowerShell\v1.0\powershell.exe"), "powershell");
        assert_eq!(fallback_app_name("Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"), "WindowsCalculator");
        assert_eq!(fallback_app_name("MicrosoftWindows.Client.CBS_cw5n1h2txyewy!Global.SnapLayout"), "SnapLayout");
        assert_eq!(fallback_app_name("Windows.SystemToast.LowDisk"), "LowDisk");
    }
}
