//! The protocol between the shell and its context-menu host process.
//!
//! Shell extensions (`IContextMenu` handlers from other vendors) run in a
//! separate process, so a slow or crashing one cannot freeze or kill the
//! shell. The two talk over the host's stdin and stdout, one message per
//! line. Fields are tab-separated and escaped; a menu travels as a flat
//! list of records with depths.

use crate::menu::MenuItem;

/// What the menu is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// Items, by parsing name (a path, or `::{CLSID}` for system folders).
    Items(Vec<String>),
    /// The background of a folder; `"desktop"` is the merged desktop.
    Background(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Menu {
        req: u64,
        target: Target,
    },
    /// Run command `id` of menu `req`; (x, y) is where the user clicked.
    Invoke {
        req: u64,
        id: u32,
        x: i32,
        y: i32,
    },
    /// The shell no longer needs menu `req`.
    Release {
        req: u64,
    },
    /// Run a canonical verb (such as `properties`) on items without showing a menu.
    Verb {
        req: u64,
        verb: String,
        items: Vec<String>,
    },
    /// Self-test only: stop answering for a while, or crash.
    Hang {
        ms: u64,
    },
    Crash,
}

/// One entry of a menu built by the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Node {
    Item { id: u32, label: String, verb: String, enabled: bool, checked: bool },
    Sub { label: String, enabled: bool, children: Vec<Node> },
    Separator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Ready {
        pid: u32,
    },
    /// The menu, or an empty list with `error` set.
    Menu {
        req: u64,
        ms: u32,
        nodes: Vec<Node>,
        error: Option<String>,
    },
    Invoked {
        req: u64,
        id: u32,
        error: Option<String>,
    },
}

const REC: char = '\u{1E}';
const FIELD: char = '\u{1F}';

/// Escape so the text holds no tab, newline or record/field separator.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            REC => out.push_str("\\R"),
            FIELD => out.push_str("\\F"),
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('t') => out.push('\t'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('R') => out.push(REC),
            Some('F') => out.push(FIELD),
            Some(o) => out.push(o),
            None => {}
        }
    }
    out
}

fn line(fields: &[String]) -> String {
    fields.iter().map(|f| escape(f)).collect::<Vec<_>>().join("\t")
}

fn fields(line: &str) -> Vec<String> {
    line.trim_end_matches(['\r', '\n']).split('\t').map(unescape).collect()
}

pub fn encode_request(r: &Request) -> String {
    let f: Vec<String> = match r {
        Request::Menu { req, target: Target::Items(paths) } => {
            let mut f = vec!["menu".into(), req.to_string(), "items".into()];
            f.extend(paths.iter().cloned());
            f
        }
        Request::Menu { req, target: Target::Background(folder) } => {
            vec!["menu".into(), req.to_string(), "background".into(), folder.clone()]
        }
        Request::Invoke { req, id, x, y } => vec!["invoke".into(), req.to_string(), id.to_string(), x.to_string(), y.to_string()],
        Request::Release { req } => vec!["release".into(), req.to_string()],
        Request::Verb { req, verb, items } => {
            let mut f = vec!["verb".into(), req.to_string(), verb.clone()];
            f.extend(items.iter().cloned());
            f
        }
        Request::Hang { ms } => vec!["hang".into(), ms.to_string()],
        Request::Crash => vec!["crash".into()],
    };
    line(&f)
}

pub fn decode_request(text: &str) -> Option<Request> {
    let f = fields(text);
    let num = |i: usize| f.get(i)?.parse::<u64>().ok();
    match f.first()?.as_str() {
        "menu" => {
            let req = num(1)?;
            let target = match f.get(2)?.as_str() {
                "items" if f.len() > 3 => Target::Items(f[3..].to_vec()),
                "background" => Target::Background(f.get(3)?.clone()),
                _ => return None,
            };
            Some(Request::Menu { req, target })
        }
        "invoke" => {
            Some(Request::Invoke { req: num(1)?, id: f.get(2)?.parse().ok()?, x: f.get(3)?.parse().ok()?, y: f.get(4)?.parse().ok()? })
        }
        "release" => Some(Request::Release { req: num(1)? }),
        "verb" if f.len() > 3 => Some(Request::Verb { req: num(1)?, verb: f[2].clone(), items: f[3..].to_vec() }),
        "hang" => Some(Request::Hang { ms: num(1)? }),
        "crash" => Some(Request::Crash),
        _ => None,
    }
}

