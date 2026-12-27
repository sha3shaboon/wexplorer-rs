use super::columns::Columns;
use super::keys::{bind, bind_resize, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SEMICOLON, VK_SPACE, VK_UP};
use super::master::Master;
use super::spiral::Spiral;
use super::tree::{ConLayout, Tree};
use super::*;

const AREA: Rect = Rect::new(0.0, 0.0, 1200.0, 800.0);
const NOGAP: Metrics = Metrics::NONE;
const TABS: Metrics = Metrics { inner: 0.0, outer: 0.0, tab_h: 20.0 };

fn rect(a: &Arranged, w: WinId) -> Rect {
    a.rect_of(w).unwrap_or_else(|| panic!("window {w} placed"))
}

fn shown(a: &Arranged) -> Vec<WinId> {
    let mut v: Vec<WinId> = a.places.iter().filter(|p| p.shown).map(|p| p.win).collect();
    v.sort();
    v
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.6
}

fn tree_of(ws: &[WinId]) -> Tree {
    let mut t = Tree::new(true);
    for w in ws {
        t.add(*w);
    }
    t
}

// ---- i3's tree ----

#[test]
fn new_windows_open_beside_the_focused_one_and_share_the_row() {
    let mut t = tree_of(&[1, 2, 3]);
    assert_eq!(t.windows(), vec![1, 2, 3]);
    assert_eq!(t.focused(), Some(3));
    t.focus(1);
    t.add(4);
    assert_eq!(t.windows(), vec![1, 4, 2, 3], "after the focused one");
    let a = t.arrange(AREA, &NOGAP);
    for w in [1, 4, 2, 3] {
        assert!(near(rect(&a, w).w, 300.0), "equal shares");
    }
    assert!(near(rect(&a, 4).x, 300.0));
}

#[test]
fn gaps_go_between_windows_and_round_the_edge() {
    let t = tree_of(&[1, 2]);
    let m = Metrics { inner: 10.0, outer: 20.0, tab_h: 20.0 };
    let a = t.arrange(AREA, &m);
    let (r1, r2) = (rect(&a, 1), rect(&a, 2));
    assert!(near(r1.x, 20.0) && near(r1.y, 20.0) && near(r1.h, 760.0));
    assert!(near(r2.x - r1.right(), 10.0), "inner gap");
    assert!(near(r2.right(), 1180.0), "outer gap on the right");
}

#[test]
fn split_v_makes_the_next_window_open_below() {
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    assert_eq!(t.focused_parent_layout(), ConLayout::SplitV);
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 1).w, 600.0) && near(rect(&a, 1).h, 800.0));
    let (r2, r3) = (rect(&a, 2), rect(&a, 3));
    assert!(near(r2.x, 600.0) && near(r3.x, 600.0));
    assert!(near(r2.h, 400.0) && near(r3.y, 400.0), "2 above 3");
}

#[test]
fn split_on_a_lone_window_turns_its_container() {
    let mut t = tree_of(&[1]);
    t.split(true);
    t.add(2);
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 2).y, 400.0), "one above the other, no extra nesting");
    assert_eq!(t.depth(), 1);
}

#[test]
fn focus_climbs_to_the_container_running_that_way() {
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    assert_eq!(t.focus_dir(Dir::Up, AREA, &NOGAP), Some(2));
    assert_eq!(t.focus_dir(Dir::Up, AREA, &NOGAP), None, "top edge");
    assert_eq!(t.focus_dir(Dir::Left, AREA, &NOGAP), Some(1));
    assert_eq!(t.focus_dir(Dir::Left, AREA, &NOGAP), None, "left edge: the next monitor's turn");
    assert_eq!(t.focus_dir(Dir::Right, AREA, &NOGAP), Some(2), "back into the column, to the one focused last");
    t.focus(3);
    t.focus_dir(Dir::Left, AREA, &NOGAP);
    assert_eq!(t.focus_dir(Dir::Right, AREA, &NOGAP), Some(3));
}

