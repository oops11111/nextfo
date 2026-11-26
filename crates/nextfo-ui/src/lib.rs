//! Nextfo desktop UI (placeholder in M1).
//!
//! A later milestone will implement an egui window plus a tray icon,
//! approximately 380×520 logical pixels, with Chinese as the default UI
//! language. Closing the window should hide the UI to the tray. The tray
//! "exit" action should close only the UI; blocking remains after shutdown,
//! reboot, or a crash (enforced by the service, not by this crate).
//!
//! M1 does not include a windowing or tray dependency, so this crate stays
//! platform-independent.
