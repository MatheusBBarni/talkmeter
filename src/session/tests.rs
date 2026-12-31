use std::sync::atomic::{AtomicU32, Ordering};

use futures::StreamExt;
use futures::executor::block_on;

use super::*;
use crate::core::audio::AudioClip;
use crate::core::balance::Balance;
use crate::core::machine::{KeyInput, ShortcutStatus};
use crate::core::overlay::{FailureKind, Shortcut};
use crate::logs;
use crate::paste::KeyError;
use crate::paste::testing::{Board, FakeKey};
use crate::providers::elevenlabs::fake_server::{Reply, Server};
use crate::providers::{TranscribeOptions, Transcriber, on_own_thread};
use crate::storage::testing::FakeVault;

const COST: Cost = Cost::Unknown;
const PASTED: Overlay = Overlay::Pasted {
    cost: COST,
    today: None,
};
const COPIED: Overlay = Overlay::Copied {
    cost: COST,
    today: None,
};

fn fake_keys(vault: &FakeVault) -> Keys {
    let check = Arc::new(|_: ApiKey| async { KeyCheck::ValidWithoutBalance }.boxed());
    Keys::new(Arc::new(vault.clone()), check)
}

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
    failure: FailureKind,
    restore_delay: Duration,
    /// Address of a fake provider, to send a recording to it for real.
    server: Option<String>,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            field: FieldStatus::Active,
            key: None,
            failures: 0,
            failure: FailureKind::Offline,
            restore_delay: Duration::ZERO,
            server: None,
        }
    }
}

fn through_the_provider(address: String, sent: Arc<AtomicU32>) -> Box<dyn FnMut(Inbox) + Send> {
    let key = ApiKey::new("fake-key-not-real-1234").unwrap();
    let provider = Arc::new(ElevenLabs::at(address, key, Duration::from_secs(20)));
    Box::new(move |reply| {
        sent.fetch_add(1, Ordering::SeqCst);
        let provider = Arc::clone(&provider);
        let answer = on_own_thread(move || async move {
            let speech = AudioClip::new(vec![0; 16_000]);
            let options = TranscribeOptions::default();
            provider.transcribe(&speech, &options).await
        });
        thread::spawn(move || {
            reply.event(block_on(answer).expect("the request ran").into());
        });
    })
}

/// What the provider answers, with a cost of 3 credits.
fn answer(text: &str) -> Server {
    let body = serde_json::json!({ "text": text }).to_string();
    Server::start(Reply::json(200, body).with("character-cost", "3"))
}