#[test]
fn moving_past_a_window_swaps_and_stops_at_the_edge() {
    let mut t = tree_of(&[1, 2, 3]);
    assert!(t.move_dir(Dir::Left, AREA, &NOGAP));
    assert_eq!(t.windows(), vec![1, 3, 2]);
    assert!(t.move_dir(Dir::Left, AREA, &NOGAP));
    assert_eq!(t.windows(), vec![3, 1, 2]);
    assert!(!t.move_dir(Dir::Left, AREA, &NOGAP), "the edge: on to the next monitor");
    assert_eq!(t.focused(), Some(3));
}

#[test]
fn moving_into_a_container_enters_it() {
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    t.focus(1);
    assert!(t.move_dir(Dir::Right, AREA, &NOGAP));
    let a = t.arrange(AREA, &NOGAP);
    for w in [1, 2, 3] {
        assert!(near(rect(&a, w).w, 1200.0), "all three in the one column now");
    }
    assert_eq!(t.focused(), Some(1));
}

#[test]
fn moving_out_of_a_column_goes_up_a_level() {
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    assert!(t.move_dir(Dir::Right, AREA, &NOGAP));
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 3).x, 800.0) && near(rect(&a, 3).h, 800.0), "its own column on the right");
    assert!(near(rect(&a, 2).h, 800.0));
}

#[test]
fn moving_across_the_top_turns_it() {
    let mut t = tree_of(&[1, 2]);
    assert!(t.move_dir(Dir::Down, AREA, &NOGAP));
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 1).w, 1200.0) && near(rect(&a, 1).h, 400.0));
    assert!(near(rect(&a, 2).y, 400.0), "2 now under 1");
    assert!(!t.move_dir(Dir::Down, AREA, &NOGAP));
    let mut lone = tree_of(&[1]);
    assert!(!lone.move_dir(Dir::Down, AREA, &NOGAP), "a lone window goes to the next monitor");
}

#[test]
fn tabbed_shows_one_at_a_time_and_left_right_switch_tabs() {
    let mut t = tree_of(&[1, 2, 3]);
    t.tabbed(false);
    let a = t.arrange(AREA, &TABS);
    assert_eq!(shown(&a), vec![3]);
    assert_eq!(a.decos.len(), 1);
    let d = &a.decos[0];
    assert_eq!(d.tabs.len(), 3);
    assert!(!d.stacked && d.active);
    assert!(near(d.tabs[1].rect.x, 400.0));
    assert!(d.tabs[2].focused);
    assert!(near(rect(&a, 1).y, 20.0), "content under the tab bar");
    assert_eq!(a.places.last().map(|p| p.win), Some(3), "the shown one last, on top");
    assert_eq!(t.focus_dir(Dir::Left, AREA, &TABS), Some(2));
    assert_eq!(t.focus_dir(Dir::Up, AREA, &TABS), None);
    t.toggle_split();
    assert_eq!(t.focused_parent_layout(), ConLayout::SplitH, "back to the split it was");
}

#[test]
fn stacked_runs_up_and_down_with_a_bar_per_window() {
    let mut t = tree_of(&[1, 2, 3]);
    t.tabbed(true);
    let a = t.arrange(AREA, &TABS);
    assert!(near(a.decos[0].rect.h, 60.0));
    assert!(near(a.decos[0].tabs[2].rect.y, 40.0));
    assert_eq!(t.focus_dir(Dir::Up, AREA, &TABS), Some(2));
    assert_eq!(t.focus_dir(Dir::Left, AREA, &TABS), None);
}

#[test]
fn toggle_split_flips_a_split() {
    let mut t = tree_of(&[1, 2]);
    t.toggle_split();
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 2).y, 400.0));
}

