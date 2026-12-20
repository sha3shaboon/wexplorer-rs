//! Accessibility trees: what each shell surface tells screen readers and
//! other UI Automation clients.
//!
//! A surface describes itself as a small tree of [`Node`]s (role, name,
//! screen rectangle, state and the actions it supports). The Windows layer
//! serves the tree through one generic UI Automation provider, so a surface
//! only has to say what it shows, not how UIA wants it.

use crate::geom::PxRect;

/// What kind of control a node is (mapped to a UIA control type).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Role {
    #[default]
    Pane,
    Window,
    Button,
    /// A button with an on/off state (quick settings tiles).
    ToggleButton,
    /// A button that opens a menu or flyout.
    SplitButton,
    MenuBar,
    Menu,
    MenuItem,
    List,
    ListItem,
    Tree,
    TreeItem,
    Edit,
    Text,
    ToolBar,
    Group,
    Slider,
    Tab,
    TabItem,
    Image,
    Calendar,
    DataItem,
    Header,
    StatusBar,
    TitleBar,
    Custom,
}

impl Role {
    /// Every role, in the order a control type maps back to one (the plain
    /// button before the toggle button that shares its control type).
    pub const ALL: [Role; 26] = [
        Role::Pane,
        Role::Window,
        Role::Button,
        Role::ToggleButton,
        Role::SplitButton,
        Role::MenuBar,
        Role::Menu,
        Role::MenuItem,
        Role::List,
        Role::ListItem,
        Role::Tree,
        Role::TreeItem,
        Role::Edit,
        Role::Text,
        Role::ToolBar,
        Role::Group,
        Role::Slider,
        Role::Tab,
        Role::TabItem,
        Role::Image,
        Role::Calendar,
        Role::DataItem,
        Role::Header,
        Role::StatusBar,
        Role::TitleBar,
        Role::Custom,
    ];

    /// The role as a client sees it: a toggle button is a button with the
    /// Toggle pattern.
    pub fn canonical(self) -> Role {
        match self {
            Role::ToggleButton => Role::Button,
            r => r,
        }
    }
}

/// One accessible element.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Node {
    /// Unique within its tree and stable while the element exists. The root is 0.
    pub id: u32,
    /// The parent's id (the root's parent is itself).
    pub parent: u32,
    pub role: Role,
    pub name: String,
    /// Extra description (UIA HelpText).
    pub help: String,
    /// Keyboard shortcut text, e.g. "Win+A".
    pub shortcut: String,
    /// Screen rectangle in physical pixels.
    pub rect: PxRect,
    pub focusable: bool,
    pub focused: bool,
    pub disabled: bool,
    /// Supports the Invoke pattern (a click).
    pub invoke: bool,
    /// Supports the Toggle pattern: Some(on).
    pub toggle: Option<bool>,
    /// Supports the ExpandCollapse pattern: Some(expanded).
    pub expanded: Option<bool>,
    /// Supports the Value pattern: the text, and whether it can be set.
    pub value: Option<(String, bool)>,
    /// Supports the RangeValue pattern: (value, min, max, step).
    pub range: Option<(f64, f64, f64, f64)>,
    /// Supports the SelectionItem pattern: Some(selected).
    pub selected: Option<bool>,
    /// Supports the Text pattern over the value's text: the selection, as
    /// character offsets (equal: the caret).
    pub text_sel: Option<(usize, usize)>,
}

