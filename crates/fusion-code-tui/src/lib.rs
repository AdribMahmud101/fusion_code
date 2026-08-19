#![allow(
    unknown_lints,
    clippy::collapsible_match,
    clippy::manual_checked_ops,
    clippy::unnecessary_sort_by,
    clippy::useless_conversion
)]

//! Presentation layer for fusion_code (terminal UI + offline replay export).
//!
//! This crate holds the `tui` and `video_export` modules that were extracted
//! out of the monolithic root `fusion_code` crate so they compile as a separate
//! rustc unit. The application core it builds on (server, agent, provider,
//! auth, session, tool, config, ...) lives in `fusion-code-app-core` and is
//! re-exported here via `pub use fusion_code_app_core::*`, so every existing
//! `crate::<module>` path (e.g. `crate::config`, `crate::server`) keeps
//! resolving unchanged across the tui code. The root `fusion_code` crate (cli + bin)
//! re-exports this crate via `pub use fusion_code_tui::*`.

// Application core: re-export every `fusion-code-app-core` module (which itself
// re-exports `fusion-code-base`) so `crate::<module>` paths resolve here exactly as
// they did before the split.
pub use fusion_code_app_core::*;

// Presentation layer (kept in this crate).
pub mod tui;
pub mod video_export;
