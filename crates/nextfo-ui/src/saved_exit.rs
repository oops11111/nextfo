//! The service owns the exit file. Local metadata is a display hint only.
//! A read never submits a path, starts a session or advances the wizard.
use super::*;
use crate::model::{Failure, Resident};
use nextfo_service::protocol::LandingSummary;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct SavedExit {
    attempted: bool,
    pending: Option<(Instant, u64)>,
    notice: Option<Key>,
    /// C-35: the file being imported carries a plaintext http check
    /// address (local scan; the service reply has no such flag yet).
    plaintext_check: bool,
}

/// C-35: bounded local scan of an exit file for a plaintext `http://`
/// check address, so the import can warn. The service accepts http
/// (a self-hosted VPS may have no certificate) and its reply carries
/// no plaintext flag, so this is a display hint, not a gate: a missed
/// or extra warning changes nothing about the import itself.
pub(super) fn check_url_plaintext(path: &std::path::Path) -> bool {
    use std::io::Read;
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.take(1 << 20).read_to_end(&mut bytes).is_err() {
        return false;
    }
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    // JSON keys can occur anywhere on a line. Inspect only the root field,
    // and let the decoder handle escaped slashes and quoted strings.
    if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{') {
        if let Ok(doc) = serde_json::from_slice::<serde_json::Value>(bytes) {
            return doc
                .get("check_url")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|url| url.trim().starts_with("http://"));
        }
    }
    let text = String::from_utf8_lossy(bytes);
    text.lines().any(|line| {
        let line = line.trim().trim_start_matches(['"', '\'']);
        let Some(rest) = line.strip_prefix("check_url") else {
            return false;
        };
        let rest = rest.trim_start_matches(['"', '\'', ' ', '\t']);
        let Some(value) = rest.strip_prefix([':', '=']) else {
            return false;
        };
        value
            .trim()
            .trim_start_matches(['"', '\''])
            .starts_with("http://")
    })
}

impl SavedExit {
    pub(super) fn finish_wizard(&mut self) {
        self.attempted = true;
        self.pending = None;
    }
    pub(super) fn waiting(&self) -> bool {
        self.pending.is_some()
    }
    /// Asks for one more passive read, e.g. after the exit was changed.
    pub(super) fn reread(&mut self) {
        self.attempted = false;
        self.pending = None;
    }

    pub(super) fn note_import_path(&mut self, path: &std::path::Path) {
        self.plaintext_check = check_url_plaintext(path);
    }

    pub(super) fn imported(&mut self, result: &Result<LandingSummary, Failure>) {
        self.attempted = true;
        self.pending = None;
        let plaintext = std::mem::take(&mut self.plaintext_check);
        self.notice = match result {
            Ok(s) if s.connect_ready && plaintext => Some(Key::CheckUrlPlaintext),
            Ok(s) if s.connect_ready => Some(Key::LandingSaved),
            Ok(_) => Some(Key::FrParseNotReady),
            Err(_) => None, // The picker already reports the classified failure.
        };
    }

    pub(super) fn feedback(&self, ui: &mut egui::Ui, lang: Lang) {
        let key = self.notice.unwrap_or(Key::LandingAutoSave);
        let color = match key {
            Key::LandingSaved | Key::LandingLoaded => palette::TEAL,
            Key::LandingReadFailed | Key::FrParseNotReady | Key::CheckUrlPlaintext => {
                palette::OCHRE_RED
            }
            _ => palette::MUTED,
        };
        ui.label(RichText::new(key.text(lang)).size(12.).color(c(color)));
    }
}

impl NextfoApp {
    pub(super) fn landing_idle(&self) -> bool {
        !self.exiting
            && self.backend_started
            && self.vm.resident().is_some()
            && self.vm.pending().is_none()
            && self.vm.panel_busy().is_none()
            && self
                .first_run
                .as_ref()
                .is_none_or(|fr| fr.step() == Step::Exit && fr.busy().is_none())
    }