#[test]
fn closing_a_window_hands_focus_on_and_drops_empty_containers() {
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    t.remove(3);
    assert_eq!(t.focused(), Some(2));
    t.remove(2);
    assert_eq!(t.focused(), Some(1));
    assert_eq!(t.depth(), 1, "the emptied column is gone");
    t.remove(1);
    assert!(t.windows().is_empty());
    assert_eq!(t.focused(), None);
    t.add(9);
    assert_eq!(t.windows(), vec![9]);
}

#[test]
fn resizing_grows_one_share_from_the_others() {
    let mut t = tree_of(&[1, 2]);
    t.focus(1);
    assert!(t.resize(Dir::Right, 0.1, AREA, &NOGAP));
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 1).w, 720.0), "60% now");
    assert!(!t.resize(Dir::Down, 0.1, AREA, &NOGAP), "no column to grow in");
}

#[test]
fn focus_parent_moves_and_closes_the_whole_container() {
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    assert!(t.focus_parent());
    assert_eq!(t.focused_group(), vec![2, 3]);
    assert!(!t.focus_parent(), "not past the top");
    assert!(t.move_dir(Dir::Left, AREA, &NOGAP));
    assert_eq!(t.windows(), vec![2, 3, 1]);
}

// ---- scrolling columns ----

fn cols_of(ws: &[WinId]) -> Columns {
    let mut c = Columns::new(0.5);
    for w in ws {
        c.add(*w);
        c.settle(AREA, &NOGAP);
    }
    c
}

#[test]
fn new_windows_add_columns_and_the_strip_scrolls_to_them() {
    let c = cols_of(&[1, 2, 3]);
    assert_eq!(c.cols.len(), 3);
    assert!(near(c.scroll(), 600.0));
    let a = c.arrange(AREA, &NOGAP);
    assert_eq!(shown(&a), vec![2, 3]);
    assert!(near(rect(&a, 3).x, 600.0) && near(rect(&a, 3).w, 600.0), "never squeezed");
    assert_eq!(rect(&a, 1), rect(&a, 2), "1 waits behind 2, not on the next monitor");
    assert!(!a.places[0].shown, "hidden ones first, under the rest");
}

#[test]
fn focus_moves_along_the_strip_and_it_follows() {
    let mut c = cols_of(&[1, 2, 3]);
    assert_eq!(c.focus_dir(Dir::Left, AREA, &NOGAP), Some(2));
    assert_eq!(c.focus_dir(Dir::Left, AREA, &NOGAP), Some(1));
    c.settle(AREA, &NOGAP);
    assert!(near(c.scroll(), 0.0));
    assert_eq!(c.focus_dir(Dir::Left, AREA, &NOGAP), None);
    assert_eq!(c.focus_dir(Dir::Up, AREA, &NOGAP), None);
}

#[test]
fn n_columns_of_a_share_each_fill_the_screen_with_gaps() {
    let mut c = Columns::new(1.0 / 3.0);
    let m = Metrics { inner: 12.0, outer: 0.0, tab_h: 0.0 };
    for w in [1, 2, 3] {
        c.add(w);
        c.settle(AREA, &m);
    }
    let a = c.arrange(AREA, &m);
    assert_eq!(shown(&a), vec![1, 2, 3]);
    assert!(near(rect(&a, 3).right(), 1200.0));
    assert!(near(rect(&a, 2).x - rect(&a, 1).right(), 12.0));
}

#[test]
fn split_v_stacks_new_windows_in_the_column() {
    let mut c = cols_of(&[1]);
    c.split(true);
    c.add(2);
    assert_eq!(c.cols.len(), 1);
    let a = c.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 2).y, 400.0));
    assert_eq!(c.focus_dir(Dir::Up, AREA, &NOGAP), Some(1));
}

