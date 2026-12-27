//! Platform-independent core of the wexplorer shell.
//!
//! Everything here is plain Rust with no OS calls, so it is unit-tested on
//! every platform. The Windows crates (`wex-win`, `wexplorer`) feed real
//! system state into these models and render the layouts they produce.

pub mod a11y;
pub mod access;
pub mod activesetup;
pub mod appbar;
pub mod bluetooth;
pub mod board;
pub mod calc;
pub mod calendar;
pub mod catalog;
pub mod clip;
pub mod clock;
pub mod cmdline;
pub mod color;
pub mod config;
pub mod crash;
pub mod design;
pub mod desktop;
pub mod downloads;
pub mod envblock;
pub mod exthost;
pub mod files;
pub mod filetools;
pub mod findex;
pub mod geom;
pub mod glass;
pub mod history;
pub mod ics;
pub mod island;
pub mod keys;
pub mod leftovers;
pub mod material;
pub mod media;
pub mod menu;
pub mod meters;
pub mod motion;
pub mod nightlight;
pub mod notes;
pub mod palette;
pub mod perf;
pub mod props;
pub mod quick;
pub mod search;
pub mod settings;
pub mod shape;
pub mod shelf;
pub mod snap;
pub mod snip;
pub mod soak;
pub mod start;
pub mod startup;
pub mod sticky;
pub mod switcher;
pub mod symbols;
pub mod taskbar;
pub mod taskmgr;
pub mod tbtools;
pub mod textedit;
pub mod textunits;
pub mod timers;
pub mod toast;
pub mod tools;
pub mod touch;
pub mod tray;
pub mod utilities;
pub mod watchdog;
pub mod weather;
pub mod widgets;
pub mod wifi;
pub mod wire;
pub mod worldclock;

pub use color::Color;
pub use geom::{Point, Rect};
