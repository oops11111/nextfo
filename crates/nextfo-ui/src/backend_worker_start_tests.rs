//! Pure starter and windowless production dispatch tests; no native constructor.
use super::*;
use crate::model::Failure;
use nextfo_service::protocol::LandingSummary;
use std::sync::atomic::{AtomicUsize, Ordering};

fn at_exit() -> FirstRun {
    let mut fr = FirstRun::new();
    fr.on_service(Some(&first_run::blocking_status()));
    fr.understood();
    fr
}

fn at_accel() -> FirstRun {
    let mut fr = at_exit();
    fr.pick_exit_file().unwrap();
    fr.file_picked(Some(PathBuf::from(r"Z:\synthetic-exit.yaml")))
        .unwrap();
    fr.import_finished(Ok(LandingSummary {
        check_url_present: None,
        check_url_plaintext_http: false,
        protocol: "vless-reality".into(),
        connect_ready: true,
    }));
    fr.exit_continue();
    fr
}

#[test]
fn rejected_starter_never_runs_work_and_initial_state_is_truthful() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    let started = start_backend_worker(
        |_work| Err::<(), _>(()),
        move || {
            observed.fetch_add(1, Ordering::Relaxed);
        },
    );
    assert!(!started);
    assert_eq!(calls.load(Ordering::Relaxed), 0);
    let mut vm = ViewModel::new();
    let mut fr = Some(FirstRun::new());
    apply_backend_start(started, &mut vm, &mut fr);
    assert_eq!(vm.last_failure(), Some(Failure::WorkerNotStarted));
    assert_eq!(Failure::WorkerNotStarted.key(), Key::ErrWorkerNotStarted);
    assert_eq!(
        Key::ErrWorkerNotStarted.text(Lang::Zh),
        "操作未启动，请重新启动 Nextfo"
    );
    assert_eq!(
        Key::ErrWorkerNotStarted.text(Lang::En),
        "Background worker did not start. Restart Nextfo."
    );
    assert_eq!(fr.as_ref().unwrap().step(), Step::Guard);
    assert_eq!(fr.as_ref().unwrap().busy(), None);
    assert_eq!(
        fr.as_ref().unwrap().problem(),
        Some(first_run::Problem::Service(Failure::WorkerNotStarted))
    );
}

#[test]
fn successful_starter_and_initial_state_keep_existing_contract() {
    let calls = Arc::new(AtomicUsize::new(0));
    let observed = calls.clone();
    assert!(start_backend_worker(
        |work: Box<dyn FnOnce() + Send>| {
            work();
            Ok::<(), ()>(())
        },
        Box::new(move || {
            observed.fetch_add(1, Ordering::Relaxed);
        }) as Box<dyn FnOnce() + Send>
    ));
    assert_eq!(calls.load(Ordering::Relaxed), 1);
    let mut vm = ViewModel::new();
    let mut fr = Some(FirstRun::new());
    let before = fr.clone();
    apply_backend_start(true, &mut vm, &mut fr);
    assert_eq!(fr, before);
    assert_eq!(vm.last_failure(), None);
}

#[test]
fn production_dispatch_settles_only_unsent_backend_actions_without_effects() {
    for case in 0..4 {
        let mut fr = if case == 0 { at_exit() } else { at_accel() };
        let action = match case {
            0 => {
                fr.pick_exit_file().unwrap();
                fr.file_picked(Some(PathBuf::from(r"Z:\synthetic-exit.yaml")))
                    .unwrap()
            }
            1 => fr.subscribe("https://example.com/synthetic").unwrap(),
            2 => {
                fr.subscribe("https://example.com/synthetic").unwrap();
                fr.subscribe_finished(Ok((1, 0))).unwrap()
            }
            _ => {
                fr.skip_accel();
                fr.connect().unwrap()
            }
        };
        let step = fr.step();
        let (jobs, job_rx) = mpsc::channel();
        let (_updates, up_rx) = mpsc::channel();
        let mut app = ui_submit_integration_tests::own_app(jobs, up_rx);
        app.backend_started = false;
        app.first_run = Some(fr);
        app.sub_input = "synthetic".into();
        app.vm.meta.front_ref = Some("keep-synthetic-selection".into());
        let before_meta = app.vm.meta.clone();
        let before_saved = app.saved_meta.clone();
        app.perform(&egui::Context::default(), action);
        let fr = app.first_run.as_ref().unwrap();
        assert_eq!(fr.step(), step);
        assert_eq!(fr.busy(), None);
        assert_eq!(
            fr.problem(),
            Some(first_run::Problem::Service(Failure::WorkerNotStarted))
        );
        assert!(job_rx.try_recv().is_err());
        assert_eq!(app.vm.meta, before_meta);
        assert_eq!(app.saved_meta, before_saved);
        assert!(app.marker.is_none() && app.meta_path.is_none() && app.tray.is_none());
        if case == 1 {
            assert!(app.sub_input.is_empty());
        }
        assert!(app.side_rx.try_recv().is_err());
    }
}

