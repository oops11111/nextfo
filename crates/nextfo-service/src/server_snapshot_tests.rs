// Actual framed server + shared admission, no native I/O.
#[test]
fn snapshot_blocking_guard_holds_core_and_stop_recheck_prevents_control_dispatch() {
    use std::sync::{Arc, atomic::{AtomicBool, AtomicUsize, Ordering}, mpsc};
    struct BlockingGuard { entered:mpsc::Sender<()>, release:mpsc::Receiver<()>, calls:Arc<AtomicUsize> }
    impl GuardBackend for BlockingGuard {
        fn status(&mut self)->Result<crate::protocol::GuardSummary,String>{self.calls.fetch_add(1,Ordering::SeqCst);self.entered.send(()).unwrap();self.release.recv().unwrap();Ok(Default::default())}
        fn unlock(&mut self)->Result<crate::core::UnlockSummary,String>{panic!("stopped control must not execute")}
    }
    let (entered,blocked)=mpsc::channel();let (release,wait)=mpsc::channel();
    let calls=Arc::new(AtomicUsize::new(0));let stop=Arc::new(AtomicBool::new(false));
    let core=Arc::new(Mutex::new(ServiceCore::new(BlockingGuard{entered,release:wait,calls:calls.clone()},FakeSession::default())));
    let worker_core=core.clone();let worker_stop=stop.clone();
    let framed=std::thread::spawn(move||{
        let input=hello_line()+&encode_request(&RequestLine::new(2,Request::ReadSnapshot));let mut output=Vec::new();
        let result=serve_connection_until(&worker_core,Cursor::new(input.into_bytes()),&mut output,||Ok(Some(elevated_admin())),||worker_stop.load(Ordering::SeqCst));
        (result,output)
    });
    blocked.recv().unwrap();assert!(core.try_lock().is_err());
    // A waiting Hello/control shares this same core gate; stop must be checked
    // AFTER acquisition, not only before waiting.
    let waiting_core=core.clone();let waiting_stop=stop.clone();
    let (waiting_tx,waiting_rx)=mpsc::channel();
    let control=std::thread::spawn(move||{waiting_tx.send(()).unwrap();with_running_core(&waiting_core,||waiting_stop.load(Ordering::SeqCst),|_|panic!("stopped queued handler"))});
    waiting_rx.recv().unwrap();stop.store(true,Ordering::SeqCst);release.send(()).unwrap();
    assert_eq!(control.join().unwrap().unwrap_err().kind(),io::ErrorKind::ConnectionAborted);
    let (result,output)=framed.join().unwrap();assert_eq!(result.unwrap_err().kind(),io::ErrorKind::ConnectionAborted);
    let replies:Vec<_>=output.split(|b|*b==b'\n').filter(|l|!l.is_empty()).map(|l|decode_response(l).unwrap()).collect();
    assert_eq!(replies.len(),1);assert!(matches!(replies[0].result,Some(Response::Hello{..})));
    assert_eq!(calls.load(Ordering::SeqCst),1);assert_eq!(Arc::strong_count(&core),1);
}
#[test]
fn snapshot_framing_preserves_writer_failure_and_single_capture() {
    struct FailSecond { bytes:Vec<u8>, replies:usize }
    impl Write for FailSecond {
        fn write(&mut self,b:&[u8])->io::Result<usize>{if self.replies>0{return Err(io::ErrorKind::BrokenPipe.into())}self.bytes.extend_from_slice(b);Ok(b.len())}
        fn flush(&mut self)->io::Result<()>{self.replies+=1;Ok(())}
    }
    let c=core();let input=hello_line()+&encode_request(&RequestLine::new(2,Request::ReadSnapshot));
    let mut output=FailSecond{bytes:Vec::new(),replies:0};
    assert_eq!(serve_connection(&c,Cursor::new(input.into_bytes()),&mut output,||Ok(Some(elevated_admin()))).unwrap_err().kind(),io::ErrorKind::BrokenPipe);
    assert_eq!(c.lock().unwrap().guard().status_calls,1);assert_eq!(c.lock().unwrap().guard().unlock_calls,0);
}
