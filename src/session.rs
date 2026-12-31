//! Runs one dictation after another, away from the UI thread.
//!
//! One thread owns the state machine and carries out what it asks for. The
//! work that can block goes to threads of its own: listening to the keyboard,
//! asking other apps about their fields, and pasting.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use futures::FutureExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender};
use futures::future::BoxFuture;
use handy_keys::Modifiers;
use objc2::rc::autoreleasepool;

use crate::core::cost::Cost;
pub use crate::core::machine::KeyProblem;
use crate::core::machine::{CheckId, Delivery, Effect, Event, Machine, Permission};
use crate::core::overlay::{FieldStatus, Overlay};
use crate::focus;
use crate::hotkey::{self, EscapeBlock, Listening, OwnKeys};
use crate::paste::{Clipboard, CommandV, Paster};
use crate::providers::elevenlabs::ElevenLabs;
use crate::providers::{ApiKey, KeyCheck, KeyStore, KeyStoreError, SavedKey};
use crate::storage::{Keychain, Keys};

/// What the user can ask from the floating window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Go on from the last failure: send its audio again or, when the text is
    /// already here, only deliver it.
    TryAgain,
    /// Close the message on screen. After a failure this erases what it kept.
    /// A shortcut that does not work stays on screen.
    Dismiss,
    /// Open the page of the system settings with the permission that the
    /// shortcut waits for.
    OpenAccessibilitySettings,
    /// Open the settings of the app, from the message that says the shortcut
    /// works or from a failure of the API key. The answer comes in
    /// [`Session::settings`].
    OpenSettings,
    /// Say again whether the shortcut works, for a user who opened the app while
    /// it was running. It never disturbs a dictation or a failure.
    ShowStatus,
    /// The pointer entered or left the floating window, whatever it shows.
    PointerOver(bool),
}

/// How a session behaves.
#[derive(Debug, Clone)]
pub struct Options {
    /// Text that stands in for a transcription until the microphone and the
    /// provider are in place.
    pub text: String,
    /// The keys that make the shortcut.
    pub shortcut: Modifiers,
    /// How long the app in front has to read the clipboard before the previous
    /// content comes back.
    pub restore_delay: Duration,
    /// Refuse to listen while no API key is saved. Off for as long as
    /// [`Options::text`] stands in for the provider, which needs no key.
    pub require_key: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            text: "Hello from Talkmeter.".into(),
            shortcut: Modifiers::CMD | Modifiers::OPT,
            restore_delay: Duration::from_millis(500),
            require_key: false,
        }
    }
}

/// A running session.
pub struct Session {
    /// What the floating window shows. It starts hidden.
    pub overlays: UnboundedReceiver<Overlay>,
    /// Each message is a request to open the settings of the app. It brings the
    /// [`KeyProblem`] that stopped a dictation, or `None` when the user only
    /// wants to see them.
    pub settings: UnboundedReceiver<Option<KeyProblem>>,
    /// Saving or removing the key here also reaches the session.
    pub keys: Arc<dyn KeyStore>,
    pub commands: Commands,
    /// Keep it for as long as the app runs.
    pub guard: Guard,
}

/// Sends commands to the session, from any thread.
#[derive(Debug, Clone)]
pub struct Commands(Inbox);

impl Commands {
    pub fn send(&self, command: Command) {
        self.0.event(match command {
            Command::TryAgain => Event::TryAgain,
            Command::Dismiss => Event::Dismiss,
            Command::OpenAccessibilitySettings => Event::OpenAccessibilitySettings,
            Command::OpenSettings => Event::OpenSettings,
            Command::ShowStatus => Event::ShowStatus,
            Command::PointerOver(over) => Event::PointerOver(over),
        });
    }
}

/// Ends the session when dropped.
///
/// It waits for the clipboard to get its content back, which takes at most
/// [`Options::restore_delay`].
#[derive(Debug)]
pub struct Guard {
    inbox: Inbox,
    thread: Option<JoinHandle<()>>,
    _listening: Option<Listening>,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // It only fails when the thread is already gone.
        let _ = self.inbox.0.send(Message::Stop);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("the session thread had panicked");
        }
    }
}

