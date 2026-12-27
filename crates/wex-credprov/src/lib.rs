//! wex-credprov.dll: wexplorer's credential provider (M28d).
//!
//! Windows' sign-in screen (LogonUI) loads it when a session locks. It
//! shows no tile of its own, so Windows' own sign-in options stay just as
//! they were, until wexplorer's lock screen, on the same secure desktop,
//! sends it what was typed over a pipe that only LocalSystem may open.
//! Then it offers one tile that signs in at once, hands the password to
//! Windows (Negotiate, as an unlock), and sends Windows' answer back.
//! Nothing it handles is logged, and the password is wiped as soon as it
//! has been handed on.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod pipe;
#[cfg(windows)]
mod provider;