impl Node {
    pub fn new(id: u32, role: Role, name: impl Into<String>, rect: PxRect) -> Node {
        Node { id, role, name: name.into(), rect, ..Default::default() }
    }
    /// A clickable button: focusable and invokable.
    pub fn button(id: u32, name: impl Into<String>, rect: PxRect) -> Node {
        Node { focusable: true, invoke: true, ..Node::new(id, Role::Button, name, rect) }
    }
    pub fn item(id: u32, role: Role, name: impl Into<String>, rect: PxRect) -> Node {
        Node { focusable: true, invoke: true, ..Node::new(id, role, name, rect) }
    }
    pub fn with_help(mut self, help: impl Into<String>) -> Node {
        self.help = help.into();
        self
    }
    pub fn with_toggle(mut self, on: bool) -> Node {
        self.toggle = Some(on);
        self
    }
    pub fn with_expanded(mut self, expanded: bool) -> Node {
        self.expanded = Some(expanded);
        self
    }
    /// A text box: its text (Value pattern) and its selection (Text
    /// pattern), in character offsets.
    pub fn with_text(mut self, text: impl Into<String>, editable: bool, sel: (usize, usize)) -> Node {
        self.value = Some((text.into(), editable));
        self.text_sel = Some((sel.0.min(sel.1), sel.0.max(sel.1)));
        self
    }
    pub fn with_value(mut self, text: impl Into<String>, editable: bool) -> Node {
        self.value = Some((text.into(), editable));
        self
    }
    pub fn with_range(mut self, value: f64, min: f64, max: f64, step: f64) -> Node {
        self.range = Some((value, min, max, step));
        self
    }
    pub fn with_selected(mut self, selected: bool) -> Node {
        self.selected = Some(selected);
        self
    }
    pub fn with_focus(mut self, focused: bool) -> Node {
        self.focusable = true;
        self.focused = focused;
        self
    }
    pub fn with_shortcut(mut self, keys: impl Into<String>) -> Node {
        self.shortcut = keys.into();
        self
    }
    pub fn disabled(mut self, disabled: bool) -> Node {
        self.disabled = disabled;
        self
    }
}

/// A surface's tree. Nodes keep insertion order, which is the reading order
/// of siblings.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Tree {
    pub nodes: Vec<Node>,
}

/// What a client asked an element to do. The surface carries it out later
/// on its own message loop.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Invoke,
    Toggle,
    Expand,
    Collapse,
    Select,
    SetValue(String),
    SetRange(f64),
    Focus,
    /// Select characters `start..end` of a text box (equal: put the caret).
    SelectText(usize, usize),
}

impl Tree {
    /// A tree with just the root (the surface's window).
    pub fn new(role: Role, name: impl Into<String>, rect: PxRect) -> Tree {
        Tree { nodes: vec![Node::new(0, role, name, rect)] }
    }

    pub fn root(&self) -> &Node {
        &self.nodes[0]
    }

    /// Add `node` under `parent` and return its id. A node with an id that
    /// is taken, or under a parent that is not there, is ignored.
    pub fn add(&mut self, parent: u32, mut node: Node) -> u32 {
        let id = node.id;
        if id == 0 || self.find(id).is_some() || self.find(parent).is_none() {
            return id;
        }
        node.parent = parent;
        self.nodes.push(node);
        id
    }

    fn index(&self, id: u32) -> Option<usize> {
        self.nodes.iter().position(|n| n.id == id)
    }

    pub fn find(&self, id: u32) -> Option<&Node> {
        self.index(id).map(|i| &self.nodes[i])
    }

    pub fn find_by_name(&self, name: &str) -> Option<&Node> {
        self.nodes.iter().find(|n| n.name == name)
    }

    pub fn children(&self, id: u32) -> impl Iterator<Item = &Node> {
        self.nodes.iter().filter(move |n| n.parent == id && n.id != id)
    }

    pub fn parent(&self, id: u32) -> Option<&Node> {
        let n = self.find(id)?;
        if n.id == 0 {
            None
        } else {
            self.find(n.parent)
        }
    }

    pub fn first_child(&self, id: u32) -> Option<&Node> {
        self.children(id).next()
    }

    pub fn last_child(&self, id: u32) -> Option<&Node> {
        self.children(id).last()
    }

    pub fn next_sibling(&self, id: u32) -> Option<&Node> {
        let p = self.parent(id)?.id;
        let mut it = self.children(p).skip_while(|n| n.id != id);
        it.next();
        it.next()
    }