#[test]
fn moves_swap_lone_columns_join_stacks_and_leave_them() {
    let mut c = cols_of(&[1, 2]);
    assert!(c.move_dir(Dir::Left, AREA, &NOGAP));
    assert_eq!(c.windows(), vec![2, 1], "two lone columns swap");
    // A column of two: moving out of it makes a new column.
    let mut s = cols_of(&[1]);
    s.split(true);
    s.add(2);
    s.split(false);
    s.add(3);
    assert_eq!(s.cols.len(), 2);
    assert!(s.move_dir(Dir::Left, AREA, &NOGAP), "3 joins the stack beside it");
    assert_eq!(s.cols.len(), 1);
    assert_eq!(s.cols[0].wins.len(), 3);
    assert!(s.move_dir(Dir::Right, AREA, &NOGAP), "and out again");
    assert_eq!(s.cols.len(), 2);
    assert_eq!(s.cols[1].wins, vec![3]);
    assert!(!s.move_dir(Dir::Right, AREA, &NOGAP), "the edge");
}

#[test]
fn focus_parent_takes_the_whole_column() {
    let mut c = cols_of(&[1]);
    c.split(true);
    c.add(2);
    c.split(false);
    c.add(3);
    c.focus(2);
    assert!(c.focus_parent());
    assert_eq!(c.focused_group(), vec![1, 2]);
    assert!(c.move_dir(Dir::Right, AREA, &NOGAP));
    assert_eq!(c.windows(), vec![3, 1, 2]);
}

#[test]
fn toggle_split_cycles_the_column_width_and_resize_nudges_it() {
    let mut c = cols_of(&[1]);
    c.toggle_split();
    assert!(near(c.cols[0].width * 3.0, 2.0));
    c.toggle_split();
    assert!(near(c.cols[0].width, 1.0));
    c.toggle_split();
    assert!(near(c.cols[0].width * 3.0, 1.0));
    assert!(c.resize(Dir::Right, 0.05, AREA, &NOGAP));
    assert!(near(c.cols[0].width * 100.0, 100.0 / 3.0 + 5.0));
}

#[test]
fn scrolling_by_hand_brings_the_focus_into_view() {
    let mut c = cols_of(&[1, 2, 3, 4]);
    c.scroll_by(-1200.0, AREA, &NOGAP);
    assert!(near(c.scroll(), 0.0));
    assert_eq!(c.focused(), Some(2), "the nearest column in view");
    c.settle(AREA, &NOGAP);
    assert!(near(c.scroll(), 0.0));
}

#[test]
fn tabbed_columns_show_one_window() {
    let mut c = cols_of(&[1, 2, 3]);
    c.tabbed(false);
    let a = c.arrange(AREA, &TABS);
    assert_eq!(shown(&a), vec![3]);
    assert_eq!(a.decos[0].tabs.len(), 3);
    assert_eq!(c.focus_dir(Dir::Left, AREA, &TABS), Some(2));
    c.toggle_split();
    assert_eq!(shown(&c.arrange(AREA, &TABS)).len(), 2, "back to columns");
}

// ---- main and stack ----

fn master_of(ws: &[WinId]) -> Master {
    let mut m = Master::new(0.5, true);
    for w in ws {
        m.add(*w);
    }
    m
}

#[test]
fn main_and_stack_lays_out_and_moves_by_what_is_on_screen() {
    let mut m = master_of(&[1, 2, 3]);
    let a = m.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 1).w, 600.0) && near(rect(&a, 1).h, 800.0));
    assert!(near(rect(&a, 2).x, 600.0) && near(rect(&a, 3).y, 400.0));
    assert_eq!(m.focus_dir(Dir::Up, AREA, &NOGAP), Some(2));
    assert_eq!(m.focus_dir(Dir::Left, AREA, &NOGAP), Some(1));
    assert_eq!(m.focus_dir(Dir::Left, AREA, &NOGAP), None);
    m.focus(3);
    assert!(m.move_dir(Dir::Left, AREA, &NOGAP));
    assert_eq!(m.windows()[0], 3, "3 is the main window now");
    assert!(m.resize(Dir::Right, 0.1, AREA, &NOGAP));
    assert!(near(m.ratio, 0.6));
    m.toggle_split();
    let a = m.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 3).w, 1200.0) && near(rect(&a, 3).h, 480.0), "main on top");
    m.split(false);
    assert!(near(m.arrange(AREA, &NOGAP).rect_of(3).map(|r| r.h).unwrap_or(0.0), 800.0));
}

