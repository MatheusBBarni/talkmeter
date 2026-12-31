//! The life of one phrase, from the shortcut to the paste.
//!
//! [`Machine`] is pure: an [`Event`] and the time it happened go in, and a list
//! of [`Effect`]s comes out. It never reads a clock, so whoever drives it must
//! call [`Machine::tick`] when [`Machine::next_deadline`] arrives.

use std::time::{Duration, Instant};

use super::cost::Cost;
use super::overlay::{FailureKind, FieldStatus, ListenMode, Overlay, Shortcut};

/// A press shorter than this is a tap. A longer one is a hold.
pub const TAP_MAX: Duration = Duration::from_millis(300);
/// The second press of a double tap comes at most this long after the first
/// release.
pub const DOUBLE_TAP_GAP: Duration = Duration::from_millis(300);
/// A recording ends by itself after this long and goes to transcription.
pub const RECORDING_LIMIT: Duration = Duration::from_secs(10 * 60);
/// How long the result of a phrase stays on screen.
pub const RESULT_VISIBLE: Duration = Duration::from_secs(3);
/// How long the window says that the shortcut works. It has a button, so the time
/// only runs while the pointer is somewhere else.
pub const READY_VISIBLE: Duration = Duration::from_secs(10);
/// Interval between two updates of the time and the level while listening.
pub const LISTENING_REFRESH: Duration = Duration::from_millis(50);

/// What the keyboard did, already reduced to what matters here.
///
/// Which other key was pressed never gets this far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyInput {
    /// Every key of the shortcut is now down.
    ShortcutDown,
    /// One of the keys of the shortcut was released.
    ShortcutUp,
    /// `Esc` on its own, with no modifier.
    Escape,
    /// Any other key, including `Esc` together with the shortcut.
    Other,
}

/// Identifies one field check, so that a late answer is not mistaken for the
/// current one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckId(u64);

/// How putting the text in place ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivery {
    /// The effect did what it asked for.
    Done,
    /// The system refused the simulated key. The text is in the clipboard.
    PermissionDenied,
    /// The simulated key failed for another reason. The text is in the
    /// clipboard.
    KeyFailed,
    /// Not even the clipboard took the text.
    ClipboardFailed,
}

/// A system permission the app depends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Microphone,
    Accessibility,
}

/// Whether the shortcut works.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutStatus {
    Active(Shortcut),
    /// The Accessibility permission is missing, or was taken away.
    NoPermission,
    Failed,
}

/// Why a dictation cannot go on because of the API key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyProblem {
    /// None is saved, so nothing was recorded.
    Missing,
    /// The provider refused it. The audio is kept.
    Rejected,
    /// The provider accepted it, but not to transcribe. The audio is kept.
    CannotTranscribe,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Key(KeyInput),
    /// The shortcut started to work or stopped working.
    Shortcut(ShortcutStatus),
    /// Microphone level, from 0.0 to 1.0.
    Level(f32),
    FieldChecked {
        check: CheckId,
        status: FieldStatus,
    },
    MicrophoneDenied,
    Transcribed {
        text: String,
        cost: Cost,
    },
    TranscriptionFailed(FailureKind),
    Delivered(Delivery),
    /// The user asked to go on from where the last failure stopped.
    TryAgain,
    /// The user closed the message on screen.
    Dismiss,
    /// The user wants to grant the permission the shortcut waits for.
    OpenAccessibilitySettings,
    /// The user wants to see the settings of the app.
    OpenSettings,
    /// The user opened the app again and wants to know if it is working.
    ShowStatus,
    /// The pointer entered or left the floating window.
    PointerOver(bool),
    /// An API key was saved or removed. The machine starts out trusting that
    /// there is one.
    ApiKey {
        saved: bool,
    },
    /// There is a reason to try the API key again: a new one was saved, or the
    /// saved one passed a test.
    ApiKeyMayWork,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Show(Overlay),
    /// Start recording into a new capture.
    StartCapture,
    /// Stop recording and throw the capture away. Never touches the clip.
    DiscardCapture,
    /// Stop recording. The capture becomes the clip, replacing an older one.
    FinishCapture,
    /// Send the clip, once.
    Transcribe,
    /// Erase the clip from memory.
    DropClip,
    CheckField(CheckId),
    /// Paste the text in the field with the focus.
    Paste {
        text: String,
        /// Leave the text in the clipboard instead of restoring what was there.
        keep_in_clipboard: bool,
    },
    /// Only put the text in the clipboard.
    Copy {
        text: String,
    },
    /// Keep a lone `Esc` from reaching the app in front, or stop doing so.
    BlockEscape(bool),
    OpenSystemSettings(Permission),
    /// Take the user to the settings of the app. A [`KeyProblem`] is what
    /// stopped a dictation, and each one is sent once. `None` means that the
    /// user only wants to see them.
    OpenSettings(Option<KeyProblem>),
}

