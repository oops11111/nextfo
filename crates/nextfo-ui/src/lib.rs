//! 跨步 / Nextfo desktop UI (M6): a fixed 420×640 logical point
//! eframe / egui window plus a tray icon, Chinese by default with
//! an EN toggle.
//!
//! - [`copy`]: every string, zh / en, with the banned-word and fixed-text
//!   tests;
//! - [`model`]: the view-model (four resident states, blocked-reason
//!   banner, unlock overlay, tray menu), built from protocol v2 `status`;
//! - [`backend`]: the service pipe through `nextfo_service::client` and the
//!   polling worker (fake backend in tests);
//! - [`icons`]: the five state marks drawn in code (16×16 tray icons);
//! - [`fonts`]: the embedded CJK subset, loaded first, with system font
//!   lookup as fallback for glyphs outside it;
//! - [`first_run`]: the five first-run steps in their fixed order;
//! - [`meta`]: what the UI remembers locally for the meta rows and panels
//!   (file name, times, node count, chosen opaque front id);
//! - [`elevate`]: step 1's elevated `nextfo-cli.exe service install`
//!   behind the [`elevate::Elevator`] trait (`ShellExecuteExW` `runas` on
//!   Windows; tests never elevate);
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
pub mod diagnostics;
pub mod elevate;
pub mod first_run;
pub mod fonts;
pub mod icons;
pub mod meta;
pub mod model;

#[cfg(test)]
mod ordered_dither_tests;

#[cfg(all(test, windows))]
mod ordered_dither_graphics_fixture;

#[cfg(all(test, windows))]
fn fixture_window_error(error: &eframe::Error) -> &'static str {
    match error {
        eframe::Error::OpenGL(_) => "opengl",
        eframe::Error::Glutin(_) | eframe::Error::NoGlutinConfigs(..) => "gl_context",
        eframe::Error::Winit(_) | eframe::Error::WinitEventLoop(_) => "window_loop",
        eframe::Error::AppCreation(_) => "app_creation",
    }
}

#[cfg(windows)]
pub mod app;
