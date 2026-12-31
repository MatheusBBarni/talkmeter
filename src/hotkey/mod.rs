//! The global shortcut: what the keyboard does, in the terms of `core`.
//!
//! `handy-keys` streams every key. [`Translator`] reduces that stream to
//! [`KeyInput`], and nothing past it knows which key was pressed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use handy_keys::{BlockingHotkeys, Hotkey, Key, KeyEvent, KeyboardListener, Modifiers};

use crate::core::machine::KeyInput;

/// How often the listening thread checks whether it should end.
const STOP_CHECK: Duration = Duration::from_secs(1);
/// How long a key we posted may take to come back through the listener.
const OWN_KEY_LIFETIME: Duration = Duration::from_secs(1);
/// One press and one release.
const EVENTS_PER_PASTE: u8 = 2;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Turns raw key events into [`KeyInput`].
#[derive(Debug)]
pub struct Translator {
    shortcut: Modifiers,
    held: bool,
}

impl Translator {
    pub fn new(shortcut: Modifiers) -> Self {
        Self {
            shortcut,
            held: false,
        }
    }

    pub fn translate(&mut self, event: &KeyEvent) -> Option<KeyInput> {
        let ours = event.modifiers & self.shortcut;
        let all_down = self.shortcut.matches(ours);
        let nothing_else = self.shortcut.matches(event.modifiers);

        if let Some(key) = event.key {
            // Any key brings the real state of the modifiers with it, so this
            // is where a release that got lost is noticed.
            self.held &= all_down;
            return match key {
                _ if !event.is_key_down => None,
                Key::Escape if event.modifiers.is_empty() => Some(KeyInput::Escape),
                _ => Some(KeyInput::Other),
            };
        }

        if event.is_key_down {
            if self.held {
                // One more modifier makes it a combination of another app.
                return (!nothing_else).then_some(KeyInput::Other);
            }
            self.held = nothing_else;
            return self.held.then_some(KeyInput::ShortcutDown);
        }
        let released = self.held && !all_down;
        self.held &= all_down;
        released.then_some(KeyInput::ShortcutUp)
    }
}

/// Recognizes the `Command + V` that we post ourselves.
///
/// The listener reports our events like any other, and they carry only the
/// `Command` flag even while the user holds more keys. Taken for the user's,
/// they would look like a release of the shortcut or like another key.
#[derive(Debug, Clone, Default)]
pub struct OwnKeys(Arc<Mutex<Option<Expected>>>);

#[derive(Debug)]
struct Expected {
    events: u8,
    until: Instant,
}

impl OwnKeys {
    /// Call right before posting `Command + V`.
    pub fn expect_paste(&self, now: Instant) {
        *lock(&self.0) = Some(Expected {
            events: EVENTS_PER_PASTE,
            until: now + OWN_KEY_LIFETIME,
        });
    }

    /// Whether this event is one of ours. Each posted event is claimed once.
    pub fn claim(&self, event: &KeyEvent, now: Instant) -> bool {
        // The key is not compared, because `V` moves with the keyboard layout.
        if event.key.is_none() || !Modifiers::CMD.matches(event.modifiers) {
            return false;
        }
        let mut slot = lock(&self.0);
        let Some(expected) = slot.as_mut().filter(|e| now <= e.until) else {
            *slot = None;
            return false;
        };
        expected.events -= 1;
        if expected.events == 0 {
            *slot = None;
        }
        true
    }
}

/// Keeps a lone `Esc` from the app in front while it is on.
///
/// `Esc` with any modifier always goes through.
#[derive(Debug, Clone, Default)]
pub struct EscapeBlock(BlockingHotkeys);

impl EscapeBlock {
    pub fn set(&self, on: bool) {
        let mut blocked = lock(&self.0);
        if on {
            blocked.insert(lone_escape());
        } else {
            blocked.remove(&lone_escape());
        }
    }

    /// Whether an `Esc` with these modifiers would be blocked now. This is the
    /// test `handy-keys` applies to every key.
    #[cfg(test)]
    pub fn blocks(&self, modifiers: Modifiers) -> bool {
        lock(&self.0)
            .iter()
            .any(|h| h.modifiers.matches(modifiers) && h.key == Some(Key::Escape))
    }
}

/// Listens until dropped.
#[derive(Debug)]
pub struct Listening {
    stop: Arc<AtomicBool>,
    escape: EscapeBlock,
}

impl Drop for Listening {
    fn drop(&mut self) {
        self.escape.set(false);
        // The thread notices within `STOP_CHECK`. Waiting for it here would
        // hold up the end of the app for nothing.
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Starts to listen on a thread of its own and sends each input to `sink`,
/// with the time it arrived.
pub fn listen(
    shortcut: Modifiers,
    own_keys: OwnKeys,
    escape: EscapeBlock,
    mut sink: impl FnMut(Instant, KeyInput) + Send + 'static,
) -> handy_keys::Result<Listening> {
    let listener = KeyboardListener::new_with_blocking(Arc::clone(&escape.0))?;
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    thread::spawn(move || {
        let mut translator = Translator::new(shortcut);
        while !stopped.load(Ordering::Relaxed) {
            match listener.recv_timeout(STOP_CHECK) {
                Ok(event) => {
                    let now = Instant::now();
                    if own_keys.claim(&event, now) {
                        continue;
                    }
                    if let Some(input) = translator.translate(&event) {
                        sink(now, input);
                    }
                }
                Err(handy_keys::Error::Timeout) => {}
                Err(error) => {
                    log::error!("the global shortcut stopped: {error}");
                    break;
                }
            }
        }
    });
    Ok(Listening { stop, escape })
}

fn lone_escape() -> Hotkey {
    Hotkey {
        modifiers: Modifiers::empty(),
        key: Some(Key::Escape),
    }
}

#[cfg(test)]
mod tests;