/// Where the fingers are during a recording.
#[derive(Debug, Clone, Copy)]
enum Gesture {
    /// First press. Its length tells a hold from a tap.
    FirstPress { since: Instant },
    /// One tap so far. Another one makes a double tap.
    AfterTap { released: Instant },
    /// Second press. Its length tells a double tap from a hold.
    SecondPress { since: Instant },
    /// Listening with no key down.
    HandsFree,
    /// A new press while hands-free. It only counts as "finish" on the
    /// release, because it may still become a combination of another app.
    HandsFreePress,
}

impl Gesture {
    fn mode(self) -> ListenMode {
        match self {
            Self::HandsFree | Self::HandsFreePress => ListenMode::HandsFree,
            Self::FirstPress { .. } | Self::AfterTap { .. } | Self::SecondPress { .. } => {
                ListenMode::Hold
            }
        }
    }
}

#[derive(Debug)]
struct Recording {
    started: Instant,
    gesture: Gesture,
    check: CheckId,
    field: FieldStatus,
    level: f32,
    /// The failure this recording interrupted. What it kept is still there, and
    /// the message comes back if this recording is discarded.
    interrupted: Option<Failure>,
}

/// A text already paid for, on its way to a field.
#[derive(Debug, Clone)]
struct Phrase {
    text: String,
    cost: Cost,
}

#[derive(Debug, Clone)]
struct Failure {
    kind: FailureKind,
    kept: Kept,
    can_try_again: bool,
}

impl Failure {
    /// What to say in the settings, when the way out is there.
    fn key_problem(&self) -> Option<KeyProblem> {
        match self.kind {
            _ if self.can_try_again => None,
            FailureKind::MissingPermission => Some(KeyProblem::CannotTranscribe),
            _ => Some(KeyProblem::Rejected),
        }
    }

    fn overlay(&self) -> Overlay {
        Overlay::Failed {
            kind: self.kind,
            can_try_again: self.can_try_again,
        }
    }
}

/// What a failure leaves to try again with.
#[derive(Debug, Clone)]
enum Kept {
    /// There is no text yet. The clip has to be sent again.
    Audio,
    /// Only the delivery failed. Sending the audio again would charge twice.
    Phrase(Phrase),
}

/// What happens between the end of the recording and the result.
#[derive(Debug)]
enum Step {
    Transcribing,
    Checking {
        check: CheckId,
        phrase: Phrase,
    },
    Delivering {
        phrase: Phrase,
        /// The text reached a field for sure, so there is nothing left to do.
        certain: bool,
    },
}

#[derive(Debug, Default)]
enum Phase {
    #[default]
    Idle,
    Recording(Recording),
    /// The shortcut is in use, but there is no API key and so no recording.
    ///
    /// The gesture is still followed, because `Command + Option` may turn out
    /// to be a combination of another app, and that must not open a window. For
    /// the same reason a hold only counts on the release.
    NoKey {
        gesture: Gesture,
        interrupted: Option<Failure>,
    },
    Busy {
        step: Step,
        shortcut_ignored: bool,
    },
    Result {
        overlay: Overlay,
        until: Instant,
    },
    /// Saying that the shortcut works.
    Ready {
        shortcut: Shortcut,
        since: Instant,
    },
    Failed(Failure),
}