    // The first available poll after startup or entry to step 3 performs one
    // passive read. Never interfere with the existing sign-in connection.
    pub(super) fn sync_landing(&mut self) {
        if let Some((start, ticket)) = self.landing.pending {
            if !self.vm.accepts_ticket(ticket) || start.elapsed() >= Duration::from_secs(15) {
                self.landing.pending = None;
                self.landing.notice = Some(Key::LandingReadFailed);
            }
        } else if !self.landing.attempted && !self.login.waiting() && self.landing_idle() {
            self.read_landing();
        }
    }

    pub(super) fn read_landing(&mut self) {
        if self.landing.waiting() || !self.landing_idle() {
            return;
        }
        self.landing.attempted = true;
        if let Some(fr) = &mut self.first_run {
            // No stale Continue action while retrying an uncertain read.
            fr.restore_exit(None);
        } else if self.vm.view() == View::ExitPanel {
            self.vm.show(View::ExitPanel); // clear a previous picker error
        }
        let start = Instant::now();
        if self.queue(Job::ReadLanding(start)).is_ok() {
            self.landing.pending = Some((start, self.vm.ticket()));
            self.landing.notice = Some(Key::LandingReading);
        } else {
            self.landing.notice = Some(Key::LandingReadFailed);
        }
    }

    pub(super) fn landing_read(
        &mut self,
        start: Instant,
        result: Result<Option<LandingSummary>, Failure>,
    ) {
        let Some((_, ticket)) = self.landing.pending.filter(|(at, _)| start == *at) else {
            return;
        };
        self.landing.pending = None;
        self.landing.notice = Some(Key::LandingReadFailed);
        if !self.vm.accepts_ticket(ticket)
            || !self.landing_idle()
            || start.elapsed() >= Duration::from_secs(15)
        {
            return;
        }
        let Ok(summary) = result else { return };
        if let Some(fr) = &mut self.first_run {
            fr.restore_exit(summary.as_ref());
        }
        self.landing.notice = Some(match &summary {
            None => Key::MetaNoFile,
            Some(s) if s.connect_ready => Key::LandingLoaded,
            Some(_) => Key::FrParseNotReady,
        });
        // Never invent an import timestamp or use a read to opt into login.
        // A live session still describes its own exit until the next connect.
        let protected = self.vm.resident() == Some(Resident::Protected);
        let meta = &mut self.vm.meta;
        let protocol = summary.as_ref().map(|s| s.protocol.clone());
        if protocol != meta.landing_protocol || !summary.as_ref().is_some_and(|s| s.connect_ready) {
            meta.landing_file = None;
            meta.landing_imported_at = None;
        }
        meta.landing_protocol = protocol;
        if !protected {
            meta.check_url_present = summary.and_then(|s| s.check_url_present);
        }
    }
}

