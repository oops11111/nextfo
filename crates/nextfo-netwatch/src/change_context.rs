//! Change-notification callback gate, shared by the Windows notifier.
//!
//! Registration is two-step: the first notification can fire before the
//! second is registered and the context is enabled. Events dispatched
//! while disabled are not dropped (S-20): they latch `pending`, and
//! `enable` replays exactly one coalesced callback. The callback means
//! "something changed, re-detect", so coalescing is correct and the
//! downstream debouncer sees at most one extra wakeup.

use std::sync::atomic::{AtomicBool, Ordering};

/// Callback invoked (from a system thread pool thread) on any interface or
/// unicast address change. Must be cheap and must not block.
pub type ChangeCallback = Box<dyn Fn() + Send + Sync + 'static>;

pub(crate) struct CallbackContext {
    enabled: AtomicBool,
    pending: AtomicBool,
    callback: ChangeCallback,
}

impl CallbackContext {
    pub(crate) fn new(callback: ChangeCallback) -> Self {
        Self {
            enabled: AtomicBool::new(false),
            pending: AtomicBool::new(false),
            callback,
        }
    }

    #[cfg(all(test, windows))]
    pub(crate) fn new_enabled(callback: ChangeCallback) -> Self {
        Self {
            enabled: AtomicBool::new(true),
            pending: AtomicBool::new(false),
            callback,
        }
    }

    /// Invoke the callback without letting a panic cross the FFI
    /// boundary (S-30): dispatch runs on a system thread-pool thread
    /// inside an `extern "system"` callback, where unwinding is UB /
    /// process abort. A panicking callback is swallowed; the change
    /// it missed is recovered by the next event or re-detect. (With
    /// panic=abort builds this cannot help; the callback contract
    /// still requires cheap, non-panicking work.)
    fn invoke(&self) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            (self.callback)();
        }));
    }

    /// Enable delivery and replay one coalesced callback if any event was
    /// dispatched while disabled.
    pub(crate) fn enable(&self) {
        // SeqCst on both flags: dispatch stores `pending` before loading
        // `enabled`, so an event racing this enable is either delivered by
        // dispatch itself or observed by the swap below, never lost.
        self.enabled.store(true, Ordering::SeqCst);
        if self.pending.swap(false, Ordering::SeqCst) {
            self.invoke();
        }
    }

    pub(crate) fn disable(&self) {
        self.enabled.store(false, Ordering::SeqCst);
    }

    pub(crate) fn dispatch(&self) {
        self.pending.store(true, Ordering::SeqCst);
        if self.enabled.load(Ordering::SeqCst) && self.pending.swap(false, Ordering::SeqCst) {
            self.invoke();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering as AtomicOrdering},
        Arc,
    };

    fn counting_context() -> (CallbackContext, Arc<AtomicUsize>) {
        let delivered = Arc::new(AtomicUsize::new(0));
        let delivered_in_callback = Arc::clone(&delivered);
        let context = CallbackContext::new(Box::new(move || {
            delivered_in_callback.fetch_add(1, AtomicOrdering::SeqCst);
        }));
        (context, delivered)
    }

    #[test]
    fn s20_events_during_registration_replay_once_on_enable() {
        let (context, delivered) = counting_context();
        // Events arriving before enable (the registration window) are
        // latched, not delivered and not dropped.
        context.dispatch();
        context.dispatch();
        assert_eq!(delivered.load(AtomicOrdering::SeqCst), 0);
        // Enable replays exactly one coalesced callback.
        context.enable();
        assert_eq!(delivered.load(AtomicOrdering::SeqCst), 1);
        // After enable, events deliver immediately.
        context.dispatch();
        assert_eq!(delivered.load(AtomicOrdering::SeqCst), 2);
    }

    #[test]
    fn s30_panicking_callback_does_not_escape_dispatch() {
        let context = CallbackContext::new(Box::new(|| panic!("callback bug")));
        context.enable();
        // Must return normally; the panic is contained at the gate.
        context.dispatch();
        context.dispatch();
    }

    #[test]
    fn s20_enable_without_pending_events_does_not_replay() {
        let (context, delivered) = counting_context();
        context.enable();
        assert_eq!(delivered.load(AtomicOrdering::SeqCst), 0);
        context.dispatch();
        assert_eq!(delivered.load(AtomicOrdering::SeqCst), 1);
    }

    #[test]
    fn s20_dispatch_after_disable_is_not_delivered() {
        let (context, delivered) = counting_context();
        context.enable();
        context.disable();
        context.dispatch();
        assert_eq!(delivered.load(AtomicOrdering::SeqCst), 0);
    }
}