    pub fn previous_sibling(&self, id: u32) -> Option<&Node> {
        let p = self.parent(id)?.id;
        let mut prev = None;
        for n in self.children(p) {
            if n.id == id {
                return prev;
            }
            prev = Some(n);
        }
        None
    }

    /// The deepest node whose rectangle holds the screen point (the root if
    /// none of its descendants does, None outside the root).
    pub fn hit(&self, x: i32, y: i32) -> Option<&Node> {
        let root = self.root();
        if !root.rect.contains(x, y) {
            return None;
        }
        let mut at = root;
        'down: loop {
            // Later siblings are drawn on top: search from the end.
            let kids: Vec<&Node> = self.children(at.id).collect();
            for k in kids.into_iter().rev() {
                if !k.rect.is_empty() && k.rect.contains(x, y) {
                    at = k;
                    continue 'down;
                }
            }
            return Some(at);
        }
    }

    pub fn focused(&self) -> Option<&Node> {
        self.nodes.iter().skip(1).find(|n| n.focused)
    }

    /// The path of names from the root to `id`, for logs and tests.
    pub fn path(&self, id: u32) -> Vec<&str> {
        let mut out = Vec::new();
        let mut at = self.find(id);
        while let Some(n) = at {
            out.push(n.name.as_str());
            at = self.parent(n.id);
        }
        out.reverse();
        out
    }

    /// Ids of the nodes in depth-first reading order.
    pub fn walk(&self) -> Vec<u32> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut stack = vec![0u32];
        while let Some(id) = stack.pop() {
            out.push(id);
            let kids: Vec<u32> = self.children(id).map(|n| n.id).collect();
            stack.extend(kids.into_iter().rev());
        }
        out
    }

    /// The nodes that a client cannot use: no name on an interactive
    /// element, or a rectangle outside the root.
    pub fn problems(&self) -> Vec<String> {
        let root = self.root().rect;
        let mut out = Vec::new();
        for n in self.nodes.iter().skip(1) {
            let interactive = n.invoke || n.toggle.is_some() || n.expanded.is_some() || n.value.is_some() || n.range.is_some();
            if interactive && n.name.trim().is_empty() {
                out.push(format!("node {} ({:?}) has no name", n.id, n.role));
            }
            if !n.rect.is_empty() && !root.is_empty() && !root.intersects(&n.rect) {
                out.push(format!("node {} \"{}\" lies outside its window", n.id, n.name));
            }
        }
        out
    }
}

/// Ids made of a category and an index, so a surface's ids stay stable as
/// its lists change length (category 1..=255, index below 2^24).
pub const fn id(category: u32, index: usize) -> u32 {
    (category << 24) | (index as u32 & 0x00ff_ffff)
}

/// The category and index of an id made with [`id`].
pub const fn split_id(id: u32) -> (u32, usize) {
    (id >> 24, (id & 0x00ff_ffff) as usize)
}

/// The whole tree as text, one node a line, indented by depth (what the
/// UIA test client prints for the same window, to compare).
pub fn dump(t: &Tree) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![(0u32, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        let Some(n) = t.find(id) else { continue };
        out.push(dump_line(n, depth));
        let kids: Vec<u32> = t.children(id).map(|c| c.id).collect();
        stack.extend(kids.into_iter().rev().map(|k| (k, depth + 1)));
    }
    out
}

