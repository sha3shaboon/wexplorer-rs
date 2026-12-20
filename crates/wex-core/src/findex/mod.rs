//! Instant file search: an index of every file and folder name, kept current
//! from the NTFS change journal (the machine-wide service) or from folder
//! change notifications (the per-user indexer), and searched in milliseconds.
//!
//! - [`index`]: the names as a tree (each node knows its parent), all folded
//!   names in one buffer so a search is one fast substring scan, and ranking.
//! - [`query`]: what was typed: words, `ext:`, `folder:` and `file:`.
//! - [`records`]: the change journal's records and folder notifications, as
//!   Windows lays them out, read into changes for the index.
//! - [`store`]: the index on disk, so a restart picks up where it stopped.
//! - [`proto`]: requests and answers on the search pipe.

pub mod index;
pub mod proto;
pub mod query;
pub mod records;
pub mod store;