/// The next message of the session. A test that waits for one that never comes
/// fails instead of hanging.
#[track_caller]
fn soon<T>(messages: &mut UnboundedReceiver<T>) -> T {
    let limit = Instant::now() + Duration::from_secs(20);
    while Instant::now() < limit {
        if let Some(message) = messages.next().now_or_never() {
            return message.expect("the session ended");
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("the session said nothing for 20 seconds");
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
            transcribe: match setup.server {
                Some(address) => through_the_provider(address, Arc::clone(&sent)),
                None => Box::new({
                    let sent = Arc::clone(&sent);
                    move |reply| {
                        let earlier = sent.fetch_add(1, Ordering::SeqCst);
                        reply.event(if earlier < setup.failures {
                            Event::TranscriptionFailed(setup.failure)
                        } else {
                            Event::Transcribed {
                                text: "dictated".into(),
                                cost: COST,
                            }
                        });
                    }
                }),
            },
            open_settings: Box::new({
                let opened = Arc::clone(&opened);
                move |permission| opened.lock().unwrap().push(permission)
            }),
        };
        let (inbox, messages) = Inbox::new();
        Self {
            session: spawn(
                ports,
                Arc::new(fake_keys(&FakeVault::default())),
                inbox,
                messages,
                None,
            ),
            start: Instant::now(),
            board,
            key,
            escape,
            sent,
            opened,
        }
    }

    /// Refuses to listen without a key, and waits until the session knows that
    /// there is none.
    fn watch_keys(&mut self) {
        let inbox = self.session.commands.0.clone();
        let keys = WatchedKeys::start(Arc::new(fake_keys(&FakeVault::default())), inbox);
        while Arc::strong_count(&keys) > 1 {
            thread::yield_now();
        }
        self.session.keys = keys;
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
            seen.push(soon(&mut self.session.overlays));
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

#[test]
fn without_a_key_nothing_is_sent_until_one_is_saved() {
    let mut rig = Rig::new(Setup::default());
    rig.watch_keys();
    rig.hold();
    assert_eq!(soon(&mut rig.session.settings), Some(KeyProblem::Missing));
    assert_eq!(rig.sent.load(Ordering::SeqCst), 0);

    let key = ApiKey::new("fake-key-not-real-1234").unwrap();
    rig.session.keys.save(key).unwrap();
    rig.keys(&[
        (3_000, KeyInput::ShortcutDown),
        (4_000, KeyInput::ShortcutUp),
    ]);
    rig.until(|o| *o == PASTED);
    assert_eq!(rig.sent.load(Ordering::SeqCst), 1);

    rig.session.keys.remove().unwrap();
    rig.keys(&[
        (8_000, KeyInput::ShortcutDown),
        (9_000, KeyInput::ShortcutUp),
    ]);
    assert_eq!(soon(&mut rig.session.settings), Some(KeyProblem::Missing));
    assert_eq!(rig.sent.load(Ordering::SeqCst), 1);
}

#[test]
fn a_change_the_keychain_refused_is_not_reported() {
    let (inbox, messages) = Inbox::new();
    let vault = FakeVault::default();
    vault.fail();
    let keys = WatchedKeys::start(Arc::new(fake_keys(&vault)), inbox);
    let key = ApiKey::new("fake-key-not-real-1234").unwrap();
    assert_eq!(keys.save(key), Err(KeyStoreError));
    assert_eq!(keys.remove(), Err(KeyStoreError));
    // The channel closes when the first look and the store are gone.
    drop(keys);
    assert_eq!(messages.iter().count(), 0);
}

#[test]
fn the_text_of_the_provider_reaches_the_field_with_its_cost() {
    let server = answer("Hello world!");
    let mut rig = Rig::new(Setup {
        server: Some(server.address.clone()),
        ..Setup::default()
    });
    rig.hold();
    rig.until(|o| {
        *o == Overlay::Pasted {
            cost: Cost::Exact(3.0),
            today: None,
        }
    });
    assert_eq!(rig.key.seen(), [Some("Hello world!".into())]);
}

#[test]
fn an_empty_answer_shows_its_cost_and_touches_neither_the_field_nor_the_clipboard() {
    for text in ["", " ", " \n\t "] {
        for field in [
            FieldStatus::Active,
            FieldStatus::Inactive,
            FieldStatus::Uncertain,
        ] {
            let server = answer(text);
            let mut rig = Rig::new(Setup {
                field,
                server: Some(server.address.clone()),
                ..Setup::default()
            });
            rig.hold();
            rig.until(|o| {
                *o == Overlay::NothingRecognized {
                    cost: Cost::Exact(3.0),
                }
            });
            assert_eq!(server.requests().len(), 1);
            // The end waits for every paste and copy still to come.
            let key = rig.key.clone();
            assert_eq!(rig.end().as_deref(), Some("mine"), "{text:?} {field:?}");
            assert!(key.seen().is_empty(), "{text:?} {field:?}");
        }
    }
}

const SHORTCUT: Shortcut = Shortcut {
    control: false,
    option: true,
    shift: false,
    command: true,
};

impl Rig {
    fn shortcut(&self, status: ShortcutStatus) {
        self.session.commands.0.event(Event::Shortcut(status));
    }
}

#[test]
fn the_button_opens_the_system_settings_while_the_permission_is_missing() {
    let mut rig = Rig::new(Setup::default());
    rig.shortcut(ShortcutStatus::NoPermission);
    rig.until(|o| *o == Overlay::NeedsAccessibility);
    rig.session
        .commands
        .send(Command::OpenAccessibilitySettings);
    rig.session.commands.send(Command::Dismiss);
    rig.shortcut(ShortcutStatus::Active(SHORTCUT));
    // The notice was never closed, or there would be a `Hidden` in between.
    assert_eq!(
        soon(&mut rig.session.overlays),
        Overlay::Ready { shortcut: SHORTCUT }
    );
    assert_eq!(*rig.opened.lock().unwrap(), [Permission::Accessibility]);
}

#[test]
fn opening_the_app_again_shows_the_status_and_its_button_opens_the_settings() {
    const READY: Overlay = Overlay::Ready { shortcut: SHORTCUT };
    let mut rig = Rig::new(Setup::default());
    rig.shortcut(ShortcutStatus::Active(SHORTCUT));
    rig.until(|o| *o == READY);
    rig.session.commands.send(Command::Dismiss);
    rig.until(|o| *o == Overlay::Hidden);

    rig.session.commands.send(Command::ShowStatus);
    rig.until(|o| *o == READY);
    rig.session.commands.send(Command::OpenSettings);
    assert_eq!(soon(&mut rig.session.settings), None);
    rig.until(|o| *o == Overlay::Hidden);
}

#[test]
fn the_log_says_how_each_delivery_ended_and_never_the_text() {
    logs::capture();
    let refused = Some(KeyError::PermissionDenied);
    let broken = Some(KeyError::Failed);
    for (field, key, line) in [
        (FieldStatus::Active, None, "delivery: pasted"),
        (FieldStatus::Uncertain, None, "delivery: pasted"),
        (FieldStatus::Inactive, None, "delivery: copied"),
        (
            FieldStatus::Active,
            refused,
            "delivery: only copied, the paste was not allowed",
        ),
        (
            FieldStatus::Active,
            broken,
            "delivery: only copied, the paste failed",
        ),
    ] {
        let mut rig = Rig::new(Setup {
            field,
            key,
            ..Setup::default()
        });
        rig.hold();
        rig.until(|o| *o == PASTED || *o == COPIED);
        rig.end();
        assert!(logs::captured().contains(line), "missing: {line}");
    }
    assert_eq!(
        outcome(true, Delivery::ClipboardFailed),
        "delivery: failed, the clipboard refused the text"
    );
    assert!(!logs::captured().contains("dictated"));
}

fn may_work(messages: &Receiver<Message>) -> usize {
    messages
        .try_iter()
        .filter(|m| matches!(m, Message::Event(_, Event::ApiKeyMayWork)))
        .count()
}

#[test]
fn only_a_new_key_or_a_test_that_passes_is_a_reason_to_try_again() {
    const BALANCE: Balance = Balance {
        used: 1,
        limit: 2,
        renews_at: None,
    };
    let typed = || ApiKey::new("fake-key-not-real-1234").unwrap();
    for (answer, passes) in [
        (KeyCheck::Valid { balance: BALANCE }, true),
        (KeyCheck::ValidWithoutBalance, true),
        (KeyCheck::Invalid, false),
        (KeyCheck::NetworkBlocked, false),
        (KeyCheck::RateLimited, false),
        (KeyCheck::Offline, false),
        (KeyCheck::ServiceDown, false),
        (KeyCheck::Unexpected, false),
    ] {
        let (inbox, messages) = Inbox::new();
        let check = Arc::new(move |_: ApiKey| async move { answer }.boxed());
        let store = Keys::new(Arc::new(FakeVault::default()), check);
        let keys = WatchedKeys::start(Arc::new(store), inbox);

        assert_eq!(block_on(keys.check(None)), KeyCheck::NoKey);
        assert_eq!(may_work(&messages), 0, "there is no key");
        keys.save(typed()).unwrap();
        assert_eq!(may_work(&messages), 1, "a new key");
        keys.saved().unwrap();
        assert_eq!(may_work(&messages), 0, "the settings only looked");
        assert_eq!(block_on(keys.check(Some(typed()))), answer);
        assert_eq!(may_work(&messages), 0, "this one is not saved");
        assert_eq!(block_on(keys.check(None)), answer);
        assert_eq!(may_work(&messages), usize::from(passes), "{answer:?}");
        keys.remove().unwrap();
        assert_eq!(may_work(&messages), 0, "removed");
    }
}

#[test]
fn a_rejected_key_waits_for_a_new_one_with_the_audio_in_memory() {
    let mut rig = Rig::new(Setup {
        failures: 1,
        failure: FailureKind::InvalidApiKey,
        ..Setup::default()
    });
    let failed = |can_try_again| Overlay::Failed {
        kind: FailureKind::InvalidApiKey,
        can_try_again,
    };
    let key = || ApiKey::new("fake-key-not-real-1234").unwrap();
    rig.watch_keys();
    rig.session.keys.save(key()).unwrap();
    rig.hold();
    rig.until(|o| *o == failed(false));
    assert_eq!(soon(&mut rig.session.settings), Some(KeyProblem::Rejected));

    // The window opens, looks at the saved key, and the user gives up on it.
    rig.session.keys.saved().unwrap();
    rig.session.commands.send(Command::TryAgain);
    rig.session.commands.send(Command::OpenSettings);
    assert_eq!(soon(&mut rig.session.settings), Some(KeyProblem::Rejected));
    assert_eq!(rig.sent.load(Ordering::SeqCst), 1);

    rig.session.keys.save(key()).unwrap();
    rig.until(|o| *o == failed(true));
    assert_eq!(rig.sent.load(Ordering::SeqCst), 1);
    rig.session.commands.send(Command::TryAgain);
    rig.until(|o| *o == PASTED);
    assert_eq!(rig.sent.load(Ordering::SeqCst), 2);
}