/// Starts a session and returns at once.
///
/// It never fails. While the shortcut does not work the floating window says
/// why, and it starts to work by itself as soon as it can.
pub fn start(options: Options) -> Session {
    let own_keys = OwnKeys::default();
    let escape = EscapeBlock::default();
    let (inbox, messages) = Inbox::new();
    let sink = inbox.clone();
    let listening = hotkey::listen(
        options.shortcut,
        own_keys.clone(),
        escape.clone(),
        move |at, event| sink.event_at(at, event),
    );
    let keys = Keys::new(
        Arc::new(Keychain::default()),
        Arc::new(|key| async move { ElevenLabs::new(key).check_key().await }.boxed()),
    );
    let keys: Arc<dyn KeyStore> = if options.require_key {
        WatchedKeys::start(Arc::new(keys), inbox.clone())
    } else {
        Arc::new(keys)
    };
    let text = options.text;
    let ports = Ports {
        field: Box::new(focus::field_status),
        paster: Paster::new(
            Clipboard::General,
            Box::new(CommandV::new(own_keys)),
            options.restore_delay,
        ),
        escape,
        transcribe: Box::new(move |reply| {
            reply.event(Event::Transcribed {
                text: text.clone(),
                cost: Cost::Unknown,
            });
        }),
        open_settings: Box::new(open_settings),
    };
    spawn(ports, keys, inbox, messages, Some(listening))
}

#[derive(Debug)]
enum Message {
    Event(Instant, Event),
    Stop,
}

/// Where every thread leaves what happened.
#[derive(Debug, Clone)]
struct Inbox(Sender<Message>);

impl Inbox {
    fn new() -> (Self, Receiver<Message>) {
        let (sender, messages) = mpsc::channel();
        (Self(sender), messages)
    }

    fn event(&self, event: Event) {
        self.event_at(Instant::now(), event);
    }

    fn event_at(&self, at: Instant, event: Event) {
        // After the end of the session nobody is interested.
        let _ = self.0.send(Message::Event(at, event));
    }
}

/// Everything outside the state machine, replaceable in tests.
struct Ports {
    field: Box<dyn FnMut() -> FieldStatus + Send>,
    paster: Paster,
    escape: EscapeBlock,
    /// Sends the audio. The answer goes to the inbox, now or later.
    transcribe: Box<dyn FnMut(Inbox) + Send>,
    open_settings: Box<dyn FnMut(Permission) + Send>,
}

/// Tells the state machine whether there is an API key.
struct WatchedKeys {
    keys: Arc<dyn KeyStore>,
    inbox: Inbox,
    /// Held from the change to its report, so that reports keep the order of
    /// the changes.
    order: Mutex<()>,
}

impl WatchedKeys {
    /// Looks for a saved key on another thread, because the keychain may stop
    /// to ask the user.
    fn start(keys: Arc<dyn KeyStore>, inbox: Inbox) -> Arc<Self> {
        let watched = Arc::new(Self {
            keys,
            inbox,
            order: Mutex::new(()),
        });
        let first = Arc::clone(&watched);
        thread::spawn(move || {
            // When the keychain fails nobody knows whether there is a key, so
            // the request itself will find out.
            let _ = first.saved();
        });
        watched
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        // There is nothing inside that a panic could have broken.
        self.order.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn report(&self, saved: bool) {
        self.inbox.event(Event::ApiKey { saved });
    }
}

impl KeyStore for WatchedKeys {
    fn saved(&self) -> Result<Option<SavedKey>, KeyStoreError> {
        let _order = self.lock();
        let saved = self.keys.saved()?;
        // The key may have changed outside the app.
        self.report(saved.is_some());
        Ok(saved)
    }

    fn save(&self, key: ApiKey) -> Result<SavedKey, KeyStoreError> {
        let _order = self.lock();
        let saved = self.keys.save(key)?;
        self.report(true);
        self.inbox.event(Event::ApiKeyMayWork);
        Ok(saved)
    }

    fn remove(&self) -> Result<(), KeyStoreError> {
        let _order = self.lock();
        self.keys.remove()?;
        self.report(false);
        Ok(())
    }

    fn check(&self, key: Option<ApiKey>) -> BoxFuture<'static, KeyCheck> {
        if key.is_some() {
            // It is not saved, so no dictation would use it.
            return self.keys.check(key);
        }
        let inbox = self.inbox.clone();
        self.keys
            .check(None)
            .inspect(move |check| {
                if matches!(
                    check,
                    KeyCheck::Valid { .. } | KeyCheck::ValidWithoutBalance
                ) {
                    inbox.event(Event::ApiKeyMayWork);
                }
            })
            .boxed()
    }
}

enum PasteJob {
    Paste {
        text: String,
        keep_in_clipboard: bool,
    },
    Copy {
        text: String,
    },
}

fn spawn(
    ports: Ports,
    keys: Arc<dyn KeyStore>,
    inbox: Inbox,
    messages: Receiver<Message>,
    listening: Option<Listening>,
) -> Session {
    let (sender, overlays) = futures::channel::mpsc::unbounded();
    let (requests, settings) = futures::channel::mpsc::unbounded();
    let own = inbox.clone();
    let thread = thread::spawn(move || run(ports, &own, &messages, &sender, &requests));
    Session {
        overlays,
        settings,
        keys,
        commands: Commands(inbox.clone()),
        guard: Guard {
            inbox,
            thread: Some(thread),
            _listening: listening,
        },
    }
}