// ---- spiral ----

#[test]
fn spiral_turns_and_dwindle_does_not() {
    let sq = Rect::new(0.0, 0.0, 1000.0, 1000.0);
    let mut s = Spiral::new(false);
    for w in [1, 2, 3, 4] {
        s.add(w);
    }
    let a = s.arrange(sq, &NOGAP);
    assert_eq!(rect(&a, 1), Rect::new(0.0, 0.0, 500.0, 1000.0));
    assert_eq!(rect(&a, 2), Rect::new(500.0, 0.0, 500.0, 500.0));
    assert_eq!(rect(&a, 3), Rect::new(750.0, 500.0, 250.0, 500.0), "round to the right");
    assert_eq!(rect(&a, 4), Rect::new(500.0, 500.0, 250.0, 500.0));
    s.toggle_split();
    let a = s.arrange(sq, &NOGAP);
    assert_eq!(rect(&a, 3), Rect::new(500.0, 500.0, 250.0, 500.0), "dwindling: left of the last");
    s.focus(1);
    assert!(s.resize(Dir::Right, 0.1, sq, &NOGAP));
    assert!(near(s.arrange(sq, &NOGAP).rect_of(1).map(|r| r.w).unwrap_or(0.0), 600.0));
    s.focus(4);
    assert!(s.resize(Dir::Right, 0.1, sq, &NOGAP), "the last window grows its split");
    assert_eq!(s.focus_dir(Dir::Left, sq, &NOGAP), Some(3));
}

// ---- spaces ----

#[test]
fn switching_layouts_keeps_the_windows_order_and_focus() {
    let cfg = TilingConfig::default();
    let mut sp = Space::new(LayoutKind::Tree, &cfg, AREA);
    for w in [1, 2, 3] {
        sp.add_tiled(w);
    }
    sp.focus(2);
    for k in [LayoutKind::Columns, LayoutKind::Master, LayoutKind::Spiral, LayoutKind::Tree] {
        sp.set_kind(k, &cfg);
        assert_eq!(sp.kind(), k);
        assert_eq!(sp.layout.windows(), vec![1, 2, 3]);
        assert_eq!(sp.focused(), Some(2));
    }
    assert_eq!(LayoutKind::Spiral.next(), LayoutKind::Tree);
}

#[test]
fn floating_windows_sit_above_and_focus_mode_toggles() {
    let cfg = TilingConfig::default();
    let mut sp = Space::new(LayoutKind::Tree, &cfg, AREA);
    sp.add_tiled(1);
    sp.add_tiled(2);
    sp.toggle_floating(2, Some(Rect::new(10.0, 10.0, 300.0, 200.0)), AREA);
    assert!(sp.is_floating(2));
    assert_eq!(sp.layout.windows(), vec![1]);
    assert_eq!(sp.focused(), Some(2));
    assert_eq!(sp.focus_mode_toggle(), Some(1));
    assert_eq!(sp.focus_mode_toggle(), Some(2));
    let a = sp.arrange(AREA, AREA, &NOGAP);
    assert_eq!(rect(&a, 2), Rect::new(10.0, 10.0, 300.0, 200.0));
    assert!(near(rect(&a, 1).w, 1200.0), "1 has the tiles to itself");
    sp.toggle_floating(2, None, AREA);
    assert_eq!(sp.layout.windows(), vec![1, 2]);
    // Nothing useful to go on: centred at two thirds.
    sp.toggle_floating(1, Some(Rect::new(0.0, 0.0, 5.0, 5.0)), AREA);
    let f = sp.floating[0].1;
    assert!(near(f.x, 200.0) && near(f.y, 400.0 / 3.0) && near(f.w, 800.0) && near(f.h, 1600.0 / 3.0), "{f:?}");
    sp.remove(1);
    assert!(!sp.focus_floating);
}