pub(super) fn exit_name(exit: &crate::first_run::ImportedExit, lang: Lang) -> &str {
    if exit.file_name.is_empty() {
        Key::LandingStored.text(lang)
    } else {
        &exit.file_name
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::status;
    use nextfo_service::protocol::{Request, Response, UiState};

    fn fixture(wizard: bool) -> (NextfoApp, Receiver<Ticketed<Job>>) {
        let (tx, rx) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(tx, mpsc::channel().1);
        app.vm.apply_status(Some(status(UiState::Unprotected, 1)));
        if wizard {
            let mut fr = FirstRun::new();
            fr.on_service(Some(&crate::first_run::blocking_status()));
            fr.understood();
            app.first_run = Some(fr);
        } else {
            app.vm.show(View::ExitPanel);
        }
        (app, rx)
    }

    fn summary() -> LandingSummary {
        LandingSummary {
            protocol: "ss-aead".into(),
            check_url_present: Some(true),
            check_url_plaintext_http: false,
            connect_ready: true,
        }
    }

    fn next_read(rx: &Receiver<Ticketed<Job>>) -> Instant {
        let Job::ReadLanding(start) = rx.try_recv().unwrap().value else {
            panic!("expected one passive read")
        };
        assert!(rx.try_recv().is_err());
        start
    }

    #[test]
    fn reopened_wizard_uses_service_copy_without_filename_or_connecting() {
        let (mut app, rx) = fixture(true);
        app.sync_landing();
        app.sync_landing();
        let start = next_read(&rx);
        assert!(!app.first_run.as_ref().unwrap().exit_can_continue());
        app.landing_read(start, Ok(Some(summary())));
        app.sync_landing();
        assert!(rx.try_recv().is_err());
        assert_eq!(app.landing.notice, Some(Key::LandingLoaded));
        assert!(app.vm.meta.landing_imported_at.is_none());
        let fr = app.first_run.as_mut().unwrap();
        assert_eq!(fr.step(), Step::Exit);
        assert!(fr.exit_can_continue());
        let e = fr.exit().unwrap();
        for lang in [Lang::Zh, Lang::En] {
            assert_eq!(exit_name(e, lang), Key::LandingStored.text(lang));
        }
        fr.exit_continue();
        assert_eq!(fr.step(), Step::Accel);
        app.sync_landing();
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn retry_distinguishes_absence_unreadable_and_unsupported_without_skipping_step_three() {
        let (mut app, rx) = fixture(true);
        app.vm.meta.landing_file = Some("old.yaml".into());
        app.vm.meta.landing_imported_at = Some(44);
        for (reply, notice) in [
            (Err(Failure::Protocol), Key::LandingReadFailed),
            (Ok(None), Key::MetaNoFile),
            (
                Ok(Some(LandingSummary {
                    protocol: "hysteria2".into(),
                    connect_ready: false,
                    ..summary()
                })),
                Key::FrParseNotReady,
            ),
        ] {
            app.read_landing();
            let start = next_read(&rx);
            app.landing_read(start, reply);
            assert_eq!(app.landing.notice, Some(notice));
            assert!(!app.first_run.as_ref().unwrap().exit_can_continue());
            assert!(!app.landing.waiting());
            if notice == Key::MetaNoFile {
                assert!(app.vm.meta.landing_file.is_none());
            }
        }
        app.read_landing();
        app.landing_read(next_read(&rx), Ok(Some(summary())));
        assert!(app.first_run.as_ref().unwrap().exit_can_continue());
    }

    #[test]
    fn same_name_reimport_and_explicit_reload_preserve_time_and_last_good_copy() {
        let (mut app, rx) = fixture(false);
        let ctx = egui::Context::default();
        let path = std::env::temp_dir().join("synthetic.yaml");
        for protocol in ["vless-reality", "ss-aead"] {
            assert!(app.vm.panel_pick());
            app.handle_side(
                &ctx,
                SideMsg::Picked {
                    ticket: app.vm.ticket(),
                    path: Some(path.clone()),
                },
            );
            assert_eq!(
                rx.try_recv().unwrap().value,
                Job::Data(DataCall::Import(path.to_string_lossy().into_owned()))
            );
            app.handle_data_reply(
                &ctx,
                DataReply::Imported(Ok(LandingSummary {
                    protocol: protocol.into(),
                    ..summary()
                })),
            );
            assert_eq!(app.landing.notice, Some(Key::LandingSaved));
            assert_eq!(app.vm.meta.landing_protocol.as_deref(), Some(protocol));
        }
        let good = app.vm.meta.clone();
        assert_eq!(good.landing_file.as_deref(), Some("synthetic.yaml"));
        assert!(good.landing_imported_at.is_some());
        assert!(!good.to_text().contains(&*path.to_string_lossy()));
        assert!(app.vm.panel_pick());
        app.vm.panel_picked(Some(path)).unwrap();
        app.handle_data_reply(
            &ctx,
            DataReply::Imported(Err(Failure::Import(crate::model::ImportIssue::Replace))),
        );
        assert_eq!(app.vm.meta, good);
        assert!(app.vm.panel_problem().is_some());
        app.read_landing();
        app.landing_read(next_read(&rx), Ok(Some(summary())));
        assert!(app.vm.panel_problem().is_none());
        assert_eq!(app.vm.meta, good);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn old_ticket_and_late_reply_cannot_replace_new_import() {
        let (mut app, rx) = fixture(false);
        app.read_landing();
        let start = next_read(&rx);
        app.vm.start(Command::OpenLogDir);
        app.sync_landing();
        assert!(!app.landing.waiting());
        app.handle_outcome(Outcome::Done(Command::OpenLogDir));
        app.read_landing();
        let retry = next_read(&rx);
        app.landing_read(start - Duration::from_secs(1), Ok(Some(summary())));
        assert!(app.landing.waiting());
        app.landing_read(retry, Ok(None));
        assert_eq!(app.landing.notice, Some(Key::MetaNoFile));
        assert!(app.vm.panel_pick());
        app.vm
            .panel_picked(Some(std::env::temp_dir().join("replacement.json")))
            .unwrap();
        app.handle_data_reply(
            &egui::Context::default(),
            DataReply::Imported(Ok(summary())),
        );
        app.landing_read(start, Ok(None));
        assert_eq!(
            app.vm.meta.landing_file.as_deref(),
            Some("replacement.json")
        );
        drop(rx);
        app.read_landing();
        assert!(!app.landing.waiting());
        assert_eq!(app.landing.notice, Some(Key::LandingReadFailed));
    }

    #[test]
    fn worker_reads_only_summary_without_picker_network_or_connect() {
        struct Fake(usize);
        impl Backend for Fake {
            fn call(&mut self, request: Request) -> Result<Response, Failure> {
                assert_eq!(request, Request::SavedLanding);
                self.0 += 1;
                Ok(Response::SavedLanding {
                    landing: Some(summary()),
                })
            }
        }
        let (jobs, rx) = mpsc::channel();
        let (tx, out) = mpsc::channel();
        let start = Instant::now();
        for value in [Job::ReadLanding(start), Job::Stop] {
            jobs.send(Ticketed { ticket: 4, value }).unwrap();
        }
        let mut fake = Fake(0);
        run_worker(&mut fake, &rx, &tx, &|| {}, POLL_INTERVAL);
        assert_eq!(fake.0, 1);
        assert_eq!(
            out.try_recv().unwrap(),
            Ticketed {
                ticket: 4,
                value: Update::SavedLanding(start, Ok(Some(summary())))
            }
        );
        assert!(out.try_recv().is_err());
    }

    #[test]
    fn plaintext_check_scan_reads_yaml_and_json_forms() {
        let dir = std::env::temp_dir().join("nextfo-ui-plaintext-scan");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, text: &str| {
            let path = dir.join(name);
            std::fs::write(&path, text).unwrap();
            path
        };
        assert!(check_url_plaintext(&write(
            "a.yaml",
            "check_url: http://example.com/ip\n"
        )));
        assert!(check_url_plaintext(&write(
            "b.json",
            "{\"check_url\": \"http://example.com/ip\"}\n"
        )));
        assert!(!check_url_plaintext(&write(
            "c.yaml",
            "check_url: https://example.com/ip\n"
        )));
        assert!(!check_url_plaintext(&write(
            "d.yaml",
            "# check_url: http://example.com/ip\nname: x\n"
        )));
        assert!(check_url_plaintext(&write(
            "compact.json",
            r#"{"landing":{},"check_url":"http:\/\/example.com\/ip"}"#
        )));
        assert!(!check_url_plaintext(&write(
            "nested.json",
            "{\n  \"landing\": {\n    \"check_url\": \"http://example.com/ip\"\n  }\n}"
        )));
        assert!(!check_url_plaintext(&write(
            "secure.json",
            r#"{"check_url":"https://example.com/ip"}"#
        )));
        assert!(!check_url_plaintext(&dir.join("missing.yaml")));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
