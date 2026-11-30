// Actual worker publication and queued-control boundaries for a captured pair.
#[test]
fn combined_snapshot_worker_publishes_both_views_same_ticket_without_status_io() {
    use std::cell::Cell;
    struct Pair;
    impl Backend for Pair {
        fn snapshot(&mut self)->nextfo_service::diagnostic_client::SnapshotRead {
            nextfo_service::diagnostic_client::SnapshotRead {diagnostic:diagnostic(1,1),status:Some(status(UiState::Unprotected,4)),snapshot_failure:None}
        }
        fn call(&mut self,_:Request)->Result<Response,Failure>{panic!("unexpected extra status")}
    }
    let(tx,rx)=mpsc::channel();let(up,updates)=mpsc::channel();let wakes=Cell::new(0);
    tx.send(Ticketed{ticket:7,value:Job::Refresh}).unwrap();
    run_worker(&mut Pair,&rx,&up,&||{let n=wakes.get()+1;wakes.set(n);if n==2{tx.send(Ticketed{ticket:7,value:Job::Stop}).unwrap();}},Duration::ZERO);
    let out:Vec<_>=updates.try_iter().collect();
    assert!(matches!(&out[..],[Ticketed{ticket:7,value:Update::Diagnostic(_)},Ticketed{ticket:7,value:Update::Status(Ok(_))}]));
}
#[test]
fn combined_snapshot_worker_control_queued_during_capture_discards_old_status() {
    struct Pair { sender:mpsc::Sender<Ticketed<Job>>,calls:Vec<&'static str> }
    impl Backend for Pair {
        fn snapshot(&mut self)->nextfo_service::diagnostic_client::SnapshotRead {
            self.calls.push("snapshot");self.sender.send(Ticketed{ticket:9,value:Job::Run(Command::Disconnect)}).unwrap();
            nextfo_service::diagnostic_client::SnapshotRead{diagnostic:diagnostic(1,1),status:Some(status(UiState::Unprotected,4)),snapshot_failure:None}
        }
        fn call(&mut self,r:Request)->Result<Response,Failure>{assert_eq!(r,Request::Disconnect);self.calls.push("disconnect");self.sender.send(Ticketed{ticket:9,value:Job::Stop}).unwrap();Ok(Response::Disconnected{block_kept:true})}
    }
    let(tx,rx)=mpsc::channel();let(up,updates)=mpsc::channel();let mut backend=Pair{sender:tx,calls:Vec::new()};
    run_worker(&mut backend,&rx,&up,&||{},Duration::ZERO);
    let out:Vec<_>=updates.try_iter().collect();assert_eq!(backend.calls,["snapshot","disconnect"]);
    assert!(matches!(&out[..],[Ticketed{ticket:0,value:Update::Diagnostic(_)},Ticketed{ticket:9,value:Update::Outcome(_)}]));
}
#[test]
fn combined_snapshot_worker_blocking_capture_retains_owner_then_honors_stop() {
    struct Pair { entered:mpsc::Sender<()>,release:mpsc::Receiver<()> }
    impl Backend for Pair {
        fn snapshot(&mut self)->nextfo_service::diagnostic_client::SnapshotRead {
            self.entered.send(()).unwrap();self.release.recv().unwrap();
            nextfo_service::diagnostic_client::SnapshotRead{diagnostic:diagnostic(1,1),status:Some(status(UiState::Unprotected,4)),snapshot_failure:None}
        }
        fn call(&mut self,_:Request)->Result<Response,Failure>{panic!("status must be discarded")}
    }
    let(tx,rx)=mpsc::channel();let(up,updates)=mpsc::channel();let(entered,ready)=mpsc::channel();let(release,blocked)=mpsc::channel();
    let worker=std::thread::spawn(move||run_worker(&mut Pair{entered,release:blocked},&rx,&up,&||{},Duration::ZERO));
    ready.recv().unwrap();assert!(!worker.is_finished());tx.send(tag(Job::Stop)).unwrap();release.send(()).unwrap();worker.join().unwrap();
    assert!(matches!(&updates.try_iter().collect::<Vec<_>>()[..],[Ticketed{value:Update::Diagnostic(_),..}]));
}
