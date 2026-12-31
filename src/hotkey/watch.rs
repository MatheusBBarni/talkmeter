//! Keeps the shortcut working while the Accessibility permission comes and goes.
//!
//! [`Watch`] decides and [`System`] touches macOS, so the tests grant and take
//! away the permission without asking anyone.

use std::time::{Duration, Instant};

use handy_keys::{KeyEvent, Modifiers};

use super::{OwnKeys, Translator};
use crate::core::machine::{Event, KeyInput, ShortcutStatus};
use crate::core::overlay::Shortcut;

/// The longest a step takes. It bounds how late the end of the app and a change
/// of the permission are noticed.
pub(super) const STEP: Duration = Duration::from_secs(1);
/// How often to try again when each try makes macOS create an event tap. A
/// change of the permission does not wait for it, within [`EARLY_TRIES`].
const SLOW_RETRY: Duration = Duration::from_secs(30);
/// How many times to try again after one [`STEP`] when macOS stops saying that
/// the permission is missing. It may still refuse the tap for a moment. The
/// limit is there because asking about taps too often has crashed a whole Mac
/// (<https://github.com/cjpais/Handy/issues/1827>).
const QUICK_RETRIES: u32 = 5;
/// How many tries the changes that macOS announces may bring forward. They can
/// be about any app and never end, so each one spent takes a [`SLOW_RETRY`] to
/// come back.
const EARLY_TRIES: u32 = 5;

/// The keyboard and the permission, as macOS gives them.
pub(super) trait System {
    fn now(&self) -> Instant;
    fn wait(&mut self, time: Duration);
    /// Starts to receive keys.
    fn connect(&mut self) -> handy_keys::Result<()>;
    /// Stops receiving keys and gets out of the way of the keyboard.
    fn disconnect(&mut self);
    /// The next key, or [`handy_keys::Error::Timeout`]. Only while connected.
    fn next_key(&mut self, limit: Duration) -> handy_keys::Result<KeyEvent>;
    /// Whether some app gained or lost some permission since the last call.
    /// It has to be cheap, because it runs after every key.
    fn permissions_changed(&mut self) -> bool;
    /// Whether this app has the permission right now, whatever it had before.
    fn has_permission(&mut self) -> bool;
    /// Makes macOS tell the user about the permission.
    fn ask_for_permission(&mut self);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Starting,
    Active,
    /// The permission is missing. `denied` means that macOS said so since then.
    /// Until it does, its answer may still be the one from before.
    NoPermission {
        denied: bool,
    },
    Failed,
}

pub(super) struct Watch<S> {
    system: S,
    shortcut: Modifiers,
    own_keys: OwnKeys,
    translator: Translator,
    state: State,
    asked: bool,
    retry_at: Instant,
    /// How many of the [`QUICK_RETRIES`] are left.
    quick_retries: u32,
    /// How many of the [`EARLY_TRIES`] are left.
    early_tries: u32,
    /// macOS may take a moment to apply a change it has already announced, so
    /// every change is looked at twice.
    look_again_at: Option<Instant>,
}

impl<S: System> Watch<S> {
    pub fn new(system: S, shortcut: Modifiers, own_keys: OwnKeys) -> Self {
        Self {
            retry_at: system.now(),
            system,
            shortcut,
            own_keys,
            translator: Translator::new(shortcut),
            state: State::Starting,
            asked: false,
            quick_retries: 0,
            early_tries: EARLY_TRIES,
            look_again_at: None,
        }
    }

    /// Does the next thing there is to do, in about [`STEP`] at most.
    pub fn step(&mut self, sink: &mut impl FnMut(Instant, Event)) {
        if self.state == State::Active {
            self.listen(sink);
            return;
        }
        let may_have_changed = self.permission_may_have_changed();
        if self.system.now() >= self.retry_at {
            self.early_tries = EARLY_TRIES.min(self.early_tries + 1);
            self.connect(sink);
        } else if may_have_changed && self.early_tries > 0 {
            self.early_tries -= 1;
            self.connect(sink);
        } else {
            self.system.wait(STEP);
        }
    }