/// Escape a name for one line of the text dump that the test client prints.
pub fn dump_line(n: &Node, depth: usize) -> String {
    let mut s = format!("{}{:?} \"{}\"", "  ".repeat(depth), n.role.canonical(), n.name.replace(['\r', '\n'], " "));
    if let Some(on) = n.toggle {
        s.push_str(if on { " [on]" } else { " [off]" });
    }
    if let Some(e) = n.expanded {
        s.push_str(if e { " [expanded]" } else { " [collapsed]" });
    }
    if let Some((v, _)) = &n.value {
        s.push_str(&format!(" value=\"{v}\""));
    }
    if let Some((v, _, _, _)) = n.range {
        s.push_str(&format!(" range={v}"));
    }
    if n.selected == Some(true) {
        s.push_str(" [selected]");
    }
    if n.focused {
        s.push_str(" [focused]");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Tree {
        let mut t = Tree::new(Role::Pane, "Taskbar", PxRect::new(0, 1032, 1920, 1080));
        let apps = t.add(0, Node::new(id(1, 0), Role::ToolBar, "Running applications", PxRect::new(100, 1032, 600, 1080)));
        t.add(apps, Node::button(id(2, 0), "Notepad", PxRect::new(100, 1032, 148, 1080)));
        t.add(apps, Node::button(id(2, 1), "Terminal", PxRect::new(148, 1032, 196, 1080)).with_focus(true));
        t.add(apps, Node::button(id(2, 2), "Edge", PxRect::new(196, 1032, 244, 1080)));
        t.add(0, Node::button(id(3, 0), "Clock", PxRect::new(1800, 1032, 1900, 1080)).with_expanded(false));
        t
    }

    #[test]
    fn navigation() {
        let t = sample();
        assert_eq!(t.first_child(0).unwrap().name, "Running applications");
        assert_eq!(t.last_child(0).unwrap().name, "Clock");
        assert_eq!(t.next_sibling(id(2, 0)).unwrap().name, "Terminal");
        assert_eq!(t.next_sibling(id(2, 2)), None);
        assert_eq!(t.previous_sibling(id(2, 1)).unwrap().name, "Notepad");
        assert_eq!(t.previous_sibling(id(2, 0)), None);
        assert_eq!(t.parent(id(2, 1)).unwrap().id, id(1, 0));
        assert_eq!(t.parent(0), None);
        assert_eq!(t.next_sibling(0), None);
        assert_eq!(t.focused().unwrap().name, "Terminal");
        assert_eq!(t.path(id(2, 2)), vec!["Taskbar", "Running applications", "Edge"]);
    }

    #[test]
    fn add_rejects_bad_nodes() {
        let mut t = sample();
        let n = t.nodes.len();
        t.add(0, Node::button(id(2, 0), "Duplicate", PxRect::default()));
        t.add(999, Node::button(id(9, 9), "Orphan", PxRect::default()));
        t.add(0, Node::button(0, "Second root", PxRect::default()));
        assert_eq!(t.nodes.len(), n);
    }

    #[test]
    fn hit_finds_deepest() {
        let t = sample();
        assert_eq!(t.hit(150, 1050).unwrap().name, "Terminal");
        assert_eq!(t.hit(400, 1050).unwrap().name, "Running applications");
        assert_eq!(t.hit(1000, 1050).unwrap().name, "Taskbar");
        assert_eq!(t.hit(1000, 10), None);
    }

    #[test]
    fn walk_is_reading_order() {
        let t = sample();
        let names: Vec<&str> = t.walk().iter().map(|&i| t.find(i).unwrap().name.as_str()).collect();
        assert_eq!(names, vec!["Taskbar", "Running applications", "Notepad", "Terminal", "Edge", "Clock"]);
    }

    #[test]
    fn problems_and_ids() {
        let mut t = sample();
        assert!(t.problems().is_empty());
        t.add(0, Node::button(id(4, 0), " ", PxRect::new(0, 1032, 10, 1080)));
        t.add(0, Node::new(id(4, 1), Role::Text, "Far", PxRect::new(0, 0, 10, 10)));
        assert_eq!(t.problems().len(), 2);
        assert_eq!(split_id(id(7, 123)), (7, 123));
        assert_ne!(id(1, 0), 0);
        assert_eq!(dump_line(t.find(id(3, 0)).unwrap(), 1), "  Button \"Clock\" [collapsed]");
        let d = dump(&sample());
        assert_eq!(d.len(), 6);
        assert_eq!(d[0], "Pane \"Taskbar\"");
        assert_eq!(d[3], "    Button \"Terminal\" [focused]");
        assert_eq!(Role::ToggleButton.canonical(), Role::Button);
        assert_eq!(Role::ALL.iter().position(|r| *r == Role::Button), Some(2));
    }
}