#[test]
fn fullscreen_covers_the_monitor() {
    let cfg = TilingConfig::default();
    let mut sp = Space::new(LayoutKind::Tree, &cfg, AREA);
    sp.add_tiled(1);
    sp.add_tiled(2);
    sp.toggle_fullscreen();
    let monitor = Rect::new(0.0, 0.0, 1200.0, 848.0);
    assert_eq!(rect(&sp.arrange(AREA, monitor, &NOGAP), 2), monitor);
    sp.toggle_fullscreen();
    assert!(sp.fullscreen.is_none());
    sp.toggle_fullscreen();
    sp.remove(2);
    assert!(sp.fullscreen.is_none(), "gone with its window");
}

#[test]
fn arriving_from_a_monitor_lands_at_the_near_edge() {
    let cfg = TilingConfig::default();
    let mut sp = Space::new(LayoutKind::Tree, &cfg, AREA);
    for w in [1, 2, 3] {
        sp.add_tiled(w);
    }
    assert_eq!(sp.focus_entry(Dir::Right, AREA, &NOGAP), Some(1));
    assert_eq!(sp.focus_entry(Dir::Left, AREA, &NOGAP), Some(3));
}

// ---- helpers ----

#[test]
fn neighbour_prefers_overlap_then_distance() {
    let rects =
        vec![(1, Rect::new(0.0, 0.0, 100.0, 100.0)), (2, Rect::new(0.0, 300.0, 50.0, 100.0)), (3, Rect::new(-500.0, 0.0, 100.0, 100.0))];
    let from = Rect::new(200.0, 0.0, 100.0, 100.0);
    assert_eq!(neighbour(&rects, from, Dir::Left), Some(1));
    assert_eq!(neighbour(&rects, from, Dir::Right), None);
    assert_eq!(neighbour(&rects, Rect::new(0.0, 0.0, 100.0, 100.0), Dir::Down), Some(2));
}

#[test]
fn reweigh_keeps_shares_whole_and_above_the_floor() {
    let mut w = vec![1.0, 1.0, 1.0];
    assert!(reweigh(&mut w, 0, 0.9));
    assert!(near(w.iter().sum::<f32>() * 100.0, 100.0));
    assert!(w.iter().all(|x| *x >= 0.0499), "{w:?}");
    assert!(!reweigh(&mut w, 0, 0.5), "already as large as it goes");
    assert!(!reweigh(&mut [1.0], 0, 0.1));
}

// ---- keys ----

