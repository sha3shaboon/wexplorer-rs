//! Native Windows layer of the wexplorer shell.
//!
//! - [`gfx`]: Direct3D11 + Direct2D + DirectWrite + DirectComposition renderer.
//! - [`window`]: window classes, creation, DPI, deferred actions.
//! - [`menu`], [`textbox`]: reusable widgets drawn with [`gfx`].
//! - [`calm`]: the calm control set (buttons, chips, fields, nav) every surface draws.
//! - [`icons`], [`backdrop`], [`capture`], [`clipboard`], [`audio`]: system helpers.
//! - [`crash`]: minidumps and reports when a program crashes.
#![cfg(windows)]
#![allow(clippy::missing_safety_doc)]

pub mod access;
pub mod audio;
pub mod backdrop;
pub mod calm;
pub mod capture;
pub mod clipboard;
pub mod crash;
pub mod dialog;
pub mod gfx;
pub mod hang;
pub mod icons;
pub mod lang;
pub mod menu;
pub mod notebox;
pub mod perf;
pub mod search;
pub mod service;
pub mod shader;
pub mod textbox;
pub mod thumb;
pub mod touch;
pub mod uia;
pub mod userenv;
pub mod util;
pub mod video;
pub mod window;

pub use windows;
pub use windows_numerics;
