//! Dormant model events are synthetic inputs, never native completion evidence.
//! No callback context, handle, clock, epoch, observation or release permission.
#[derive(Clone, Copy)]
pub enum Source {
    Interface,
    Address,
    Route,
    Wake,
}

impl Source {
    fn index(self) -> usize {
        self as usize
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Unobserved,
    Registering,
    Registered,
    Unavailable,
    Closing,
    Closed,
}

#[derive(Clone, Copy)]
pub enum Event {
    BeginRegistration,
    RegistrationSucceeded,
    RegistrationFailed,
    InitialNotification,
    ChangeObserved,
    CallbackEntered,
    CallbackLeft,
    CancellationReturnedSuccess,
    CancellationFailed,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Effect {
    NoChange,
    Invalidate,
    Rejected,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RegistrationReports {
    Incomplete,
    AllReported,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CloseState {
    Unconfirmed,
    ModelQuiescent,
}

struct Slot {
    state: State,
    acquired: bool,
    callbacks: usize,
    initial_seen: bool,
}

impl Default for Slot {
    fn default() -> Self {
        Self {
            state: State::Unobserved,
            acquired: false,
            callbacks: 0,
            initial_seen: false,
        }
    }
}

#[derive(Default)]
pub struct Model {
    slots: [Slot; 4],
    closing: bool,
    rejected: bool,
}

impl Model {
    /// Only registration reports, never complete source/path qualification.
    /// S-37: AllReported also requires every source's initial
    /// notification; registration success alone is not a complete set.
    pub fn registration_reports(&self) -> RegistrationReports {
        if !self.closing
            && !self.rejected
            && self
                .slots
                .iter()
                .all(|s| s.state == State::Registered && s.callbacks == 0 && s.initial_seen)
        {
            RegistrationReports::AllReported
        } else {
            RegistrationReports::Incomplete
        }
    }

    /// A model result cannot authorize freeing any real callback context.
    pub fn close_state(&self) -> CloseState {
        if self.closing
            && !self.rejected
            && self
                .slots
                .iter()
                .all(|s| s.state == State::Closed && s.callbacks == 0)
        {
            CloseState::ModelQuiescent
        } else {
            CloseState::Unconfirmed
        }
    }

    pub fn begin_close(&mut self) -> Effect {
        if self.closing {
            self.rejected = true;
            return Effect::Rejected;
        }
        self.closing = true;
        let mut abnormal = false;
        for slot in &mut self.slots {
            slot.state = match slot.state {
                State::Registered => State::Closing,
                _ => {
                    // Missing/in-flight registration has no known cancellation owner.
                    self.rejected = true;
                    abnormal = true;
                    State::Closing
                }
            };
        }
        // S-37: an abnormal close is reported, not hidden as NoChange.
        if abnormal {
            Effect::Rejected
        } else {
            Effect::NoChange
        }
    }

    pub fn apply(&mut self, source: Source, event: Event) -> Effect {
        let slot = &mut self.slots[source.index()];
        let accepted = match event {
            Event::BeginRegistration if !self.closing && slot.state == State::Unobserved => {
                slot.state = State::Registering;
                true
            }
            Event::RegistrationSucceeded if !self.closing && slot.state == State::Registering => {
                slot.state = State::Registered;
                slot.acquired = true;
                true
            }
            Event::RegistrationFailed if !self.closing && slot.state == State::Registering => {
                slot.state = State::Unavailable;
                false // Failure does not establish absence of native resources.
            }
            Event::InitialNotification
                if !self.closing
                    && !slot.initial_seen
                    && matches!(slot.state, State::Registering | State::Registered) =>
            {
                slot.initial_seen = true;
                true
            }
            Event::ChangeObserved => {
                // S-37: a change signal is never swallowed. It always
                // invalidates; abnormal context (closing, unavailable,
                // closed, unobserved, or already rejected) additionally
                // latches rejection so no report can claim completeness.
                if self.closing
                    || self.rejected
                    || !matches!(slot.state, State::Registering | State::Registered)
                {
                    self.rejected = true;
                }
                if slot.state == State::Registering {
                    // Continuity during registration is unknown.
                    self.rejected = true;
                }
                return Effect::Invalidate;
            }
            Event::CallbackEntered
                if matches!(
                    slot.state,
                    State::Registering | State::Registered | State::Closing
                ) =>
            {
                if let Some(next) = slot.callbacks.checked_add(1) {
                    slot.callbacks = next;
                    true
                } else {
                    false
                }
            }
            Event::CallbackLeft if slot.callbacks > 0 => {
                slot.callbacks -= 1;
                true
            }
            Event::CancellationReturnedSuccess
                if self.closing && slot.state == State::Closing && slot.acquired =>
            {
                slot.state = State::Closed;
                true
            }
            Event::CancellationFailed if self.closing && slot.state == State::Closing => {
                slot.state = State::Unavailable;
                false
            }
            _ => false,
        };
        if !accepted {
            self.rejected = true;
        }
        if self.rejected {
            Effect::Rejected
        } else {
            Effect::NoChange
        }
    }
}

#[cfg(test)]
#[path = "path_source_lifecycle_tests.rs"]
mod tests;
