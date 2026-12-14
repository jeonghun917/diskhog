//! diskhog: find out what is eating your disk space.
//!
//! The library scans a directory tree in parallel ([`scan`]), matches it
//! against known space hogs ([`hints`], [`rules`]) and renders a terminal
//! report ([`report`]). It only ever reads: nothing is modified or deleted.

pub mod hints;
pub mod i18n;
pub mod platform;
pub mod report;
pub mod rules;
pub mod scan;
pub mod util;