fn flatten(nodes: &[Node], depth: usize, out: &mut Vec<String>) {
    for n in nodes {
        let rec = match n {
            Node::Item { id, label, verb, enabled, checked } => {
                let flags = format!("{}{}", if *enabled { "e" } else { "" }, if *checked { "c" } else { "" });
                [depth.to_string(), "a".into(), id.to_string(), flags, verb.clone(), label.clone()]
            }
            Node::Sub { label, enabled, .. } => {
                [depth.to_string(), "s".into(), "0".into(), if *enabled { "e".into() } else { String::new() }, String::new(), label.clone()]
            }
            Node::Separator => [depth.to_string(), "-".into(), "0".into(), String::new(), String::new(), String::new()],
        };
        out.push(rec.iter().map(|f| escape(f)).collect::<Vec<_>>().join(&FIELD.to_string()));
        if let Node::Sub { children, .. } = n {
            flatten(children, depth + 1, out);
        }
    }
}

/// Rebuild the tree from (depth, node) records in depth-first order.
fn unflatten(records: Vec<(usize, Node)>) -> Vec<Node> {
    fn take(records: &[(usize, Node)], pos: &mut usize, depth: usize) -> Vec<Node> {
        let mut out = Vec::new();
        while *pos < records.len() {
            let (d, node) = &records[*pos];
            if *d < depth {
                break;
            }
            *pos += 1;
            if *d > depth {
                continue; // orphan record: skip
            }
            let node = match node.clone() {
                Node::Sub { label, enabled, .. } => Node::Sub { label, enabled, children: take(records, pos, depth + 1) },
                other => other,
            };
            out.push(node);
        }
        out
    }
    let mut pos = 0;
    take(&records, &mut pos, 0)
}

pub fn encode_reply(r: &Reply) -> String {
    let f: Vec<String> = match r {
        Reply::Ready { pid } => vec!["ready".into(), pid.to_string()],
        Reply::Menu { req, ms, nodes, error } => {
            let mut recs = Vec::new();
            flatten(nodes, 0, &mut recs);
            vec!["menu".into(), req.to_string(), ms.to_string(), error.clone().unwrap_or_default(), recs.join(&REC.to_string())]
        }
        Reply::Invoked { req, id, error } => vec!["invoked".into(), req.to_string(), id.to_string(), error.clone().unwrap_or_default()],
    };
    line(&f)
}

pub fn decode_reply(text: &str) -> Option<Reply> {
    let f = fields(text);
    let error = |i: usize| f.get(i).filter(|s| !s.is_empty()).cloned();
    match f.first()?.as_str() {
        "ready" => Some(Reply::Ready { pid: f.get(1)?.parse().ok()? }),
        "invoked" => Some(Reply::Invoked { req: f.get(1)?.parse().ok()?, id: f.get(2)?.parse().ok()?, error: error(3) }),
        "menu" => {
            let req = f.get(1)?.parse().ok()?;
            let ms = f.get(2)?.parse().ok()?;
            let mut records = Vec::new();
            // The records field was escaped as a whole, so unescape it once, then split.
            let body = f.get(4).cloned().unwrap_or_default();
            for rec in body.split(REC).filter(|r| !r.is_empty()) {
                let p: Vec<String> = rec.split(FIELD).map(unescape).collect();
                if p.len() < 6 {
                    continue;
                }
                let depth: usize = p[0].parse().ok()?;
                let enabled = p[3].contains('e');
                let node = match p[1].as_str() {
                    "a" => {
                        Node::Item { id: p[2].parse().ok()?, label: p[5].clone(), verb: p[4].clone(), enabled, checked: p[3].contains('c') }
                    }
                    "s" => Node::Sub { label: p[5].clone(), enabled, children: Vec::new() },
                    _ => Node::Separator,
                };
                records.push((depth, node));
            }
            Some(Reply::Menu { req, ms, nodes: unflatten(records), error: error(3) })
        }
        _ => None,
    }
}

/// Menu items for our renderer: command ids are offset by `base`.
pub fn to_menu_items(nodes: &[Node], base: u32) -> Vec<MenuItem> {
    let items = nodes
        .iter()
        .filter_map(|n| match n {
            Node::Item { id, label, enabled, checked, .. } if !label.trim().is_empty() => {
                Some(MenuItem::action(base + id, label.clone()).enabled(*enabled).checked(*checked))
            }
            Node::Item { .. } => None,
            Node::Sub { label, enabled, children } => {
                Some(MenuItem::submenu(label.clone(), to_menu_items(children, base)).enabled(*enabled))
            }
            Node::Separator => Some(MenuItem::Separator),
        })
        .collect();
    crate::menu::tidy(items)
}