fn run(
    ports: Ports,
    inbox: &Inbox,
    messages: &Receiver<Message>,
    overlays: &UnboundedSender<Overlay>,
    settings: &UnboundedSender<Option<KeyProblem>>,
) {
    let Ports {
        field,
        paster,
        escape,
        mut transcribe,
        mut open_settings,
    } = ports;
    let checks = spawn_field_checks(field, inbox.clone());
    let (jobs, paste_thread) = spawn_pastes(paster, inbox.clone());

    let mut machine = Machine::new();
    loop {
        let message = match machine.next_deadline() {
            None => messages.recv().map_err(RecvTimeoutError::from),
            Some(at) => messages.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        let effects = match message {
            Ok(Message::Event(at, event)) => machine.handle(at, event),
            Err(RecvTimeoutError::Timeout) => machine.tick(Instant::now()),
            Ok(Message::Stop) | Err(RecvTimeoutError::Disconnected) => break,
        };
        for effect in effects {
            match effect {
                // The window may already be gone while the app closes.
                Effect::Show(overlay) => drop(overlays.unbounded_send(overlay)),
                Effect::CheckField(check) => drop(checks.send(check)),
                Effect::Paste {
                    text,
                    keep_in_clipboard,
                } => drop(jobs.send(PasteJob::Paste {
                    text,
                    keep_in_clipboard,
                })),
                Effect::Copy { text } => drop(jobs.send(PasteJob::Copy { text })),
                Effect::BlockEscape(on) => escape.set(on),
                Effect::Transcribe => transcribe(inbox.clone()),
                Effect::OpenSystemSettings(permission) => open_settings(permission),
                Effect::OpenSettings(problem) => drop(settings.unbounded_send(problem)),
                // There is no microphone yet, so there is no audio to manage.
                Effect::StartCapture
                | Effect::DiscardCapture
                | Effect::FinishCapture
                | Effect::DropClip => {}
            }
        }
    }

    escape.set(false);
    drop(jobs);
    if paste_thread.join().is_err() {
        log::error!("the paste thread had panicked");
    }
}

fn spawn_field_checks(
    mut field: Box<dyn FnMut() -> FieldStatus + Send>,
    inbox: Inbox,
) -> Sender<CheckId> {
    let (checks, asked) = mpsc::channel();
    thread::spawn(move || {
        while let Ok(mut check) = asked.recv() {
            // An app that is slow to answer must not make the current check
            // wait behind the ones that no longer matter.
            while let Ok(newer) = asked.try_recv() {
                check = newer;
            }
            let status = field();
            inbox.event(Event::FieldChecked { check, status });
        }
    });
    checks
}

fn spawn_pastes(paster: Paster, inbox: Inbox) -> (Sender<PasteJob>, JoinHandle<()>) {
    let (jobs, asked) = mpsc::channel();
    let thread = thread::spawn(move || {
        for job in asked {
            autoreleasepool(|_| {
                let pasted = matches!(job, PasteJob::Paste { .. });
                let (delivery, previous): (Delivery, _) = match job {
                    PasteJob::Paste {
                        text,
                        keep_in_clipboard,
                    } => paster.paste(&text, keep_in_clipboard),
                    PasteJob::Copy { text } => (paster.copy(&text), None),
                };
                log::info!("{}", outcome(pasted, delivery));
                inbox.event(Event::Delivered(delivery));
                if let Some(previous) = previous {
                    thread::sleep(paster.restore_delay);
                    paster.restore(previous);
                }
            });
        }
    });
    (jobs, thread)
}

/// How a delivery ended, for the log. Being fixed, it can never carry the text.
fn outcome(pasted: bool, delivery: Delivery) -> &'static str {
    match delivery {
        Delivery::Done if pasted => "delivery: pasted",
        Delivery::Done => "delivery: copied",
        Delivery::PermissionDenied => "delivery: only copied, the paste was not allowed",
        Delivery::KeyFailed => "delivery: only copied, the paste failed",
        Delivery::ClipboardFailed => "delivery: failed, the clipboard refused the text",
    }
}

/// Opens the page of the system settings where the permission is granted.
fn open_settings(permission: Permission) {
    let page = match permission {
        Permission::Microphone => "Privacy_Microphone",
        Permission::Accessibility => "Privacy_Accessibility",
    };
    let url = format!("x-apple.systempreferences:com.apple.preference.security?{page}");
    thread::spawn(move || {
        if let Err(error) = std::process::Command::new("open").arg(url).status() {
            log::error!("could not open the system settings: {error}");
        }
    });
}

#[cfg(test)]
mod tests;
