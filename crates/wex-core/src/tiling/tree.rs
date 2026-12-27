//! i3's tree: containers split sideways or downwards, or show one child at
//! a time as tabs or a stack, nested as deep as you split them.
//!
//! Only i3's documented behaviour is followed here (its user guide), not
//! its code: new windows open next to the focused one; `split` wraps the
//! focused window in a new container (or turns a one-child container);
//! focus and move climb to the nearest container running the way you go;
//! a move past a leaf swaps, into a container enters it, and off the edge
//! moves up a level (or to the next monitor at the top).

use super::{split_rect, Arranged, Deco, Dir, Metrics, Placement, Tab, WinId};
use crate::geom::Rect;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConLayout {
    SplitH,
    SplitV,
    Tabbed,
    Stacked,
}

impl ConLayout {
    /// Left and right move along a sideways split or tabs; up and down
    /// along a downward split or a stack.
    fn runs(self, d: Dir) -> bool {
        match self {
            ConLayout::SplitH | ConLayout::Tabbed => d.horizontal(),
            ConLayout::SplitV | ConLayout::Stacked => !d.horizontal(),
        }
    }

    fn split_for(d: Dir) -> ConLayout {
        if d.horizontal() {
            ConLayout::SplitH
        } else {
            ConLayout::SplitV
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Kind {
    Win(WinId),
    Con {
        layout: ConLayout,
        /// The split it goes back to from tabbed or stacked.
        last_split: ConLayout,
        children: Vec<usize>,
        /// The child focused last.
        focus: usize,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct Node {
    parent: Option<usize>,
    kind: Kind,
    /// Its share of the parent's split.
    weight: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tree {
    nodes: Vec<Option<Node>>,
    root: usize,
    /// The focused node: a window, or a container after `focus parent`.
    focus: usize,
}

impl Tree {
    pub fn new(landscape: bool) -> Tree {
        let split = if landscape { ConLayout::SplitH } else { ConLayout::SplitV };
        let root = Node { parent: None, kind: Kind::Con { layout: split, last_split: split, children: Vec::new(), focus: 0 }, weight: 1.0 };
        Tree { nodes: vec![Some(root)], root: 0, focus: 0 }
    }

    fn node(&self, id: usize) -> &Node {
        self.nodes[id].as_ref().expect("live node")
    }

    fn node_mut(&mut self, id: usize) -> &mut Node {
        self.nodes[id].as_mut().expect("live node")
    }

    fn alloc(&mut self, n: Node) -> usize {
        if let Some(i) = self.nodes.iter().position(Option::is_none) {
            self.nodes[i] = Some(n);
            i
        } else {
            self.nodes.push(Some(n));
            self.nodes.len() - 1
        }
    }

    fn children(&self, id: usize) -> &[usize] {
        match &self.node(id).kind {
            Kind::Con { children, .. } => children,
            Kind::Win(_) => &[],
        }
    }

    fn children_mut(&mut self, id: usize) -> &mut Vec<usize> {
        match &mut self.node_mut(id).kind {
            Kind::Con { children, .. } => children,
            Kind::Win(_) => unreachable!("a window has no children"),
        }
    }

    fn is_con(&self, id: usize) -> bool {
        matches!(self.node(id).kind, Kind::Con { .. })
    }

    fn layout(&self, id: usize) -> ConLayout {
        match self.node(id).kind {
            Kind::Con { layout, .. } => layout,
            Kind::Win(_) => ConLayout::SplitH,
        }
    }

    fn set_layout(&mut self, id: usize, l: ConLayout) {
        if let Kind::Con { layout, last_split, .. } = &mut self.node_mut(id).kind {
            *layout = l;
            if matches!(l, ConLayout::SplitH | ConLayout::SplitV) {
                *last_split = l;
            }
        }
    }

    fn con_focus(&self, id: usize) -> usize {
        match self.node(id).kind {
            Kind::Con { focus, .. } => focus,
            Kind::Win(_) => 0,
        }
    }

    fn parent(&self, id: usize) -> Option<usize> {
        self.node(id).parent
    }

    fn pos(&self, parent: usize, child: usize) -> usize {
        self.children(parent).iter().position(|c| *c == child).expect("child of its parent")
    }

    fn find(&self, w: WinId) -> Option<usize> {
        self.nodes.iter().position(|n| matches!(n, Some(Node { kind: Kind::Win(x), .. }) if *x == w))
    }

    /// Down through each container's last-focused child to a window (or
    /// an empty container).
    fn leaf_of(&self, mut id: usize) -> usize {
        while let Kind::Con { children, focus, .. } = &self.node(id).kind {
            match children.get(*focus).or(children.last()) {
                Some(c) => id = *c,
                None => break,
            }
        }
        id
    }

    fn win_of(&self, id: usize) -> Option<WinId> {
        match self.node(self.leaf_of(id)).kind {
            Kind::Win(w) => Some(w),
            Kind::Con { .. } => None,
        }
    }

    fn set_focus(&mut self, id: usize) {
        self.focus = id;
        let mut cur = id;
        while let Some(p) = self.parent(cur) {
            let i = self.pos(p, cur);
            if let Kind::Con { focus, .. } = &mut self.node_mut(p).kind {
                *focus = i;
            }
            cur = p;
        }
    }

    fn collect(&self, id: usize, out: &mut Vec<WinId>) {
        match &self.node(id).kind {
            Kind::Win(w) => out.push(*w),
            Kind::Con { children, .. } => {
                for c in children {
                    self.collect(*c, out);
                }
            }
        }
    }

    pub fn windows(&self) -> Vec<WinId> {
        let mut out = Vec::new();
        self.collect(self.root, &mut out);
        out
    }

    pub fn focused(&self) -> Option<WinId> {
        self.win_of(self.focus)
    }

    /// The layout of the container holding the focus, for tests and the
    /// shell's status.
    pub fn focused_parent_layout(&self) -> ConLayout {
        self.layout(self.parent(self.focus).unwrap_or(self.root))
    }

    /// How deep the focused node sits (the root's children are at 1).
    pub fn depth(&self) -> usize {
        let mut d = 0;
        let mut cur = self.focus;
        while let Some(p) = self.parent(cur) {
            d += 1;
            cur = p;
        }
        d
    }

    fn mean_weight(&self, con: usize) -> f32 {
        let c = self.children(con);
        if c.is_empty() {
            1.0
        } else {
            c.iter().map(|i| self.node(*i).weight).sum::<f32>() / c.len() as f32
        }
    }

    fn insert(&mut self, con: usize, at: usize, child: usize) {
        let w = self.mean_weight(con);
        self.node_mut(child).weight = w;
        self.node_mut(child).parent = Some(con);
        let kids = self.children_mut(con);
        let at = at.min(kids.len());
        kids.insert(at, child);
    }

    /// Take `id` out of its parent (it stays allocated).
    fn detach(&mut self, id: usize) -> Option<usize> {
        let p = self.parent(id)?;
        let i = self.pos(p, id);
        self.children_mut(p).remove(i);
        if let Kind::Con { focus, children, .. } = &mut self.node_mut(p).kind {
            if *focus > i || *focus >= children.len() {
                *focus = focus.saturating_sub(1);
            }
        }
        self.node_mut(id).parent = None;
        Some(p)
    }

    /// Drop emptied containers up from `id`, and containers holding just
    /// one container (i3 flattens those too).
    fn cleanup(&mut self, mut id: usize) {
        while id != self.root && self.nodes[id].is_some() && self.children(id).is_empty() {
            let p = self.detach(id).expect("non-root has a parent");
            self.nodes[id] = None;
            id = p;
        }
        self.flatten(self.root);
    }

    fn flatten(&mut self, id: usize) {
        let kids = self.children(id).to_vec();
        for k in kids {
            self.flatten(k);
        }
        if id == self.root || !self.is_con(id) {
            return;
        }
        let kids = self.children(id);
        if kids.len() == 1 && self.is_con(kids[0]) {
            let only = kids[0];
            let p = self.parent(id).expect("non-root has a parent");
            let i = self.pos(p, id);
            let w = self.node(id).weight;
            self.children_mut(p)[i] = only;
            let n = self.node_mut(only);
            n.parent = Some(p);
            n.weight = w;
            self.nodes[id] = None;
            if self.focus == id {
                self.focus = only;
            }
        }
    }

    pub fn add(&mut self, w: WinId) {
        let id = self.alloc(Node { parent: None, kind: Kind::Win(w), weight: 1.0 });
        let f = self.focus;
        let (con, at) = if self.is_con(f) {
            let n = self.children(f).len();
            let at = if n == 0 { 0 } else { self.con_focus(f) + 1 };
            (f, at)
        } else {
            let p = self.parent(f).unwrap_or(self.root);
            (p, self.pos(p, f) + 1)
        };
        self.insert(con, at, id);
        self.set_focus(id);
    }

    pub fn remove(&mut self, w: WinId) -> bool {
        let Some(id) = self.find(w) else { return false };
        let had_focus = self.focus == id || self.is_ancestor(id, self.focus);
        let p = self.detach(id).expect("a window has a parent");
        self.nodes[id] = None;
        self.cleanup(p);
        if had_focus || self.nodes[self.focus].is_none() {
            // The container that held it, if it's still there, else the root.
            let at = if self.nodes[p].is_some() { p } else { self.root };
            let leaf = self.leaf_of(at);
            self.set_focus(leaf);
        }
        true
    }

    fn is_ancestor(&self, anc: usize, mut id: usize) -> bool {
        while let Some(p) = self.nodes[id].as_ref().and_then(|n| n.parent) {
            if p == anc {
                return true;
            }
            id = p;
        }
        false
    }

    pub fn focus(&mut self, w: WinId) -> bool {
        match self.find(w) {
            Some(id) => {
                self.set_focus(id);
                true
            }
            None => false,
        }
    }

    pub fn focus_dir(&mut self, d: Dir, _area: Rect, _m: &Metrics) -> Option<WinId> {
        let mut cur = self.focus;
        while let Some(p) = self.parent(cur) {
            if self.layout(p).runs(d) {
                let i = self.pos(p, cur);
                let next = if d.forward() { i.checked_add(1) } else { i.checked_sub(1) };
                if let Some(&target) = next.and_then(|n| self.children(p).get(n)) {
                    let leaf = self.leaf_of(target);
                    self.set_focus(leaf);
                    return self.focused();
                }
            }
            cur = p;
        }
        None
    }

    pub fn move_dir(&mut self, d: Dir, _area: Rect, _m: &Metrics) -> bool {
        let node = self.focus;
        let Some(parent) = self.parent(node) else { return false };
        if self.layout(parent).runs(d) {
            let i = self.pos(parent, node);
            let s = if d.forward() { i.checked_add(1) } else { i.checked_sub(1) };
            if let Some(&sib) = s.and_then(|s| self.children(parent).get(s)) {
                if self.is_con(sib) {
                    // Into the container beside it.
                    self.detach(node);
                    let at = if self.layout(sib).runs(d) {
                        if d.forward() {
                            0
                        } else {
                            self.children(sib).len()
                        }
                    } else {
                        self.con_focus(sib) + 1
                    };
                    self.insert(sib, at, node);
                    self.set_focus(node);
                    self.cleanup(parent);
                    return true;
                }
                self.children_mut(parent).swap(i, s.expect("checked"));
                self.set_focus(node);
                return true;
            }
        }
        // Off the edge of its container: up to the nearest one running
        // this way, beside the branch it came from.
        let mut below = parent;
        while let Some(anc) = self.parent(below) {
            if self.layout(anc).runs(d) {
                self.detach(node);
                let i = self.pos(anc, below);
                self.insert(anc, if d.forward() { i + 1 } else { i }, node);
                self.set_focus(node);
                self.cleanup(parent);
                return true;
            }
            below = anc;
        }
        // At the top. A root running this way: on to the next monitor.
        let root = self.root;
        if self.layout(root).runs(d) || self.children(root).len() < 2 {
            return false;
        }
        // A root running across: turn it, wrapping what was there.
        self.detach(node);
        let old = self.layout(root);
        let rest = std::mem::take(self.children_mut(root));
        let wrap = self.alloc(Node {
            parent: Some(root),
            kind: Kind::Con { layout: old, last_split: old, children: rest.clone(), focus: 0 },
            weight: 1.0,
        });
        for c in rest {
            self.node_mut(c).parent = Some(wrap);
        }
        self.children_mut(root).push(wrap);
        self.set_layout(root, ConLayout::split_for(d));
        let at = if d.forward() { 1 } else { 0 };
        self.insert(root, at, node);
        self.set_focus(node);
        // Its old container may be empty now (it can sit inside the wrap).
        self.cleanup(parent);
        true
    }

    /// Swap two windows' places (a drag onto another window).
    pub fn swap(&mut self, a: WinId, b: WinId) -> bool {
        let (Some(na), Some(nb)) = (self.find(a), self.find(b)) else { return false };
        if na == nb {
            return false;
        }
        self.node_mut(na).kind = Kind::Win(b);
        self.node_mut(nb).kind = Kind::Win(a);
        true
    }

    pub fn resize(&mut self, d: Dir, step: f32, _area: Rect, _m: &Metrics) -> bool {
        let want = if d.horizontal() { ConLayout::SplitH } else { ConLayout::SplitV };
        let by = if d.forward() { step } else { -step };
        let mut cur = self.focus;
        while let Some(p) = self.parent(cur) {
            if self.layout(p) == want && self.children(p).len() > 1 {
                let i = self.pos(p, cur);
                let kids = self.children(p).to_vec();
                let mut ws: Vec<f32> = kids.iter().map(|k| self.node(*k).weight).collect();
                if super::reweigh(&mut ws, i, by) {
                    for (k, w) in kids.iter().zip(ws) {
                        self.node_mut(*k).weight = w;
                    }
                    return true;
                }
                return false;
            }
            cur = p;
        }
        false
    }

    pub fn split(&mut self, vertical: bool) {
        let l = if vertical { ConLayout::SplitV } else { ConLayout::SplitH };
        let node = self.focus;
        let Some(p) = self.parent(node) else {
            self.set_layout(self.root, l);
            return;
        };
        if self.children(p).len() == 1 {
            self.set_layout(p, l);
            return;
        }
        let i = self.pos(p, node);
        let w = self.node(node).weight;
        let con =
            self.alloc(Node { parent: Some(p), kind: Kind::Con { layout: l, last_split: l, children: vec![node], focus: 0 }, weight: w });
        self.children_mut(p)[i] = con;
        let n = self.node_mut(node);
        n.parent = Some(con);
        n.weight = 1.0;
        self.set_focus(node);
    }

    /// The container a layout command changes: the focused node's parent
    /// (or the root).
    fn layout_target(&self) -> usize {
        self.parent(self.focus).unwrap_or(self.root)
    }

    pub fn tabbed(&mut self, stacked: bool) {
        let t = self.layout_target();
        self.set_layout(t, if stacked { ConLayout::Stacked } else { ConLayout::Tabbed });
    }

    pub fn toggle_split(&mut self) {
        let t = self.layout_target();
        let next = match self.node(t).kind {
            Kind::Con { layout: ConLayout::Tabbed | ConLayout::Stacked, last_split, .. } => last_split,
            Kind::Con { layout: ConLayout::SplitH, .. } => ConLayout::SplitV,
            _ => ConLayout::SplitH,
        };
        self.set_layout(t, next);
    }

    pub fn focus_parent(&mut self) -> bool {
        match self.parent(self.focus) {
            Some(p) if p != self.root => {
                self.set_focus(p);
                true
            }
            _ => false,
        }
    }

    pub fn focused_group(&self) -> Vec<WinId> {
        let mut out = Vec::new();
        if self.focus != self.root {
            self.collect(self.focus, &mut out);
        }
        out
    }

    pub fn arrange(&self, area: Rect, m: &Metrics) -> Arranged {
        let mut out = Arranged::default();
        let r = area.inset(m.outer, m.outer);
        self.place(self.root, r, true, m, &mut out);
        out
    }

    fn holds_focus(&self, id: usize) -> bool {
        self.focus == id || self.is_ancestor(id, self.focus)
    }

    fn place(&self, id: usize, r: Rect, shown: bool, m: &Metrics, out: &mut Arranged) {
        match &self.node(id).kind {
            Kind::Win(w) => out.places.push(Placement { win: *w, rect: r, shown }),
            Kind::Con { layout, children, focus, .. } => {
                if children.is_empty() {
                    return;
                }
                match layout {
                    ConLayout::SplitH | ConLayout::SplitV => {
                        let ws: Vec<f32> = children.iter().map(|c| self.node(*c).weight).collect();
                        let rects = split_rect(r, *layout == ConLayout::SplitH, m.inner, &ws);
                        for (c, cr) in children.iter().zip(rects) {
                            self.place(*c, cr, shown, m, out);
                        }
                    }
                    ConLayout::Tabbed | ConLayout::Stacked => {
                        let stacked = *layout == ConLayout::Stacked;
                        let n = children.len();
                        let bar_h = if stacked { m.tab_h * n as f32 } else { m.tab_h };
                        let bar = Rect::new(r.x, r.y, r.w, bar_h.min(r.h));
                        let content = Rect::new(r.x, r.y + bar.h, r.w, (r.h - bar.h).max(0.0));
                        let focus = (*focus).min(n - 1);
                        if shown && m.tab_h > 0.0 {
                            let tabs = children
                                .iter()
                                .enumerate()
                                .filter_map(|(i, c)| {
                                    let rect = if stacked {
                                        Rect::new(r.x, r.y + m.tab_h * i as f32, r.w, m.tab_h)
                                    } else {
                                        let w = r.w / n as f32;
                                        Rect::new(r.x + w * i as f32, r.y, w, m.tab_h)
                                    };
                                    self.win_of(*c).map(|win| Tab { win, rect, focused: i == focus })
                                })
                                .collect();
                            out.decos.push(Deco { rect: bar, tabs, stacked, active: self.holds_focus(id) });
                        }
                        // Hidden ones first, so the shown one ends up on top.
                        for (i, c) in children.iter().enumerate() {
                            if i != focus {
                                self.place(*c, content, false, m, out);
                            }
                        }
                        self.place(children[focus], content, shown, m, out);
                    }
                }
            }
        }
    }
}