#[test]
fn backend_failure_cannot_settle_independent_installer_or_picker_owner() {
    let mut install = FirstRun::new();
    install.install().unwrap();
    let before = install.clone();
    install.backend_not_started();
    assert_eq!(install, before);
    let mut pick = at_exit();
    pick.pick_exit_file().unwrap();
    let before = pick.clone();
    pick.backend_not_started();
    assert_eq!(pick, before);
}

#[test]
fn normal_backend_actions_reject_before_pending_or_queue_and_exit_remains_available() {
    let (jobs, job_rx) = mpsc::channel();
    let (_updates, up_rx) = mpsc::channel();
    let mut app = ui_submit_integration_tests::own_app(jobs, up_rx);
    app.backend_started = false;
    apply_backend_start(false, &mut app.vm, &mut app.first_run);
    assert!(app.first_run.is_none());
    let before_meta = app.vm.meta.clone();
    let before_saved = app.saved_meta.clone();
    let ticket = app.vm.ticket();
    for command in [
        Command::Connect,
        Command::Disconnect,
        Command::Retry,
        Command::Check,
        Command::Unlock,
        Command::OpenLogDir,
    ] {
        app.send(command);
        assert!(app.vm.pending().is_none());
        assert_eq!(app.vm.ticket(), ticket);
        assert_eq!(app.vm.last_failure(), Some(Failure::WorkerNotStarted));
    }
    app.refresh();
    app.list_fronts();
    app.set_front(Some("synthetic-unused".into()));
    assert!(app.queue(Job::Refresh).is_err());
    assert!(app.vm.pending().is_none() && app.vm.panel_busy().is_none());
    assert_eq!(app.vm.meta, before_meta);
    assert_eq!(app.saved_meta, before_saved);
    assert_eq!(app.vm.last_failure(), Some(Failure::WorkerNotStarted));
    assert!(job_rx.try_recv().is_err());
    app.exit_ui(&egui::Context::default());
    assert!(app.exiting);
    assert!(job_rx.try_recv().is_err());
}

#[test]
fn independent_panel_picker_can_finish_without_importing_when_backend_never_started() {
    let (jobs, job_rx) = mpsc::channel();
    let (_updates, up_rx) = mpsc::channel();
    let mut app = ui_submit_integration_tests::own_app(jobs, up_rx);
    // Synthetic pre-existing local picker owner; this is not a real constructor history.
    app.vm.apply_poll(Ok(first_run::blocking_status()));
    app.vm.show(View::ExitPanel);
    assert!(app.vm.panel_pick());
    app.backend_started = false;
    apply_backend_start(false, &mut app.vm, &mut app.first_run);
    let meta = app.vm.meta.clone();
    app.handle_side(
        &egui::Context::default(),
        SideMsg::Picked {
            ticket: app.vm.ticket(),
            path: Some(PathBuf::from(r"Z:\synthetic-unused.yaml")),
        },
    );
    assert!(app.vm.panel_busy().is_none());
    assert_eq!(app.vm.meta, meta);
    assert_eq!(app.vm.last_failure(), Some(Failure::WorkerNotStarted));
    assert!(job_rx.try_recv().is_err());
}