#[test]
fn i3s_default_bindings_with_win_as_mod() {
    let k = |c: u8| c.to_ascii_uppercase() as u32;
    assert_eq!(bind(k(b'j'), false), Some(TileCmd::Focus(Dir::Left)));
    assert_eq!(bind(k(b'k'), false), Some(TileCmd::Focus(Dir::Down)));
    assert_eq!(bind(k(b'l'), false), None, "Win+L stays the lock");
    assert_eq!(bind(k(b'l'), true), None);
    assert_eq!(bind(VK_SEMICOLON, false), Some(TileCmd::Focus(Dir::Right)));
    assert_eq!(bind(VK_LEFT, true), Some(TileCmd::Move(Dir::Left)));
    assert_eq!(bind(VK_RIGHT, false), Some(TileCmd::Focus(Dir::Right)));
    assert_eq!(bind(VK_UP, false), Some(TileCmd::Focus(Dir::Up)));
    assert_eq!(bind(VK_DOWN, true), Some(TileCmd::Move(Dir::Down)));
    assert_eq!(bind(VK_RETURN, false), Some(TileCmd::Terminal));
    assert_eq!(bind(k(b'd'), false), Some(TileCmd::Launcher));
    assert_eq!(bind(k(b'q'), true), Some(TileCmd::Kill));
    assert_eq!(bind(k(b'q'), false), None);
    assert_eq!(bind(k(b'h'), false), Some(TileCmd::SplitH));
    assert_eq!(bind(k(b'v'), false), Some(TileCmd::SplitV));
    assert_eq!(bind(k(b'f'), false), Some(TileCmd::Fullscreen));
    assert_eq!(bind(k(b's'), false), Some(TileCmd::Stacked));
    assert_eq!(bind(k(b'w'), false), Some(TileCmd::Tabbed));
    assert_eq!(bind(k(b'e'), false), Some(TileCmd::ToggleSplit));
    assert_eq!(bind(VK_SPACE, true), Some(TileCmd::ToggleFloating));
    assert_eq!(bind(VK_SPACE, false), Some(TileCmd::FocusModeToggle));
    assert_eq!(bind(k(b'a'), false), Some(TileCmd::FocusParent));
    assert_eq!(bind(0x31, false), Some(TileCmd::Workspace(1)));
    assert_eq!(bind(0x30, false), Some(TileCmd::Workspace(10)));
    assert_eq!(bind(0x30, true), Some(TileCmd::MoveToWorkspace(10)));
    assert_eq!(bind(k(b'c'), true), Some(TileCmd::Reload));
    assert_eq!(bind(k(b'r'), true), Some(TileCmd::Restart));
    assert_eq!(bind(k(b'e'), true), Some(TileCmd::Exit));
    assert_eq!(bind(k(b'r'), false), Some(TileCmd::ResizeMode));
    assert_eq!(bind(k(b'w'), true), Some(TileCmd::NextLayout));
    assert_eq!(bind(k(b'z'), false), None, "Win+Z stays snap layouts");
    assert_eq!(bind(0x09, false), None, "Win+Tab stays Task View");
}

#[test]
fn resize_mode_keys() {
    let k = |c: u8| c.to_ascii_uppercase() as u32;
    assert_eq!(bind_resize(k(b'j')), Some(TileCmd::Resize(Dir::Left)));
    assert_eq!(bind_resize(VK_SEMICOLON), Some(TileCmd::Resize(Dir::Right)));
    assert_eq!(bind_resize(k(b'k')), Some(TileCmd::Resize(Dir::Down)));
    assert_eq!(bind_resize(VK_UP), Some(TileCmd::Resize(Dir::Up)));
    assert_eq!(bind_resize(VK_RETURN), Some(TileCmd::ResizeEnd));
    assert_eq!(bind_resize(VK_ESCAPE), Some(TileCmd::ResizeEnd));
    assert_eq!(bind_resize(k(b'x')), None);
}

#[test]
fn every_command_survives_a_window_message() {
    for c in 0..200 {
        if let Some(cmd) = TileCmd::from_code(c) {
            assert_eq!(cmd.code(), c);
        }
    }
    for d in Dir::ALL {
        for cmd in [TileCmd::Focus(d), TileCmd::Move(d), TileCmd::Resize(d)] {
            assert_eq!(TileCmd::from_code(cmd.code()), Some(cmd));
        }
    }
    for n in 1..=10 {
        assert_eq!(TileCmd::from_code(TileCmd::Workspace(n).code()), Some(TileCmd::Workspace(n)));
        assert_eq!(TileCmd::from_code(TileCmd::MoveToWorkspace(n).code()), Some(TileCmd::MoveToWorkspace(n)));
    }
}

// ---- floating rules and config ----

fn traits(exe: &str) -> WinTraits {
    WinTraits { exe: exe.into(), class: "App".into(), title: "Untitled - App".into(), resizable: true, ..Default::default() }
}

