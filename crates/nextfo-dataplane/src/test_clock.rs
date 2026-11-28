use nextfo_core::operation::Clock;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub(crate) struct TestClock<F = fn(Duration)> {
    now: Mutex<Instant>,
    hook: F,
}
impl<F> TestClock<F> {
    pub fn new(hook: F) -> Self {
        Self {
            now: Mutex::new(Instant::now()),
            hook,
        }
    }
    pub fn advance(&self, duration: Duration) {
        let mut now = self.now.lock().unwrap();
        *now += duration;
    }
}
impl Default for TestClock {
    fn default() -> Self {
        Self::new(|_| {})
    }
}
impl<F: Fn(Duration)> Clock for TestClock<F> {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }
    fn sleep(&self, duration: Duration) {
        (self.hook)(duration);
        self.advance(duration);
    }
}
