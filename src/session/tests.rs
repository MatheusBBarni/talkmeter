use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use futures::StreamExt;
use futures::executor::block_on;

use super::*;
use crate::core::machine::KeyInput;
use crate::core::overlay::FailureKind;
use crate::paste::KeyError;
use crate::paste::testing::{Board, FakeKey};

const COST: Cost = Cost::Unknown;
const PASTED: Overlay = Overlay::Pasted {
    cost: COST,
    today: None,
};
const COPIED: Overlay = Overlay::Copied {
    cost: COST,
    today: None,
};

/// A session with everything real except the keyboard, the other app and the
/// provider.
struct Rig {
    session: Session,
    start: Instant,
    board: Board,
    key: FakeKey,
    escape: EscapeBlock,
    sent: Arc<AtomicU32>,
    opened: Arc<Mutex<Vec<Permission>>>,
}

struct Setup {
    field: FieldStatus,
    key: Option<KeyError>,
    /// How many times the provider fails before it answers.
    failures: u32,
    restore_delay: Duration,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            field: FieldStatus::Active,
            key: None,
            failures: 0,
            restore_delay: Duration::ZERO,
        }
    }
}

impl Rig {
    fn new(setup: Setup) -> Self {
        let board = Board::new();
        board.put(&[&[("public.utf8-plain-text", b"mine")]]);
        let key = FakeKey::reading(&board, setup.key);
        let escape = EscapeBlock::default();
        let sent = Arc::new(AtomicU32::new(0));
        let opened = Arc::new(Mutex::new(Vec::new()));
        let ports = Ports {
            field: Box::new(move || setup.field),
            paster: Paster::new(board.open(), Box::new(key.clone()), setup.restore_delay),
            escape: escape.clone(),
            transcribe: Box::new({
                let sent = Arc::clone(&sent);
                move |reply| {
                    let earlier = sent.fetch_add(1, Ordering::SeqCst);
                    reply.event(if earlier < setup.failures {
                        Event::TranscriptionFailed(FailureKind::Offline)
                    } else {
                        Event::Transcribed {
                            text: "dictated".into(),
                            cost: COST,
                        }
                    });
                }
            }),
            open_settings: Box::new({
                let opened = Arc::clone(&opened);
                move |permission| opened.lock().unwrap().push(permission)
            }),
        };
        let (inbox, messages) = Inbox::new();
        Self {
            session: spawn(ports, inbox, messages, None),
            start: Instant::now(),
            board,
            key,
            escape,
            sent,
            opened,
        }
    }

    /// Times are ahead of the clock, so a slow machine changes nothing.
    fn keys(&self, keys: &[(u64, KeyInput)]) {
        for (ms, key) in keys {
            let at = self.start + Duration::from_millis(*ms);
            self.session.commands.0.event_at(at, Event::Key(*key));
        }
    }

    fn hold(&self) {
        self.keys(&[(0, KeyInput::ShortcutDown), (1_000, KeyInput::ShortcutUp)]);
    }

    /// Follows the window until it shows what we want.
    fn until(&mut self, wanted: impl Fn(&Overlay) -> bool) -> Vec<Overlay> {
        let mut seen = Vec::new();
        while !seen.last().is_some_and(&wanted) {
            seen.push(block_on(self.session.overlays.next()).expect("the session ended"));
        }
        seen
    }

    /// Ends the session and returns what is left in the clipboard.
    fn end(self) -> Option<String> {
        drop(self.session);
        self.board.text()
    }
}

#[test]
fn a_hold_pastes_the_text_and_gives_the_clipboard_back() {
    let mut rig = Rig::new(Setup::default());
    rig.hold();
    let seen = rig.until(|o| *o == PASTED);
    assert!(matches!(seen[0], Overlay::Listening { .. }));
    assert!(matches!(seen[seen.len() - 2], Overlay::Transcribing { .. }));
    assert_eq!(rig.key.seen(), [Some("dictated".into())]);
    assert_eq!(rig.end().as_deref(), Some("mine"));
}

#[test]
fn without_a_field_the_text_stays_in_the_clipboard_and_no_key_is_pressed() {
    let mut rig = Rig::new(Setup {
        field: FieldStatus::Inactive,
        ..Setup::default()
    });
    rig.hold();
    rig.until(|o| *o == COPIED);
    assert!(rig.key.seen().is_empty());
    assert_eq!(rig.end().as_deref(), Some("dictated"));
}

#[test]
fn an_uncertain_field_gets_the_paste_and_the_text_stays() {
    let mut rig = Rig::new(Setup {
        field: FieldStatus::Uncertain,
        ..Setup::default()
    });
    rig.hold();
    rig.until(|o| *o == COPIED);
    assert_eq!(rig.key.seen(), [Some("dictated".into())]);
    assert_eq!(rig.end().as_deref(), Some("dictated"));
}

#[test]
fn a_refused_key_opens_the_settings_and_keeps_the_text() {
    let mut rig = Rig::new(Setup {
        key: Some(KeyError::PermissionDenied),
        ..Setup::default()
    });
    rig.hold();
    rig.until(|o| *o == COPIED);
    assert_eq!(*rig.opened.lock().unwrap(), [Permission::Accessibility]);
    assert_eq!(rig.end().as_deref(), Some("dictated"));
}

#[test]
fn the_end_of_the_app_waits_for_the_clipboard() {
    let mut rig = Rig::new(Setup {
        restore_delay: Duration::from_millis(200),
        ..Setup::default()
    });
    rig.hold();
    rig.until(|o| *o == PASTED);
    assert_eq!(rig.end().as_deref(), Some("mine"));
}

#[test]
fn escape_is_released_when_the_app_ends_while_listening() {
    let mut rig = Rig::new(Setup::default());
    rig.keys(&[
        (0, KeyInput::ShortcutDown),
        (80, KeyInput::ShortcutUp),
        (200, KeyInput::ShortcutDown),
        (280, KeyInput::ShortcutUp),
    ]);
    rig.until(|o| {
        matches!(
            o,
            Overlay::Listening {
                mode: crate::core::overlay::ListenMode::HandsFree,
                ..
            }
        )
    });
    let escape = rig.escape.clone();
    assert!(escape.blocks(Modifiers::empty()));
    rig.end();
    assert!(!escape.blocks(Modifiers::empty()));
}

#[test]
fn a_double_click_on_try_again_sends_the_audio_once_more_only() {
    let mut rig = Rig::new(Setup {
        failures: 1,
        ..Setup::default()
    });
    rig.hold();
    rig.until(|o| matches!(o, Overlay::Failed { .. }));
    assert_eq!(rig.sent.load(Ordering::SeqCst), 1);
    rig.session.commands.send(Command::TryAgain);
    rig.session.commands.send(Command::TryAgain);
    rig.until(|o| *o == PASTED);
    let sent = Arc::clone(&rig.sent);
    rig.end();
    assert_eq!(sent.load(Ordering::SeqCst), 2);
}