#[test]
fn dialogs_and_fixed_windows_float_unless_a_rule_says_otherwise() {
    assert!(!floats(&traits("notepad.exe"), &[]));
    assert!(floats(&WinTraits { class: "#32770".into(), ..traits("notepad.exe") }, &[]));
    assert!(floats(&WinTraits { owned: true, ..traits("notepad.exe") }, &[]));
    assert!(floats(&WinTraits { resizable: false, ..traits("game.exe") }, &[]));
    assert!(floats(&traits("CALC.EXE"), &[]));
    let tile_calc = Rule { exe: Some("calc.exe".into()), float: false, ..Default::default() };
    assert!(!floats(&traits("calc.exe"), &[tile_calc]));
    let float_by_title = Rule { title: Some("untitled".into()), float: true, ..Default::default() };
    assert!(floats(&traits("notepad.exe"), &[float_by_title]));
    let empty = Rule { float: true, ..Default::default() };
    assert!(!floats(&traits("notepad.exe"), &[empty]), "a rule with nothing to match matches nothing");
}

#[test]
fn the_tiling_section_reads_and_is_kept_in_range() {
    let c: crate::config::Config = toml::from_str(
        "[tiling]\nenabled = true\nlayout = \"columns\"\ngaps_inner = 500\n[[tiling.rule]]\nexe = \"steam.exe\"\nfloat = true\n",
    )
    .expect("parses");
    let t = c.tiling.clone().sanitized();
    assert!(t.enabled);
    assert_eq!(t.layout, LayoutKind::Columns);
    assert!(near(t.gaps_inner, 64.0));
    assert_eq!(t.rules.len(), 1);
    assert_eq!(t.terminal, "wt.exe");
    let m = t.metrics(1.5);
    assert!(near(m.tab_h, 42.0) && near(m.outer, 12.0));
    let back = toml::to_string(&c).expect("writes");
    assert!(back.contains("[[tiling.rule]]"), "{back}");
}

#[test]
fn turning_the_top_drops_the_container_left_empty() {
    // 1 | (2 over 3); 3 moves to its own column, so (2) is a lone child;
    // then 2 moves down past the top: its old container must go.
    let mut t = tree_of(&[1, 2]);
    t.split(true);
    t.add(3);
    t.move_dir(Dir::Right, AREA, &NOGAP);
    t.focus(2);
    t.move_dir(Dir::Left, AREA, &NOGAP);
    t.move_dir(Dir::Down, AREA, &NOGAP);
    assert_eq!(t.focused(), Some(2));
    let mut ws = t.windows();
    ws.sort();
    assert_eq!(ws, vec![1, 2, 3]);
    let a = t.arrange(AREA, &NOGAP);
    assert!(near(rect(&a, 2).w, 1200.0) && near(rect(&a, 2).y, 400.0), "2 along the bottom");
    for w in [1, 2, 3] {
        assert!(t.focus(w));
        assert!(t.remove(w));
    }
    assert!(t.windows().is_empty());
}

#[test]
fn a_drag_swaps_two_windows_in_every_layout() {
    for kind in [LayoutKind::Tree, LayoutKind::Columns, LayoutKind::Master, LayoutKind::Spiral] {
        let cfg = TilingConfig { column_width: 0.5, ..TilingConfig::default() };
        let mut l = Layout::build(kind, &cfg, &[1, 2, 3], Some(1), true);
        let area = Rect::new(0.0, 0.0, 1200.0, 800.0);
        let m = Metrics::NONE;
        l.settle(area, &m);
        let before = l.arrange(area, &m);
        assert!(l.swap(1, 3), "{kind:?}");
        assert_eq!(l.focused(), Some(1), "{kind:?}: the dragged window keeps the focus");
        l.settle(area, &m);
        let after = l.arrange(area, &m);
        let (r1, r3) = (before.rect_of(1).unwrap(), before.rect_of(3).unwrap());
        let same = |a: Rect, b: Rect| near(a.x, b.x) && near(a.y, b.y) && near(a.w, b.w) && near(a.h, b.h);
        assert!(same(after.rect_of(1).unwrap(), r3) && same(after.rect_of(3).unwrap(), r1), "{kind:?}");
        assert!(!l.swap(1, 1) && !l.swap(1, 9), "{kind:?}");
    }
}