    fn listen(&mut self, sink: &mut impl FnMut(Instant, Event)) {
        match self.system.next_key(STEP) {
            Ok(event) => self.key(&event, sink),
            Err(handy_keys::Error::Timeout) => {}
            Err(error) => {
                self.system.disconnect();
                if self.system.has_permission() {
                    self.failed(&error, sink);
                } else {
                    self.revoked(sink);
                }
                return;
            }
        }
        if self.permission_may_have_changed() && !self.system.has_permission() {
            // Without the permission an active tap makes every key and click of
            // the Mac wait for nothing.
            self.system.disconnect();
            self.revoked(sink);
        }
    }

    fn key(&mut self, event: &KeyEvent, sink: &mut impl FnMut(Instant, Event)) {
        let now = self.system.now();
        if self.own_keys.claim(event, now) {
            return;
        }
        let Some(input) = self.translator.translate(event) else {
            return;
        };
        match input {
            KeyInput::ShortcutDown => log::debug!("shortcut pressed"),
            KeyInput::ShortcutUp => log::debug!("shortcut released"),
            // What the user types elsewhere never goes to the log, not even
            // that it happened.
            KeyInput::Escape | KeyInput::Other => {}
        }
        sink(now, Event::Key(input));
    }

    fn connect(&mut self, sink: &mut impl FnMut(Instant, Event)) {
        match self.system.connect() {
            Ok(()) => {
                // Keys were lost in between, so nothing is known to be down.
                self.translator = Translator::new(self.shortcut);
                log::info!("the shortcut is active");
                let status = ShortcutStatus::Active(name(self.shortcut));
                self.enter(State::Active, status, sink);
            }
            Err(handy_keys::Error::AccessibilityNotGranted) => {
                self.retry_at = self.system.now() + STEP;
                self.quick_retries = QUICK_RETRIES;
                let denied = State::NoPermission { denied: true };
                if matches!(self.state, State::NoPermission { .. }) {
                    self.state = denied;
                } else {
                    log::info!("the shortcut waits for the Accessibility permission");
                    self.enter(denied, ShortcutStatus::NoPermission, sink);
                }
                if !self.asked {
                    self.asked = true;
                    self.system.ask_for_permission();
                }
            }
            // macOS may go on telling a running app that it has a permission
            // that was taken away, and then this is how the lack of it shows.
            Err(_) if self.state == (State::NoPermission { denied: false }) => {
                self.retry_at = self.system.now() + SLOW_RETRY;
            }
            Err(_)
                if self.state == (State::NoPermission { denied: true })
                    && self.quick_retries > 0 =>
            {
                self.quick_retries -= 1;
                self.retry_at = self.system.now() + STEP;
            }
            Err(error) => self.failed(&error, sink),
        }
    }

    fn failed(&mut self, error: &handy_keys::Error, sink: &mut impl FnMut(Instant, Event)) {
        self.retry_at = self.system.now() + SLOW_RETRY;
        if self.state != State::Failed {
            log::error!("the shortcut does not work: {error}");
            self.enter(State::Failed, ShortcutStatus::Failed, sink);
        }
    }

    fn revoked(&mut self, sink: &mut impl FnMut(Instant, Event)) {
        log::info!("the Accessibility permission was taken away");
        // Whoever took it away does not want to be asked for it.
        self.asked = true;
        // Soon, to hear macOS deny it before it can come back.
        self.retry_at = self.system.now() + STEP;
        let state = State::NoPermission { denied: false };
        self.enter(state, ShortcutStatus::NoPermission, sink);
    }

    fn enter(
        &mut self,
        state: State,
        status: ShortcutStatus,
        sink: &mut impl FnMut(Instant, Event),
    ) {
        self.state = state;
        sink(self.system.now(), Event::Shortcut(status));
    }

    fn permission_may_have_changed(&mut self) -> bool {
        let now = self.system.now();
        if self.system.permissions_changed() {
            self.look_again_at = Some(now + STEP);
            return true;
        }
        let again = self.look_again_at.is_some_and(|at| now >= at);
        if again {
            self.look_again_at = None;
        }
        again
    }
}

fn name(shortcut: Modifiers) -> Shortcut {
    Shortcut {
        control: shortcut.intersects(Modifiers::CTRL),
        option: shortcut.intersects(Modifiers::OPT),
        shift: shortcut.intersects(Modifiers::SHIFT),
        command: shortcut.intersects(Modifiers::CMD),
    }
}

#[cfg(test)]
mod tests;
