//! Windowless production dispatch + synchronous fake worker. Never constructor/native UI.
use super::*;
use crate::backend::fake::FakeBackend;
use crate::model::Failure;
use eframe::App as _;
use nextfo_service::protocol::{ErrorCode, LandingSummary, Request, Response};
use std::time::Duration;

fn skipped_ready() -> FirstRun {
    let mut fr = FirstRun::new();
    fr.on_service(Some(&first_run::blocking_status()));
    fr.understood();
    assert_eq!(fr.pick_exit_file(), Some(Action::PickExitFile));
    // A synthetic path value only; no picker/import/filesystem call.
    assert!(matches!(
        fr.file_picked(Some(PathBuf::from(r"Z:\synthetic-exit.yaml"))),
        Some(Action::Import(_))
    ));
    fr.import_finished(Ok(LandingSummary {
        check_url_present: None,
        check_url_plaintext_http: false,
        protocol: "vless-reality".into(),
        connect_ready: true,
    }));
    fr.exit_continue();
    assert_eq!(fr.step(), Step::Accel);
    fr.skip_accel();
    assert_eq!(fr.chosen(), None);
    assert_eq!(fr.step(), Step::Ready);
    fr
}

#[test]
fn production_skip_dispatch_clears_stale_front_and_only_matching_outcome_completes() {
    for reply in [
        Ok(Response::Connected),
        Err(Failure::Rejected(ErrorCode::AlreadyConnected)),
        Err(Failure::Unreachable),
    ] {
        let success = matches!(
            reply,
            Ok(Response::Connected) | Err(Failure::Rejected(ErrorCode::AlreadyConnected))
        );
        let (jobs, job_rx) = mpsc::channel();
        let (updates, up_rx) = mpsc::channel();
        // Existing test-only bare object: no native constructor, paths, worker or tray.
        let mut app = ui_submit_integration_tests::own_app(jobs, up_rx);
        app.vm.meta.front_ref = Some("stale-synthetic-front".into());
        app.saved_meta = app.vm.meta.clone();
        app.first_run = Some(skipped_ready());
        assert!(app.meta_path.is_none() && app.marker.is_none() && app.tray.is_none());
        let ctx = egui::Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        let action = app.first_run.as_mut().unwrap().connect().unwrap();
        assert_eq!(action, Action::Connect(None));
        // This is the real production arm, not a reconstructed dispatch helper.
        app.perform(&ctx, action);
        assert_eq!(app.vm.meta.front_ref, None);
        assert_eq!(app.saved_meta.front_ref, None); // Memory only: no persistence path.
        assert_eq!(app.first_run.as_ref().unwrap().chosen(), None);
        assert_eq!(app.first_run.as_ref().unwrap().busy(), Some(Busy::Connect));
        let actual: Vec<_> = job_rx.try_iter().collect();
        assert_eq!(actual.len(), 2);
        assert_eq!(actual[0].value, Job::SetFront(None));
        assert_eq!(actual[1].value, Job::Run(Command::Connect));
        assert!(actual[0].ticket < actual[1].ticket);
        let ticket = actual[1].ticket;
        // Exercise the actual App::logic ticket filter before any matching result.
        updates
            .send(Ticketed {
                ticket: ticket - 1,
                value: Update::Outcome(Outcome::Done(Command::Connect)),
            })
            .unwrap();
        app.logic(&ctx, &mut frame);
        assert_eq!(app.first_run.as_ref().unwrap().busy(), Some(Busy::Connect));
        assert!(job_rx.try_recv().is_err());

        let (work_tx, work_rx) = mpsc::channel();
        work_tx
            .send(Ticketed {
                ticket: actual[0].ticket,
                value: Job::SetFront(Some("stale-synthetic-front".into())),
            })
            .unwrap();
        for job in actual {
            work_tx.send(job).unwrap();
        }
        work_tx
            .send(Ticketed {
                ticket,
                value: Job::Stop,
            })
            .unwrap();
        let mut backend = FakeBackend {
            replies: [reply].into(),
            ..Default::default()
        };
        run_worker(
            &mut backend,
            &work_rx,
            &updates,
            &|| {},
            Duration::from_millis(1),
        );
        assert_eq!(
            backend.seen.len(),
            1,
            "no subscription or other backend calls"
        );
        let Request::Connect { params } = &backend.seen[0] else {
            panic!("connect only")
        };
        assert!(params.front_ref.is_none() && !params.stored_subscription);
        app.logic(&ctx, &mut frame);
        if success {
            assert!(app.first_run.is_none());
        } else {
            let fr = app.first_run.as_ref().unwrap();
            assert_eq!(fr.step(), Step::Ready);
            assert_eq!(fr.busy(), None);
            assert_eq!(
                fr.problem(),
                Some(first_run::Problem::Service(Failure::Unreachable))
            );
        }
        assert!(app.meta_path.is_none() && app.marker.is_none());
    }
}