/// The canonical verb ("open", "properties"...) of command `id`, if the handler gave one.
pub fn verb_of(nodes: &[Node], id: u32) -> Option<&str> {
    nodes.iter().find_map(|n| match n {
        Node::Item { id: i, verb, .. } if *i == id => Some(verb.as_str()),
        Node::Sub { children, .. } => verb_of(children, id),
        _ => None,
    })
}

/// Is command `id` inside a submenu labelled like `label` (e.g. "New")?
pub fn in_submenu(nodes: &[Node], id: u32, label: &str) -> bool {
    nodes.iter().any(|n| match n {
        Node::Sub { label: l, children, .. } => {
            (crate::menu::strip_mnemonic(l).0.eq_ignore_ascii_case(label) && verb_of(children, id).is_some())
                || in_submenu(children, id, label)
        }
        _ => false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<Node> {
        vec![
            Node::Item { id: 1, label: "&Open".into(), verb: "open".into(), enabled: true, checked: false },
            Node::Separator,
            Node::Sub {
                label: "Se&nd to".into(),
                enabled: true,
                children: vec![
                    Node::Item { id: 5, label: "Desktop (create\tshortcut)".into(), verb: String::new(), enabled: true, checked: false },
                    Node::Sub {
                        label: "Deeper".into(),
                        enabled: false,
                        children: vec![Node::Item { id: 9, label: "x\\y\u{1E}z".into(), verb: "v".into(), enabled: true, checked: true }],
                    },
                ],
            },
            Node::Item { id: 3, label: "P&roperties".into(), verb: "properties".into(), enabled: true, checked: false },
        ]
    }

    #[test]
    fn escaping_round_trips() {
        for s in ["", "plain", "tab\there", "new\nline\r", "back\\slash\\t", "\u{1E}\u{1F}"] {
            let e = escape(s);
            assert!(!e.contains(['\t', '\n', '\u{1E}', '\u{1F}']));
            assert_eq!(unescape(&e), s);
        }
    }

    #[test]
    fn requests_round_trip() {
        let reqs = vec![
            Request::Menu { req: 7, target: Target::Items(vec![r"C:\Users\me\Desktop\a	b.txt".into(), "::{645FF040}".into()]) },
            Request::Menu { req: 8, target: Target::Background("desktop".into()) },
            Request::Invoke { req: 7, id: 31, x: -5, y: 900 },
            Request::Release { req: 7 },
            Request::Verb { req: 9, verb: "properties".into(), items: vec![r"C:\x\y z.txt".into()] },
            Request::Hang { ms: 3000 },
            Request::Crash,
        ];
        for r in reqs {
            let line = encode_request(&r);
            assert!(!line.contains('\n'));
            assert_eq!(decode_request(&line), Some(r));
        }
        assert_eq!(decode_request("menu\t1\titems"), None, "no items");
        assert_eq!(decode_request("bogus"), None);
    }

    #[test]
    fn menu_reply_round_trips() {
        let r = Reply::Menu { req: 4, ms: 120, nodes: sample(), error: None };
        let line = encode_reply(&r);
        assert!(!line.contains('\n'));
        assert_eq!(decode_reply(&line), Some(r));
        let failed = Reply::Menu { req: 5, ms: 3, nodes: vec![], error: Some("no such\tfile".into()) };
        assert_eq!(decode_reply(&encode_reply(&failed)), Some(failed));
        let inv = Reply::Invoked { req: 4, id: 3, error: None };
        assert_eq!(decode_reply(&encode_reply(&inv)), Some(inv));
        assert_eq!(decode_reply(&encode_reply(&Reply::Ready { pid: 42 })), Some(Reply::Ready { pid: 42 }));
    }

    #[test]
    fn converts_to_menu_items() {
        let items = to_menu_items(&sample(), 1000);
        assert_eq!(items.len(), 4);
        assert_eq!(items[0].id(), Some(1001));
        assert!(items[2].is_submenu());
        assert_eq!(crate::menu::find_id(&items, 1009).map(|i| i.display_label()), Some("x\\y\u{1E}z".into()));
        assert_eq!(verb_of(&sample(), 9), Some("v"));
        assert_eq!(verb_of(&sample(), 3), Some("properties"));
        assert_eq!(verb_of(&sample(), 99), None);
        assert!(in_submenu(&sample(), 5, "send to"));
        assert!(in_submenu(&sample(), 9, "Deeper"));
        assert!(!in_submenu(&sample(), 1, "send to"));
    }
}
