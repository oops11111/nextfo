//! Windows glue (cfg(windows)): service entry point and stop handler, the
//! named-pipe server, the real guard backend, and SCM install / uninstall /
//! status. None of this runs in default tests: the dispatcher only works when
//! started by the SCM, the pipe server is created by the service or explicit
//! isolated tests, and install / uninstall are only reached from `nextfo-cli service ...`
//! (real-install tests are `#[ignore]`).

pub mod fs_trust;
mod instance;
pub mod logdir;
pub mod pipe;
pub mod pipe_client;
mod pipe_operation;
mod pipe_stop;
mod process_query;
mod process_watch;
pub mod real;
mod recovery;
pub mod scm;
pub mod service;
pub mod session_host;
pub mod shared_status;
pub mod winhttp;
mod winhttp_async;
