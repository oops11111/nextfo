//! 跨步 / Nextfo desktop UI (M6 PR-a skeleton): an eframe / egui window of
//! about 380×520 logical pixels plus a tray icon, Chinese by default with
//! an EN toggle.
//!
//! - [`copy`]: every string, zh / en, with the banned-word and fixed-text
//!   tests;
//! - [`model`]: the view-model (four resident states, blocked-reason
//!   banner, unlock overlay, tray menu), built from protocol v2 `status`;
//! - [`backend`]: the service pipe through `nextfo_service::client` and the
//!   polling worker (fake backend in tests);
//! - [`icons`]: the five state marks drawn in code (16×16 tray icons);
//! - [`fonts`]: system CJK font lookup (no font files in the repository);
//! - `app` (Windows only): the egui window and the tray.
//!
//! Closing the window hides it to the tray; the tray 「退出」 closes only the
//! UI. The block is kept by the service and stays after shutdown, restart
//! or a crash; nothing in this crate can lift it except the confirmed
//! emergency-unlock request.
//!
//! The windowing and tray crates are Windows-only dependencies, so the
//! rest of this crate builds and tests on Linux too.

pub mod backend;
pub mod copy;
pub mod fonts;
pub mod icons;
pub mod model;

#[cfg(windows)]
pub mod app;