/// The first moment that is too late for a second tap. A press at the very end
/// of the gap still counts.
fn gap_after(released: Instant) -> Instant {
    released + DOUBLE_TAP_GAP + Duration::from_nanos(1)
}

/// The state machine.
#[derive(Debug, Default)]
pub struct Machine {
    phase: Phase,
    checks: u64,
    key_missing: bool,
    /// The API key may have changed since the audio was sent, so its answer says
    /// nothing about the key that is saved now.
    key_changed_meanwhile: bool,
    /// `None` until the first answer. A problem is shown whenever there is
    /// nothing else to show.
    shortcut: Option<ShortcutStatus>,
    /// Always `false` while there is no window.
    pointer_over: bool,
    /// The last overlay sent and when. `None` stands for `Hidden`.
    shown: Option<(Overlay, Instant)>,
}

impl Machine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Applies an event that happened at `now`.
    pub fn handle(&mut self, now: Instant, event: Event) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.expire(now, &mut effects);
        self.apply(now, event, &mut effects);
        self.refresh(now, &mut effects);
        effects
    }

    /// Applies what depends only on the time.
    pub fn tick(&mut self, now: Instant) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.expire(now, &mut effects);
        self.refresh(now, &mut effects);
        effects
    }

    /// When [`Machine::tick`] has to be called next. `None` means that nothing
    /// is waiting and the app can sleep.
    pub fn next_deadline(&self) -> Option<Instant> {
        match &self.phase {
            Phase::Idle | Phase::Busy { .. } | Phase::Failed(_) => None,
            Phase::NoKey { gesture, .. } => match gesture {
                Gesture::AfterTap { released } => Some(gap_after(*released)),
                _ => None,
            },
            Phase::Result { until, .. } => Some(*until),
            Phase::Ready { since, .. } => (!self.pointer_over).then_some(*since + READY_VISIBLE),
            Phase::Recording(recording) => {
                let limit = recording.started + RECORDING_LIMIT;
                let refresh = self.shown.as_ref().map(|(_, at)| *at + LISTENING_REFRESH);
                let gap = match recording.gesture {
                    Gesture::AfterTap { released } => Some(gap_after(released)),
                    _ => None,
                };
                [Some(limit), refresh, gap].into_iter().flatten().min()
            }
        }
    }

    fn expire(&mut self, now: Instant, effects: &mut Vec<Effect>) {
        match &self.phase {
            Phase::Recording(recording) => {
                let lone_tap = matches!(
                    recording.gesture,
                    Gesture::AfterTap { released } if now > released + DOUBLE_TAP_GAP
                );
                if lone_tap {
                    self.discard(effects);
                } else if now >= recording.started + RECORDING_LIMIT {
                    self.finish(effects);
                }
            }
            Phase::NoKey {
                gesture: Gesture::AfterTap { released },
                ..
            } if now > *released + DOUBLE_TAP_GAP => self.forget_gesture(),
            Phase::Result { until, .. } if now >= *until => self.phase = Phase::Idle,
            Phase::Ready { since, .. } if !self.pointer_over && now >= *since + READY_VISIBLE => {
                self.phase = Phase::Idle;
            }
            _ => {}
        }
    }

    fn apply(&mut self, now: Instant, event: Event, effects: &mut Vec<Effect>) {
        match event {
            Event::Key(key) => self.key(now, key, effects),
            Event::Shortcut(status) => self.shortcut(now, status, effects),
            Event::Level(level) => {
                if let Phase::Recording(recording) = &mut self.phase {
                    recording.level = level;
                }
            }
            Event::FieldChecked { check, status } => self.field_checked(check, status, effects),
            Event::MicrophoneDenied => {
                if matches!(self.phase, Phase::Recording(_)) {
                    self.discard(effects);
                    effects.push(Effect::OpenSystemSettings(Permission::Microphone));
                }
            }
            Event::Transcribed { text, cost } => self.transcribed(now, text, cost, effects),
            Event::TranscriptionFailed(kind) => {
                if self.is_transcribing() {
                    let about_the_key = matches!(
                        kind,
                        FailureKind::InvalidApiKey | FailureKind::MissingPermission
                    );
                    let can_try_again = !about_the_key || self.key_changed_meanwhile;
                    if kind == FailureKind::InvalidApiKey && !can_try_again {
                        effects.push(self.key_settings(KeyProblem::Rejected));
                    }
                    self.phase = Phase::Failed(Failure {
                        kind,
                        kept: Kept::Audio,
                        can_try_again,
                    });
                }
            }
            Event::Delivered(delivery) => self.delivered(now, delivery, effects),
            Event::TryAgain => {
                if let Phase::Failed(failure) = &self.phase
                    && failure.can_try_again
                {
                    match failure.kept.clone() {
                        Kept::Audio if self.key_missing => {
                            effects.push(Effect::OpenSettings(Some(KeyProblem::Missing)));
                        }
                        Kept::Audio => self.transcribe(effects),
                        Kept::Phrase(phrase) => self.deliver(phrase, effects),
                    }
                }
            }
            Event::Dismiss => match &self.phase {
                Phase::Failed(failure) => {
                    if matches!(failure.kept, Kept::Audio) {
                        effects.push(Effect::DropClip);
                    }
                    self.phase = Phase::Idle;
                }
                Phase::Result { .. } | Phase::Ready { .. } => self.phase = Phase::Idle,
                Phase::Idle | Phase::Recording(_) | Phase::NoKey { .. } | Phase::Busy { .. } => {}
            },
            Event::OpenAccessibilitySettings => {
                if matches!(self.phase, Phase::Idle)
                    && self.shortcut == Some(ShortcutStatus::NoPermission)
                {
                    effects.push(Effect::OpenSystemSettings(Permission::Accessibility));
                }
            }
            Event::OpenSettings => {
                if matches!(self.phase, Phase::Ready { .. }) {
                    effects.push(Effect::OpenSettings(None));
                    self.phase = Phase::Idle;
                } else if let Phase::Failed(failure) = &self.phase
                    && let Some(problem) = failure.key_problem()
                {
                    effects.push(self.key_settings(problem));
                }
            }
            Event::ShowStatus => self.show_status(now),
            Event::PointerOver(over) => self.pointer_over(now, over),
            Event::ApiKeyMayWork => {
                self.key_changed_meanwhile = true;
                // Only the button changes. Sending again is up to the user.
                if let Phase::Failed(failure)
                | Phase::Recording(Recording {
                    interrupted: Some(failure),
                    ..
                })
                | Phase::NoKey {
                    interrupted: Some(failure),
                    ..
                } = &mut self.phase
                {
                    failure.can_try_again = true;
                }
            }
            Event::ApiKey { saved } => {
                self.key_missing = !saved;
                if matches!(self.phase, Phase::NoKey { .. }) {
                    self.forget_gesture();
                }
            }
        }
    }

    /// The settings, about this problem of the key. A key that was removed since
    /// has only one: there is none.
    fn key_settings(&self, problem: KeyProblem) -> Effect {
        Effect::OpenSettings(Some(if self.key_missing {
            KeyProblem::Missing
        } else {
            problem
        }))
    }

    fn shortcut(&mut self, now: Instant, status: ShortcutStatus, effects: &mut Vec<Effect>) {
        self.shortcut = Some(status);
        if let ShortcutStatus::Active(_) = status {
            self.show_status(now);
            return;
        }
        match &self.phase {
            // The release that ends it would never arrive, and the microphone
            // would stay on until the limit.
            Phase::Recording(_) => self.discard(effects),
            Phase::NoKey { .. } => self.forget_gesture(),
            Phase::Ready { .. } => self.phase = Phase::Idle,
            Phase::Idle | Phase::Busy { .. } | Phase::Result { .. } | Phase::Failed(_) => {}
        }
    }

    /// Says that the shortcut works, unless there is something else to see. A
    /// shortcut that does not work is on screen already.
    fn show_status(&mut self, now: Instant) {
        if let Some(ShortcutStatus::Active(shortcut)) = self.shortcut
            && matches!(self.phase, Phase::Idle | Phase::Ready { .. })
        {
            self.phase = Phase::Ready {
                shortcut,
                since: now,
            };
        }
    }

    fn pointer_over(&mut self, now: Instant, over: bool) {
        if let Phase::Ready { since, .. } = &mut self.phase
            && self.pointer_over
        {
            *since = now;
        }
        self.pointer_over = over;
    }

    fn key(&mut self, now: Instant, key: KeyInput, effects: &mut Vec<Effect>) {
        let recording = match &mut self.phase {
            Phase::Recording(recording) => recording,
            Phase::NoKey { .. } => {
                self.key_without_api_key(now, key, effects);
                return;
            }
            Phase::Busy {
                shortcut_ignored, ..
            } => {
                *shortcut_ignored |= key == KeyInput::ShortcutDown;
                return;
            }
            Phase::Idle | Phase::Result { .. } | Phase::Ready { .. } | Phase::Failed(_) => {
                if key == KeyInput::ShortcutDown {
                    self.start(now, effects);
                }
                return;
            }
        };

        let is_tap = |since: Instant| now.saturating_duration_since(since) < TAP_MAX;
        match (key, recording.gesture) {
            (KeyInput::ShortcutDown, Gesture::AfterTap { .. }) => {
                recording.gesture = Gesture::SecondPress { since: now };
            }
            (KeyInput::ShortcutDown, Gesture::HandsFree) => {
                recording.gesture = Gesture::HandsFreePress;
            }
            (KeyInput::ShortcutDown, _) => {}

            (KeyInput::ShortcutUp, Gesture::FirstPress { since }) if is_tap(since) => {
                recording.gesture = Gesture::AfterTap { released: now };
            }
            (KeyInput::ShortcutUp, Gesture::SecondPress { since }) if is_tap(since) => {
                recording.gesture = Gesture::HandsFree;
                effects.push(Effect::BlockEscape(true));
            }
            (
                KeyInput::ShortcutUp,
                Gesture::FirstPress { .. } | Gesture::SecondPress { .. } | Gesture::HandsFreePress,
            ) => self.finish(effects),
            (KeyInput::ShortcutUp, Gesture::AfterTap { .. } | Gesture::HandsFree) => {}

            // The user is typing somewhere while speaking.
            (KeyInput::Other, Gesture::HandsFree) => {}
            (KeyInput::Other | KeyInput::Escape, _) => self.discard(effects),
        }
    }

    fn start(&mut self, now: Instant, effects: &mut Vec<Effect>) {
        let interrupted = match std::mem::take(&mut self.phase) {
            Phase::Failed(failure) => Some(failure),
            _ => None,
        };
        if self.key_missing {
            self.phase = Phase::NoKey {
                gesture: Gesture::FirstPress { since: now },
                interrupted,
            };
            return;
        }
        effects.push(Effect::StartCapture);
        let check = self.check_field(effects);
        self.phase = Phase::Recording(Recording {
            started: now,
            gesture: Gesture::FirstPress { since: now },
            check,
            field: FieldStatus::Uncertain,
            level: 0.0,
            interrupted,
        });
    }

    /// The same gestures as a recording, but all they do is ask for the key.
    fn key_without_api_key(&mut self, now: Instant, key: KeyInput, effects: &mut Vec<Effect>) {
        let Phase::NoKey { gesture, .. } = &mut self.phase else {
            return;
        };
        match (key, *gesture) {
            (KeyInput::ShortcutDown, Gesture::AfterTap { .. }) => {
                *gesture = Gesture::SecondPress { since: now };
            }
            (KeyInput::ShortcutUp, Gesture::FirstPress { since })
                if now.saturating_duration_since(since) < TAP_MAX =>
            {
                *gesture = Gesture::AfterTap { released: now };
            }
            (KeyInput::ShortcutUp, Gesture::FirstPress { .. } | Gesture::SecondPress { .. }) => {
                effects.push(Effect::OpenSettings(Some(KeyProblem::Missing)));
                self.forget_gesture();
            }
            (KeyInput::ShortcutDown | KeyInput::ShortcutUp, _) => {}
            // The shortcut was part of a combination of another app.
            (KeyInput::Other | KeyInput::Escape, _) => self.forget_gesture(),
        }
    }

    /// Goes back to what was there before the shortcut.
    fn forget_gesture(&mut self) {
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::NoKey {
                interrupted: Some(failure),
                ..
            } => Phase::Failed(failure),
            _ => Phase::Idle,
        };
    }

    fn check_field(&mut self, effects: &mut Vec<Effect>) -> CheckId {
        self.checks += 1;
        let check = CheckId(self.checks);
        effects.push(Effect::CheckField(check));
        check
    }

    fn discard(&mut self, effects: &mut Vec<Effect>) {
        self.release_escape(effects);
        effects.push(Effect::DiscardCapture);
        self.phase = match std::mem::take(&mut self.phase) {
            Phase::Recording(Recording {
                interrupted: Some(failure),
                ..
            }) => Phase::Failed(failure),
            _ => Phase::Idle,
        };
    }

    fn finish(&mut self, effects: &mut Vec<Effect>) {
        self.release_escape(effects);
        effects.push(Effect::FinishCapture);
        self.transcribe(effects);
    }

    fn release_escape(&self, effects: &mut Vec<Effect>) {
        if let Phase::Recording(recording) = &self.phase
            && recording.gesture.mode() == ListenMode::HandsFree
        {
            effects.push(Effect::BlockEscape(false));
        }
    }

    fn transcribe(&mut self, effects: &mut Vec<Effect>) {
        self.key_changed_meanwhile = false;
        effects.push(Effect::Transcribe);
        self.set_step(Step::Transcribing);
    }

    /// Looks for the field again, because the user may have moved since the
    /// last check. The answer decides how the text goes in.
    fn deliver(&mut self, phrase: Phrase, effects: &mut Vec<Effect>) {
        let check = self.check_field(effects);
        self.set_step(Step::Checking { check, phrase });
    }

    fn set_step(&mut self, step: Step) {
        let shortcut_ignored = matches!(
            self.phase,
            Phase::Busy {
                shortcut_ignored: true,
                ..
            }
        );
        self.phase = Phase::Busy {
            step,
            shortcut_ignored,
        };
    }

    fn is_transcribing(&self) -> bool {
        matches!(
            self.phase,
            Phase::Busy {
                step: Step::Transcribing,
                ..
            }
        )
    }

    fn transcribed(&mut self, now: Instant, text: String, cost: Cost, effects: &mut Vec<Effect>) {
        if !self.is_transcribing() {
            return;
        }
        effects.push(Effect::DropClip);
        if text.trim().is_empty() {
            self.show_result(now, Overlay::NothingRecognized { cost });
            return;
        }
        self.deliver(Phrase { text, cost }, effects);
    }

    fn field_checked(&mut self, answered: CheckId, status: FieldStatus, effects: &mut Vec<Effect>) {
        match &mut self.phase {
            Phase::Recording(recording) if recording.check == answered => recording.field = status,
            Phase::Busy {
                step: Step::Checking { check, phrase },
                ..
            } if *check == answered => {
                let phrase = phrase.clone();
                let text = phrase.text.clone();
                effects.push(match status {
                    FieldStatus::Active => Effect::Paste {
                        text,
                        keep_in_clipboard: false,
                    },
                    FieldStatus::Uncertain => Effect::Paste {
                        text,
                        keep_in_clipboard: true,
                    },
                    FieldStatus::Inactive => Effect::Copy { text },
                });
                self.set_step(Step::Delivering {
                    phrase,
                    certain: status == FieldStatus::Active,
                });
            }
            _ => {}
        }
    }

    fn delivered(&mut self, now: Instant, delivery: Delivery, effects: &mut Vec<Effect>) {
        let Phase::Busy {
            step: Step::Delivering { phrase, certain },
            ..
        } = &self.phase
        else {
            return;
        };
        let certain = *certain;
        let cost = phrase.cost;
        if delivery == Delivery::ClipboardFailed {
            self.phase = Phase::Failed(Failure {
                kind: FailureKind::NotDelivered,
                kept: Kept::Phrase(phrase.clone()),
                can_try_again: true,
            });
            return;
        }
        if delivery == Delivery::PermissionDenied {
            effects.push(Effect::OpenSystemSettings(Permission::Accessibility));
        }
        // The history will fill this in.
        let today = None;
        let overlay = if certain && delivery == Delivery::Done {
            Overlay::Pasted { cost, today }
        } else {
            Overlay::Copied { cost, today }
        };
        self.show_result(now, overlay);
    }

    fn show_result(&mut self, now: Instant, overlay: Overlay) {
        self.phase = Phase::Result {
            overlay,
            until: now + RESULT_VISIBLE,
        };
    }

    fn idle_overlay(&self) -> Overlay {
        match self.shortcut {
            None | Some(ShortcutStatus::Active(_)) => Overlay::Hidden,
            Some(ShortcutStatus::NoPermission) => Overlay::NeedsAccessibility,
            Some(ShortcutStatus::Failed) => Overlay::ShortcutFailed,
        }
    }

    fn overlay(&self, now: Instant) -> Overlay {
        match &self.phase {
            Phase::Idle => self.idle_overlay(),
            Phase::NoKey {
                interrupted: Some(failure),
                ..
            } => failure.overlay(),
            Phase::NoKey { .. } => Overlay::Hidden,
            Phase::Recording(recording) => Overlay::Listening {
                mode: recording.gesture.mode(),
                elapsed: now.saturating_duration_since(recording.started),
                level: recording.level,
                field: recording.field,
            },
            Phase::Busy {
                shortcut_ignored, ..
            } => Overlay::Transcribing {
                shortcut_ignored: *shortcut_ignored,
            },
            Phase::Result { overlay, .. } => overlay.clone(),
            Phase::Ready { shortcut, .. } => Overlay::Ready {
                shortcut: *shortcut,
            },
            Phase::Failed(failure) => failure.overlay(),
        }
    }

    /// Sends the overlay when it changed. The time and the level alone are
    /// worth one update every [`LISTENING_REFRESH`].
    fn refresh(&mut self, now: Instant, effects: &mut Vec<Effect>) {
        let next = self.overlay(now);
        if next == Overlay::Hidden {
            // A window that is gone cannot say that the pointer left.
            self.pointer_over = false;
        }
        let changed = match (&self.shown, &next) {
            (None, next) => *next != Overlay::Hidden,
            (
                Some((
                    Overlay::Listening {
                        mode: old_mode,
                        field: old_field,
                        ..
                    },
                    at,
                )),
                Overlay::Listening { mode, field, .. },
            ) => old_mode != mode || old_field != field || now >= *at + LISTENING_REFRESH,
            (Some((old, _)), next) => old != next,
        };
        if changed {
            effects.push(Effect::Show(next.clone()));
            self.shown = Some((next, now));
        }
    }
}

#[cfg(test)]
mod tests;
