use super::*;

const LAST_TAP_MS: u64 = 299;
const HELD_MS: u64 = 1_000;

/// Drives the machine with a clock in milliseconds and keeps every effect.
struct Rig {
    machine: Machine,
    start: Instant,
    now: u64,
    log: Vec<Effect>,
}

impl Rig {
    fn new() -> Self {
        Self {
            machine: Machine::new(),
            start: Instant::now(),
            now: 0,
            log: Vec::new(),
        }
    }

    fn at(&self, ms: u64) -> Instant {
        self.start + Duration::from_millis(ms)
    }

    /// Lets time pass, waking the machine only when it asked to be woken.
    fn wait(&mut self, ms: u64) -> &mut Self {
        let end = self.at(self.now + ms);
        while let Some(deadline) = self.machine.next_deadline().filter(|d| *d <= end) {
            let effects = self.machine.tick(deadline);
            self.log.extend(effects);
            assert!(
                self.machine.next_deadline() != Some(deadline),
                "a tick at the deadline must move it, or the app would spin"
            );
        }
        self.now += ms;
        self
    }

    fn send(&mut self, event: Event) -> &mut Self {
        let effects = self.machine.handle(self.at(self.now), event);
        self.log.extend(effects);
        self
    }

    fn down(&mut self) -> &mut Self {
        self.send(Event::Key(KeyInput::ShortcutDown))
    }

    fn up(&mut self) -> &mut Self {
        self.send(Event::Key(KeyInput::ShortcutUp))
    }

    fn escape(&mut self) -> &mut Self {
        self.send(Event::Key(KeyInput::Escape))
    }

    fn other_key(&mut self) -> &mut Self {
        self.send(Event::Key(KeyInput::Other))
    }

    fn tap(&mut self) -> &mut Self {
        self.down().wait(100).up()
    }

    fn hold_and_release(&mut self) -> &mut Self {
        self.down().wait(HELD_MS).up()
    }

    fn double_tap(&mut self) -> &mut Self {
        self.tap().wait(100).tap()
    }

    fn transcribed(&mut self, text: &str) -> &mut Self {
        self.send(Event::Transcribed {
            text: text.into(),
            cost: COST,
        })
    }

    fn field(&mut self, status: FieldStatus) -> &mut Self {
        let check = self.last_check();
        self.send(Event::FieldChecked { check, status })
    }

    fn delivered(&mut self, delivery: Delivery) -> &mut Self {
        self.send(Event::Delivered(delivery))
    }

    fn fail(&mut self, kind: FailureKind) -> &mut Self {
        self.send(Event::TranscriptionFailed(kind))
    }

    fn last_check(&self) -> CheckId {
        self.log
            .iter()
            .rev()
            .find_map(|e| match e {
                Effect::CheckField(id) => Some(*id),
                _ => None,
            })
            .expect("no field check was asked for")
    }

    fn count(&self, effect: &Effect) -> usize {
        self.log.iter().filter(|e| *e == effect).count()
    }

    #[track_caller]
    fn saw(&self, effect: Effect) {
        assert_eq!(self.count(&effect), 1, "{effect:?} in {:#?}", self.log);
    }

    #[track_caller]
    fn never(&self, effect: Effect) {
        assert_eq!(self.count(&effect), 0, "{effect:?} in {:#?}", self.log);
    }

    /// What is on screen now.
    fn screen(&self) -> Overlay {
        self.log
            .iter()
            .rev()
            .find_map(|e| match e {
                Effect::Show(overlay) => Some(overlay.clone()),
                _ => None,
            })
            .unwrap_or(Overlay::Hidden)
    }

    #[track_caller]
    fn listening(&self) -> (ListenMode, Duration, f32, FieldStatus) {
        match self.screen() {
            Overlay::Listening {
                mode,
                elapsed,
                level,
                field,
            } => (mode, elapsed, level, field),
            other => panic!("expected Listening, got {other:?}"),
        }
    }

    fn escape_is_blocked(&self) -> bool {
        self.log
            .iter()
            .rev()
            .find_map(|e| match e {
                Effect::BlockEscape(on) => Some(*on),
                _ => None,
            })
            .unwrap_or(false)
    }

    /// Nothing was sent, nothing is kept and nothing is on screen.
    #[track_caller]
    fn discarded(&self) {
        self.saw(Effect::DiscardCapture);
        self.never(Effect::FinishCapture);
        self.never(Effect::Transcribe);
        assert_eq!(self.screen(), Overlay::Hidden);
        assert_eq!(self.machine.next_deadline(), None);
        assert!(!self.escape_is_blocked());
    }

    /// The recording was closed and sent exactly once.
    #[track_caller]
    fn sent_once(&self) {
        self.saw(Effect::FinishCapture);
        self.saw(Effect::Transcribe);
        self.never(Effect::DiscardCapture);
        assert_eq!(self.screen(), TRANSCRIBING);
        assert!(!self.escape_is_blocked());
    }
}

const COST: Cost = Cost::Exact(12.0);
const TRANSCRIBING: Overlay = Overlay::Transcribing {
    shortcut_ignored: false,
};
const PASTED: Overlay = Overlay::Pasted {
    cost: COST,
    today: None,
};
const COPIED: Overlay = Overlay::Copied {
    cost: COST,
    today: None,
};

fn paste(text: &str, keep_in_clipboard: bool) -> Effect {
    Effect::Paste {
        text: text.into(),
        keep_in_clipboard,
    }
}

fn copy(text: &str) -> Effect {
    Effect::Copy { text: text.into() }
}

// RF-01, RF-02 and RF-27: starting to listen.

#[test]
fn an_idle_machine_never_asks_to_be_woken() {
    assert_eq!(Rig::new().machine.next_deadline(), None);
}

#[test]
fn capture_starts_on_the_press_and_not_on_the_release() {
    let mut rig = Rig::new();
    rig.down();
    rig.saw(Effect::StartCapture);
    assert_eq!(rig.listening().0, ListenMode::Hold);
}

#[test]
fn holding_and_releasing_sends_the_recording() {
    let mut rig = Rig::new();
    rig.hold_and_release();
    rig.sent_once();
}

#[test]
fn a_press_of_exactly_300_ms_is_a_hold() {
    let mut rig = Rig::new();
    rig.down().wait(300).up();
    rig.sent_once();
}

#[test]
fn the_release_of_the_second_key_changes_nothing() {
    let mut rig = Rig::new();
    rig.hold_and_release().wait(50).up();
    rig.sent_once();
}

#[test]
fn a_lone_tap_is_discarded_after_the_double_tap_gap() {
    let mut rig = Rig::new();
    rig.down().wait(LAST_TAP_MS).up().wait(300);
    rig.never(Effect::DiscardCapture);
    rig.wait(1);
    rig.discarded();
}

#[test]
fn a_double_tap_listens_without_holding() {
    let mut rig = Rig::new();
    rig.double_tap().wait(5_000);
    assert_eq!(rig.listening().0, ListenMode::HandsFree);
    rig.saw(Effect::StartCapture);
    rig.never(Effect::FinishCapture);
}

#[test]
fn the_second_tap_may_come_exactly_300_ms_after_the_first_release() {
    let mut rig = Rig::new();
    rig.tap().wait(300).tap();
    assert_eq!(rig.listening().0, ListenMode::HandsFree);
}

#[test]
fn a_second_tap_after_the_gap_starts_over() {
    let mut rig = Rig::new();
    rig.tap().wait(301).down();
    rig.saw(Effect::DiscardCapture);
    assert_eq!(rig.count(&Effect::StartCapture), 2);
    assert_eq!(rig.listening().1, Duration::ZERO);
}

#[test]
fn a_late_wake_up_does_not_turn_two_lone_taps_into_a_double_tap() {
    let mut rig = Rig::new();
    rig.tap();
    // The process was asleep, so nobody ticked the machine.
    rig.now += 5_000;
    rig.tap();
    assert_eq!(rig.count(&Effect::StartCapture), 2);
    assert_eq!(rig.listening().0, ListenMode::Hold);
}

#[test]
fn holding_the_second_press_is_a_hold() {
    let mut rig = Rig::new();
    rig.tap().wait(100).hold_and_release();
    rig.sent_once();
}

#[test]
fn a_new_tap_ends_the_hands_free_recording() {
    let mut rig = Rig::new();
    rig.double_tap().wait(5_000).tap();
    rig.sent_once();
}

#[test]
fn a_long_press_also_ends_the_hands_free_recording() {
    let mut rig = Rig::new();
    rig.double_tap().wait(5_000).hold_and_release();
    rig.sent_once();
}

#[test]
fn time_counts_from_the_first_press() {
    let mut rig = Rig::new();
    rig.double_tap().wait(1_700);
    assert_eq!(rig.listening().1, Duration::from_millis(2_000));
}

// RF-03 and RF-04: cancelling, and living with other shortcuts.

#[test]
fn escape_cancels_a_hands_free_recording() {
    let mut rig = Rig::new();
    rig.double_tap().wait(5_000).escape();
    rig.discarded();
}

#[test]
fn escape_is_blocked_only_while_listening_hands_free() {
    let mut rig = Rig::new();
    rig.down();
    assert!(!rig.escape_is_blocked());
    rig.wait(100).up().wait(100).down();
    assert!(!rig.escape_is_blocked());
    rig.wait(100).up();
    assert!(rig.escape_is_blocked());
    rig.wait(5_000).tap();
    assert!(!rig.escape_is_blocked());
}

#[test]
fn another_key_cancels_a_hold() {
    let mut rig = Rig::new();
    rig.down().wait(HELD_MS).other_key();
    rig.discarded();
    // Letting go of the shortcut afterwards sends nothing.
    rig.wait(HELD_MS).up();
    rig.discarded();
}

#[test]
fn another_key_right_after_the_shortcut_cancels() {
    let mut rig = Rig::new();
    rig.down().wait(20).other_key().wait(50).up().wait(1_000);
    rig.discarded();
}

#[test]
fn another_key_between_two_taps_cancels() {
    let mut rig = Rig::new();
    rig.tap().wait(50).other_key();
    rig.discarded();
}

#[test]
fn another_key_during_the_second_press_cancels() {
    let mut rig = Rig::new();
    rig.tap().wait(100).down().wait(50).other_key();
    rig.discarded();
}

#[test]
fn typing_does_not_disturb_a_hands_free_recording() {
    let mut rig = Rig::new();
    rig.double_tap()
        .wait(1_000)
        .other_key()
        .wait(10)
        .other_key();
    assert_eq!(rig.listening().0, ListenMode::HandsFree);
    rig.never(Effect::DiscardCapture);
}

#[test]
fn a_combination_during_a_hands_free_recording_drops_the_audio() {
    // Command + Option + Esc opens Force Quit. The new press must not send
    // the recording before we know what it is.
    let mut rig = Rig::new();
    rig.double_tap().wait(1_000).down();
    rig.never(Effect::FinishCapture);
    rig.wait(50).other_key().wait(50).up();
    rig.discarded();
}

// RF-05: the limit.

#[test]
fn a_hold_ends_by_itself_after_ten_minutes() {
    let mut rig = Rig::new();
    rig.down().wait(599_999);
    rig.never(Effect::FinishCapture);
    rig.wait(1);
    rig.sent_once();
    rig.up();
    rig.sent_once();
}

#[test]
fn a_hands_free_recording_ends_by_itself_after_ten_minutes() {
    let mut rig = Rig::new();
    rig.double_tap().wait(600_000);
    rig.sent_once();
}

// While listening.

#[test]
fn the_window_follows_the_time_and_the_level() {
    let mut rig = Rig::new();
    rig.down().send(Event::Level(0.5)).wait(50);
    let (_, elapsed, level, _) = rig.listening();
    assert_eq!((elapsed, level), (Duration::from_millis(50), 0.5));
}

#[test]
fn level_reports_do_not_flood_the_window() {
    let mut rig = Rig::new();
    rig.down();
    let before = rig.log.len();
    for _ in 0..40 {
        rig.send(Event::Level(0.3));
    }
    assert_eq!(rig.log.len(), before);
}

#[test]
fn the_first_check_only_changes_the_hint() {
    let mut rig = Rig::new();
    rig.down();
    assert_eq!(rig.listening().3, FieldStatus::Uncertain);
    rig.field(FieldStatus::Active);
    assert_eq!(rig.listening().3, FieldStatus::Active);
}

#[test]
fn the_answer_to_an_old_check_is_ignored() {
    let mut rig = Rig::new();
    rig.down();
    let old = rig.last_check();
    rig.other_key().up().down().send(Event::FieldChecked {
        check: old,
        status: FieldStatus::Active,
    });
    assert_eq!(rig.listening().3, FieldStatus::Uncertain);
}

#[test]
fn without_the_microphone_permission_the_right_settings_open() {
    let mut rig = Rig::new();
    rig.down().send(Event::MicrophoneDenied);
    rig.saw(Effect::OpenSystemSettings(Permission::Microphone));
    rig.discarded();
}

// While transcribing.

#[test]
fn the_shortcut_is_ignored_with_a_notice_while_transcribing() {
    let mut rig = Rig::new();
    rig.hold_and_release().wait(500).tap();
    assert_eq!(
        rig.screen(),
        Overlay::Transcribing {
            shortcut_ignored: true
        }
    );
    rig.saw(Effect::StartCapture);
    rig.saw(Effect::Transcribe);
}

#[test]
fn letting_go_after_the_limit_is_not_a_new_press() {
    let mut rig = Rig::new();
    rig.down().wait(600_000).up();
    assert_eq!(rig.screen(), TRANSCRIBING);
}

// RF-12, RF-13, RF-14, RF-25 and RF-26: delivering the text.

#[test]
fn the_second_check_decides_even_against_the_first() {
    let mut rig = Rig::new();
    rig.down().field(FieldStatus::Active).wait(HELD_MS).up();
    let first = rig.last_check();
    rig.transcribed("hello");
    assert_ne!(rig.last_check(), first);
    rig.field(FieldStatus::Inactive);
    rig.saw(copy("hello"));
    rig.never(paste("hello", false));
}

#[test]
fn nothing_is_pasted_before_the_second_check_answers() {
    let mut rig = Rig::new();
    rig.down();
    let first = rig.last_check();
    rig.wait(HELD_MS).up().transcribed("hello");
    rig.send(Event::FieldChecked {
        check: first,
        status: FieldStatus::Active,
    });
    rig.never(paste("hello", false));
}

#[test]
fn an_active_field_gets_the_text_and_the_clipboard_is_restored() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("hello")
        .field(FieldStatus::Active);
    rig.saw(paste("hello", false));
    assert_eq!(rig.screen(), TRANSCRIBING);
    rig.delivered(Delivery::Done);
    assert_eq!(rig.screen(), PASTED);
    rig.saw(Effect::DropClip);
}

#[test]
fn without_a_field_the_text_is_copied() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("hello")
        .field(FieldStatus::Inactive);
    rig.saw(copy("hello"));
    rig.never(paste("hello", true));
    rig.delivered(Delivery::Done);
    assert_eq!(rig.screen(), COPIED);
}

#[test]
fn an_uncertain_field_gets_a_paste_and_the_text_stays_in_the_clipboard() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("hello")
        .field(FieldStatus::Uncertain);
    rig.saw(paste("hello", true));
    rig.delivered(Delivery::Done);
    assert_eq!(rig.screen(), COPIED);
}

#[test]
fn the_text_is_delivered_as_it_came() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("  hello\n")
        .field(FieldStatus::Active);
    rig.saw(paste("  hello\n", false));
}

#[test]
fn without_the_paste_permission_the_text_is_kept_and_settings_open() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("hello")
        .field(FieldStatus::Active)
        .delivered(Delivery::PermissionDenied);
    assert_eq!(rig.screen(), COPIED);
    rig.saw(Effect::OpenSystemSettings(Permission::Accessibility));
}

#[test]
fn a_failed_key_leaves_the_text_in_the_clipboard() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("hello")
        .field(FieldStatus::Active)
        .delivered(Delivery::KeyFailed);
    assert_eq!(rig.screen(), COPIED);
}

const NOT_DELIVERED: Overlay = Overlay::Failed {
    kind: FailureKind::NotDelivered,
    can_try_again: true,
};

/// A phrase was transcribed, and then the clipboard did not take it.
fn rig_with_a_text_that_was_not_delivered() -> Rig {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("hello")
        .field(FieldStatus::Active)
        .delivered(Delivery::ClipboardFailed);
    assert_eq!(rig.screen(), NOT_DELIVERED);
    rig
}

#[test]
fn the_audio_is_erased_as_soon_as_there_is_a_text() {
    let mut rig = Rig::new();
    rig.hold_and_release().never(Effect::DropClip);
    rig.transcribed("hello").saw(Effect::DropClip);
}

#[test]
fn trying_again_after_a_failed_clipboard_delivers_the_text_without_a_new_request() {
    let mut rig = rig_with_a_text_that_was_not_delivered();
    rig.log.clear();
    rig.send(Event::TryAgain).send(Event::TryAgain);
    assert_eq!(rig.screen(), TRANSCRIBING);
    // The user may have moved to another field, so it is checked again.
    rig.field(FieldStatus::Uncertain);
    rig.saw(paste("hello", true));
    rig.delivered(Delivery::Done);
    assert_eq!(rig.screen(), COPIED);
    rig.never(Effect::Transcribe);
}

#[test]
fn a_clipboard_that_fails_twice_still_keeps_the_text() {
    let mut rig = rig_with_a_text_that_was_not_delivered();
    rig.send(Event::TryAgain)
        .field(FieldStatus::Inactive)
        .delivered(Delivery::ClipboardFailed);
    assert_eq!(rig.screen(), NOT_DELIVERED);
    rig.log.clear();
    rig.send(Event::TryAgain).field(FieldStatus::Inactive);
    rig.saw(copy("hello"));
    rig.never(Effect::Transcribe);
}

#[test]
fn an_accidental_tap_does_not_cost_the_text_that_was_not_delivered() {
    let mut rig = rig_with_a_text_that_was_not_delivered();
    rig.tap().wait(1_000);
    assert_eq!(rig.screen(), NOT_DELIVERED);
    rig.log.clear();
    rig.send(Event::TryAgain).field(FieldStatus::Active);
    rig.saw(paste("hello", false));
    rig.never(Effect::Transcribe);
}

#[test]
fn dismissing_a_text_that_was_not_delivered_forgets_it() {
    let mut rig = rig_with_a_text_that_was_not_delivered();
    rig.send(Event::Dismiss);
    assert_eq!(rig.screen(), Overlay::Hidden);
    rig.log.clear();
    rig.send(Event::TryAgain);
    assert_eq!(rig.log, []);
}

#[test]
fn an_empty_transcription_pastes_nothing_and_shows_the_cost() {
    for text in ["", " \n\t"] {
        let mut rig = Rig::new();
        rig.hold_and_release();
        let checks = rig.last_check();
        rig.transcribed(text);
        assert_eq!(rig.screen(), Overlay::NothingRecognized { cost: COST });
        assert_eq!(rig.last_check(), checks, "no second check is needed");
        rig.saw(Effect::DropClip);
    }
}

#[test]
fn results_stay_for_three_seconds() {
    let results: [fn(&mut Rig); 3] = [
        |rig| {
            rig.transcribed("a").field(FieldStatus::Active);
            rig.delivered(Delivery::Done);
        },
        |rig| {
            rig.transcribed("a").field(FieldStatus::Inactive);
            rig.delivered(Delivery::Done);
        },
        |rig| {
            rig.transcribed("");
        },
    ];
    for finish in results {
        let mut rig = Rig::new();
        rig.hold_and_release();
        finish(&mut rig);
        let shown = rig.screen();
        rig.wait(2_999);
        assert_eq!(rig.screen(), shown);
        rig.wait(1);
        assert_eq!(rig.screen(), Overlay::Hidden);
        assert_eq!(rig.machine.next_deadline(), None);
    }
}

#[test]
fn a_new_recording_can_start_while_the_result_is_on_screen() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .transcribed("a")
        .field(FieldStatus::Active)
        .delivered(Delivery::Done)
        .wait(1_000)
        .down()
        .wait(2_500);
    assert_eq!(rig.listening().1, Duration::from_millis(2_500));
}

// RF-11 and the table of situations: failures.

/// Every one the provider can cause.
/// The failures that a request with the same key would repeat, with what each
/// one says in the settings.
const KEY_FAILURES: [(FailureKind, KeyProblem); 2] = [
    (FailureKind::InvalidApiKey, KeyProblem::Rejected),
    (FailureKind::MissingPermission, KeyProblem::CannotTranscribe),
];
const FAILURES: [FailureKind; 7] = [
    FailureKind::InvalidApiKey,
    FailureKind::MissingPermission,
    FailureKind::OutOfCredits,
    FailureKind::RateLimited,
    FailureKind::Offline,
    FailureKind::TimedOut,
    FailureKind::Other,
];

#[test]
fn every_failure_keeps_the_audio_and_never_sends_it_again_alone() {
    for kind in FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind).wait(3_600_000);
        let can_try_again = !KEY_FAILURES.map(|(kind, _)| kind).contains(&kind);
        let failed = Overlay::Failed {
            kind,
            can_try_again,
        };
        assert_eq!(rig.screen(), failed);
        rig.never(Effect::DropClip);
        rig.saw(Effect::Transcribe);
    }
}

#[test]
fn try_again_sends_the_kept_audio_once_even_on_a_double_click() {
    let mut rig = Rig::new();
    rig.hold_and_release().fail(FailureKind::Offline);
    rig.send(Event::TryAgain).send(Event::TryAgain);
    assert_eq!(rig.count(&Effect::Transcribe), 2);
    assert_eq!(rig.screen(), TRANSCRIBING);
    rig.transcribed("hello")
        .field(FieldStatus::Active)
        .delivered(Delivery::Done);
    assert_eq!(rig.screen(), PASTED);
}

#[test]
fn try_again_without_a_failure_does_nothing() {
    let mut rig = Rig::new();
    rig.send(Event::TryAgain);
    assert_eq!(rig.log, []);
}

#[test]
fn dismissing_a_failure_erases_the_audio() {
    let mut rig = Rig::new();
    rig.hold_and_release()
        .fail(FailureKind::Offline)
        .send(Event::Dismiss);
    rig.saw(Effect::DropClip);
    assert_eq!(rig.screen(), Overlay::Hidden);
    rig.send(Event::TryAgain);
    rig.saw(Effect::Transcribe);
}

#[test]
fn dismissing_does_not_interrupt_a_recording_or_a_transcription() {
    let mut rig = Rig::new();
    rig.down().wait(HELD_MS).send(Event::Dismiss);
    assert_eq!(rig.listening().0, ListenMode::Hold);
    rig.up().send(Event::Dismiss);
    rig.sent_once();
}

#[test]
fn an_accidental_tap_does_not_cost_the_audio_of_a_failure() {
    let mut rig = Rig::new();
    rig.hold_and_release().fail(FailureKind::Offline);
    rig.wait(1_000).tap().wait(1_000);
    assert_eq!(
        rig.screen(),
        Overlay::Failed {
            kind: FailureKind::Offline,
            can_try_again: true,
        }
    );
    rig.never(Effect::DropClip);
    rig.send(Event::TryAgain);
    assert_eq!(rig.count(&Effect::Transcribe), 2);
}

#[test]
fn a_new_recording_replaces_the_audio_of_a_failure() {
    let mut rig = Rig::new();
    rig.hold_and_release().fail(FailureKind::Offline);
    rig.wait(1_000).hold_and_release();
    assert_eq!(rig.count(&Effect::FinishCapture), 2);
    assert_eq!(rig.screen(), TRANSCRIBING);
}

#[test]
fn an_answer_nobody_waits_for_is_ignored() {
    let mut rig = Rig::new();
    rig.transcribed("late")
        .fail(FailureKind::Offline)
        .delivered(Delivery::Done);
    assert_eq!(rig.log, []);
}

// The API key: missing, rejected and replaced.

const MISSING: Effect = Effect::OpenSettings(Some(KeyProblem::Missing));
const REJECTED: Effect = Effect::OpenSettings(Some(KeyProblem::Rejected));

fn rig_without_a_key() -> Rig {
    let mut rig = Rig::new();
    rig.send(Event::ApiKey { saved: false });
    assert_eq!(rig.log, []);
    rig
}

#[test]
fn without_a_key_a_hold_records_nothing_and_is_reported_on_the_release() {
    let mut rig = rig_without_a_key();
    rig.hold_and_release().wait(1_000);
    assert_eq!(rig.log, [MISSING]);
    assert_eq!(rig.machine.next_deadline(), None);
}

#[test]
fn without_a_key_a_double_tap_is_reported() {
    let mut rig = rig_without_a_key();
    rig.double_tap().wait(1_000);
    assert_eq!(rig.log, [MISSING]);
}

#[test]
fn every_new_try_without_a_key_is_reported() {
    let mut rig = rig_without_a_key();
    rig.hold_and_release().wait(1_000).hold_and_release();
    assert_eq!(rig.log, [MISSING, MISSING]);
}

#[test]
fn without_a_key_a_lone_tap_does_nothing() {
    let mut rig = rig_without_a_key();
    rig.tap().wait(1_000).tap().wait(1_000);
    assert_eq!(rig.log, []);
    assert_eq!(rig.machine.next_deadline(), None);
}

#[test]
fn without_a_key_a_combination_of_another_app_is_not_reported() {
    for held in [100, 2_000] {
        for key in [KeyInput::Escape, KeyInput::Other] {
            let mut rig = rig_without_a_key();
            rig.down().wait(held).send(Event::Key(key));
            rig.wait(500).up().wait(1_000);
            assert_eq!(rig.log, [], "{key:?} after {held} ms");
        }
    }
}

#[test]
fn hearing_twice_about_the_key_changes_nothing() {
    let mut rig = Rig::new();
    rig.down().wait(HELD_MS).send(Event::ApiKey { saved: true });
    rig.send(Event::ApiKey { saved: true }).up();
    rig.sent_once();
    rig.send(Event::ApiKey { saved: false })
        .send(Event::ApiKey { saved: false });
    assert_eq!(rig.screen(), TRANSCRIBING);
}

#[test]
fn the_next_press_after_saving_a_key_records() {
    let mut rig = rig_without_a_key();
    rig.down().wait(HELD_MS).send(Event::ApiKey { saved: true });
    rig.up().wait(1_000);
    assert_eq!(rig.log, [], "this press began without a key");
    rig.hold_and_release();
    rig.sent_once();
}

#[test]
fn a_rejected_key_is_reported_once_and_the_audio_waits_for_the_new_one() {
    let rejected = Overlay::Failed {
        kind: FailureKind::InvalidApiKey,
        can_try_again: false,
    };
    let mut rig = Rig::new();
    rig.hold_and_release().fail(FailureKind::InvalidApiKey);
    rig.saw(REJECTED);
    // Giving up on a new phrase brings the message back, but not the window.
    rig.wait(1_000).down().wait(100).other_key().up();
    assert_eq!(rig.screen(), rejected);
    rig.wait(1_000).tap().wait(1_000);
    assert_eq!(rig.screen(), rejected);
    rig.saw(REJECTED);
    rig.send(Event::ApiKey { saved: true })
        .send(Event::ApiKeyMayWork)
        .send(Event::TryAgain);
    assert_eq!(rig.count(&Effect::Transcribe), 2);
    rig.never(Effect::DropClip);
}

#[test]
fn only_a_rejected_key_is_reported() {
    for kind in FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind);
        let reported = usize::from(kind == FailureKind::InvalidApiKey);
        assert_eq!(rig.count(&REJECTED), reported, "{kind:?}");
        rig.never(MISSING);
    }
}

#[test]
fn removing_the_key_does_not_cost_the_audio_of_a_failure() {
    let mut rig = Rig::new();
    rig.hold_and_release().fail(FailureKind::Offline);
    rig.send(Event::ApiKey { saved: false })
        .send(Event::TryAgain);
    rig.saw(MISSING);
    rig.saw(Effect::Transcribe);
    rig.wait(1_000).hold_and_release();
    assert_eq!(rig.count(&MISSING), 2);
    assert_eq!(
        rig.screen(),
        Overlay::Failed {
            kind: FailureKind::Offline,
            can_try_again: true,
        }
    );
    rig.never(Effect::DropClip);
    rig.send(Event::ApiKey { saved: true })
        .send(Event::TryAgain);
    assert_eq!(rig.count(&Effect::Transcribe), 2);
}

// Whether the shortcut works at all.

const SHORTCUT: Shortcut = Shortcut {
    control: false,
    option: true,
    shift: false,
    command: true,
};
const READY: Overlay = Overlay::Ready { shortcut: SHORTCUT };
const NO_PERMISSION: Event = Event::Shortcut(ShortcutStatus::NoPermission);
const NOT_WORKING: Event = Event::Shortcut(ShortcutStatus::Failed);
const ACTIVE: Event = Event::Shortcut(ShortcutStatus::Active(SHORTCUT));

/// Both reasons for the shortcut not to work, with what each one shows.
const PROBLEMS: [(Event, Overlay); 2] = [
    (NO_PERMISSION, Overlay::NeedsAccessibility),
    (NOT_WORKING, Overlay::ShortcutFailed),
];

#[test]
fn an_active_shortcut_is_announced_for_ten_seconds() {
    let mut rig = Rig::new();
    rig.send(ACTIVE);
    assert_eq!(rig.screen(), READY);
    rig.wait(9_999);
    assert_eq!(rig.screen(), READY);
    rig.wait(1);
    assert_eq!(rig.screen(), Overlay::Hidden);
    assert_eq!(rig.machine.next_deadline(), None);
}

#[test]
fn the_announcement_gives_way_to_a_recording_and_does_not_come_back() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).wait(100).down();
    assert_eq!(rig.listening().0, ListenMode::Hold);
    rig.wait(HELD_MS).up();
    rig.sent_once();
    rig.saw(Effect::Show(READY));
}

#[test]
fn a_lone_tap_over_the_announcement_leaves_a_clean_screen() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).tap().wait(301);
    rig.discarded();
}

#[test]
fn the_announcement_can_be_closed() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).send(Event::Dismiss);
    assert_eq!(rig.screen(), Overlay::Hidden);
}

#[test]
fn a_shortcut_that_does_not_work_stays_on_screen_until_it_does() {
    for (problem, notice) in PROBLEMS {
        let mut rig = Rig::new();
        rig.send(problem).wait(60_000).send(Event::Dismiss);
        assert_eq!(rig.screen(), notice);
        // The app may sleep while it waits.
        assert_eq!(rig.machine.next_deadline(), None);
        rig.send(ACTIVE);
        assert_eq!(rig.screen(), READY);
        rig.wait(10_000);
        assert_eq!(rig.screen(), Overlay::Hidden);
    }
}

#[test]
fn losing_the_shortcut_takes_the_announcement_away() {
    for (problem, notice) in PROBLEMS {
        let mut rig = Rig::new();
        rig.send(ACTIVE).wait(100).send(problem);
        assert_eq!(rig.screen(), notice);
    }
}

#[test]
fn losing_the_shortcut_drops_the_recording_because_its_end_would_never_arrive() {
    for (problem, notice) in PROBLEMS {
        for hands_free in [false, true] {
            let mut rig = Rig::new();
            if hands_free {
                rig.double_tap();
            } else {
                rig.down();
            }
            rig.wait(HELD_MS).send(problem.clone());
            rig.saw(Effect::DiscardCapture);
            rig.never(Effect::Transcribe);
            assert!(!rig.escape_is_blocked());
            assert_eq!(rig.screen(), notice);
        }
    }
}

#[test]
fn losing_the_shortcut_does_not_disturb_a_text_on_its_way() {
    for (problem, notice) in PROBLEMS {
        let mut rig = Rig::new();
        rig.hold_and_release().send(problem);
        assert_eq!(rig.screen(), TRANSCRIBING);
        rig.transcribed("hello")
            .field(FieldStatus::Active)
            .delivered(Delivery::Done);
        assert_eq!(rig.screen(), PASTED);
        rig.wait(3_000);
        assert_eq!(rig.screen(), notice);
    }
}

#[test]
fn a_failure_with_something_to_save_comes_before_the_shortcut() {
    const FAILED: Overlay = Overlay::Failed {
        kind: FailureKind::Offline,
        can_try_again: true,
    };
    for (problem, notice) in PROBLEMS {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(FailureKind::Offline);
        rig.send(problem.clone());
        assert_eq!(rig.screen(), FAILED);
        rig.send(ACTIVE);
        assert_eq!(rig.screen(), FAILED);
        rig.never(Effect::Show(READY));

        rig.send(problem).send(Event::Dismiss);
        assert_eq!(rig.screen(), notice);
    }
}

#[test]
fn losing_the_shortcut_during_a_new_recording_keeps_the_failure_before_it() {
    let mut rig = Rig::new();
    rig.hold_and_release().fail(FailureKind::Offline);
    rig.down().wait(HELD_MS).send(NO_PERMISSION);
    assert_eq!(
        rig.screen(),
        Overlay::Failed {
            kind: FailureKind::Offline,
            can_try_again: true,
        }
    );
    rig.never(Effect::DropClip);
}

#[test]
fn losing_the_shortcut_without_a_key_forgets_the_gesture() {
    let mut rig = rig_without_a_key();
    rig.down().wait(HELD_MS).send(NO_PERMISSION);
    assert_eq!(rig.screen(), Overlay::NeedsAccessibility);
    rig.never(Effect::OpenSettings(Some(KeyProblem::Missing)));
}

#[test]
fn the_button_opens_the_accessibility_settings_and_the_notice_stays() {
    let mut rig = Rig::new();
    rig.send(NO_PERMISSION)
        .send(Event::OpenAccessibilitySettings);
    rig.saw(Effect::OpenSystemSettings(Permission::Accessibility));
    assert_eq!(rig.screen(), Overlay::NeedsAccessibility);
}

#[test]
fn a_late_click_opens_no_settings() {
    for status in [None, Some(ACTIVE), Some(NOT_WORKING)] {
        let mut rig = Rig::new();
        rig.send(NO_PERMISSION);
        match status {
            Some(status) => rig.send(status),
            None => rig.send(ACTIVE).wait(10_000),
        };
        rig.send(Event::OpenAccessibilitySettings);
        rig.never(Effect::OpenSystemSettings(Permission::Accessibility));
    }
}

#[test]
fn the_settings_open_from_the_announcement_with_or_without_a_key() {
    for mut rig in [Rig::new(), rig_without_a_key()] {
        rig.send(ACTIVE).send(Event::OpenSettings);
        rig.saw(Effect::OpenSettings(None));
        assert_eq!(rig.screen(), Overlay::Hidden);
        // The second half of a double click.
        rig.send(Event::OpenSettings);
        rig.saw(Effect::OpenSettings(None));
    }
}

#[test]
fn opening_the_app_again_announces_the_shortcut_again() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).wait(60_000);
    assert_eq!(rig.screen(), Overlay::Hidden);
    rig.send(Event::ShowStatus);
    assert_eq!(rig.screen(), READY);
    // Once more, just before it goes away.
    rig.wait(9_999).send(Event::ShowStatus).wait(9_999);
    assert_eq!(rig.screen(), READY);
    rig.wait(1);
    assert_eq!(rig.screen(), Overlay::Hidden);
}

#[test]
fn opening_the_app_again_before_the_shortcut_starts_announces_nothing_yet() {
    let mut rig = Rig::new();
    rig.send(Event::ShowStatus);
    assert_eq!(rig.screen(), Overlay::Hidden);
    rig.send(ACTIVE);
    assert_eq!(rig.screen(), READY);
}

#[test]
fn opening_the_app_again_keeps_the_notice_of_a_shortcut_that_does_not_work() {
    for (problem, notice) in PROBLEMS {
        let mut rig = Rig::new();
        rig.send(ACTIVE).send(problem).send(Event::ShowStatus);
        assert_eq!(rig.screen(), notice);
        rig.wait(60_000);
        assert_eq!(rig.screen(), notice);
    }
}

#[test]
fn opening_the_app_again_disturbs_no_dictation_and_erases_nothing() {
    type Step = fn(&mut Rig);
    let moments: [(&str, Step); 8] = [
        ("holding", |rig| {
            rig.down().wait(HELD_MS);
        }),
        ("between two taps", |rig| {
            rig.tap();
        }),
        ("hands-free", |rig| {
            rig.double_tap().wait(HELD_MS);
        }),
        ("transcribing", |rig| {
            rig.hold_and_release();
        }),
        ("delivering", |rig| {
            rig.hold_and_release()
                .transcribed("hello")
                .field(FieldStatus::Active);
        }),
        ("result", |rig| {
            rig.hold_and_release()
                .transcribed("hello")
                .field(FieldStatus::Active)
                .delivered(Delivery::Done);
        }),
        ("failure with audio", |rig| {
            rig.hold_and_release().fail(FailureKind::Offline);
        }),
        ("failure with text", |rig| {
            rig.hold_and_release()
                .transcribed("hello")
                .field(FieldStatus::Active)
                .delivered(Delivery::ClipboardFailed);
        }),
    ];
    for (moment, reach) in moments {
        let mut rig = Rig::new();
        rig.send(ACTIVE).wait(10_000);
        reach(&mut rig);
        let screen = rig.screen();
        let effects = rig.log.len();
        let deadline = rig.machine.next_deadline();
        rig.send(Event::ShowStatus).send(Event::OpenSettings);
        assert_eq!(rig.log.len(), effects, "{moment}: {:#?}", rig.log);
        assert_eq!(rig.screen(), screen, "{moment}");
        assert_eq!(rig.machine.next_deadline(), deadline, "{moment}");
    }
}

#[test]
fn trying_again_still_works_after_opening_the_app_again() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).wait(10_000).hold_and_release();
    rig.fail(FailureKind::Offline)
        .send(Event::ShowStatus)
        .send(Event::TryAgain);
    assert_eq!(rig.count(&Effect::Transcribe), 2);
    rig.never(Effect::DropClip);
}

#[test]
fn the_announcement_waits_while_the_pointer_is_over_it() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).wait(9_000).send(Event::PointerOver(true));
    assert_eq!(rig.machine.next_deadline(), None);
    rig.wait(60_000);
    assert_eq!(rig.screen(), READY);
    // The time starts over when it leaves.
    rig.send(Event::PointerOver(false)).wait(9_999);
    assert_eq!(rig.screen(), READY);
    rig.wait(1);
    assert_eq!(rig.screen(), Overlay::Hidden);
}

#[test]
fn a_pointer_that_was_never_over_the_announcement_does_not_extend_it() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).wait(9_000).send(Event::PointerOver(false));
    rig.wait(1_000);
    assert_eq!(rig.screen(), Overlay::Hidden);
}

#[test]
fn a_pointer_already_over_the_notice_holds_the_announcement() {
    for (problem, _) in PROBLEMS {
        let mut rig = Rig::new();
        rig.send(problem).send(Event::PointerOver(true));
        rig.send(ACTIVE).wait(60_000);
        assert_eq!(rig.screen(), READY);
        rig.send(Event::PointerOver(false)).wait(10_000);
        assert_eq!(rig.screen(), Overlay::Hidden);
    }
}

#[test]
fn a_pointer_is_forgotten_once_the_window_closes() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).send(Event::PointerOver(true));
    rig.send(Event::Dismiss);
    // The window may still say it while it closes.
    rig.send(Event::PointerOver(true));
    rig.send(Event::ShowStatus).wait(10_000);
    assert_eq!(rig.screen(), Overlay::Hidden);
}

#[test]
fn the_pointer_does_not_hold_back_a_recording_or_a_result() {
    let mut rig = Rig::new();
    rig.send(ACTIVE).send(Event::PointerOver(true)).down();
    assert_eq!(rig.listening().0, ListenMode::Hold);
    rig.wait(HELD_MS).up();
    rig.transcribed("hello")
        .field(FieldStatus::Active)
        .delivered(Delivery::Done);
    assert_eq!(rig.screen(), PASTED);
    rig.wait(3_000);
    assert_eq!(rig.screen(), Overlay::Hidden);
}

#[test]
fn losing_the_shortcut_erases_nothing_that_was_already_recorded() {
    type Step = fn(&mut Rig);
    let moments: [(&str, Step); 5] = [
        ("transcribing", |rig| {
            rig.hold_and_release();
        }),
        ("looking for the field", |rig| {
            rig.hold_and_release().transcribed("hello");
        }),
        ("delivering", |rig| {
            rig.hold_and_release()
                .transcribed("hello")
                .field(FieldStatus::Active);
        }),
        ("failure with audio", |rig| {
            rig.hold_and_release().fail(FailureKind::Offline);
        }),
        ("failure with text", |rig| {
            rig.hold_and_release()
                .transcribed("hello")
                .field(FieldStatus::Active)
                .delivered(Delivery::ClipboardFailed);
        }),
    ];
    for (problem, _) in PROBLEMS {
        for (moment, reach) in moments {
            let mut rig = Rig::new();
            reach(&mut rig);
            let screen = rig.screen();
            let effects = rig.log.len();
            rig.send(problem.clone());
            assert_eq!(rig.log.len(), effects, "{moment}: {:#?}", rig.log);
            assert_eq!(rig.screen(), screen, "{moment}");
        }
    }
}

#[test]
fn a_kept_text_can_still_be_delivered_without_the_shortcut() {
    let mut rig = rig_with_a_text_that_was_not_delivered();
    rig.send(NO_PERMISSION).send(Event::TryAgain);
    rig.field(FieldStatus::Inactive);
    assert_eq!(rig.count(&copy("hello")), 1, "{:#?}", rig.log);
}

// Settings from a failure of the API key.

fn key_failure(kind: FailureKind, can_try_again: bool) -> Overlay {
    Overlay::Failed {
        kind,
        can_try_again,
    }
}

fn opened(problem: KeyProblem) -> Effect {
    Effect::OpenSettings(Some(problem))
}

#[test]
fn a_failure_of_the_key_offers_the_settings_and_not_another_try() {
    for (kind, problem) in KEY_FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind);
        assert_eq!(rig.screen(), key_failure(kind, false));
        rig.send(Event::TryAgain);
        rig.saw(Effect::Transcribe);

        rig.log.clear();
        rig.send(Event::OpenSettings);
        assert_eq!(rig.log, [opened(problem)], "one window per click");
    }
}

#[test]
fn only_a_failure_of_the_key_leads_to_the_settings() {
    for kind in FAILURES {
        if KEY_FAILURES.map(|(kind, _)| kind).contains(&kind) {
            continue;
        }
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind);
        rig.log.clear();
        rig.send(Event::OpenSettings);
        assert_eq!(rig.log, [], "{kind:?}");
    }
    let mut rig = rig_with_a_text_that_was_not_delivered();
    rig.log.clear();
    rig.send(Event::OpenSettings);
    assert_eq!(rig.log, []);
}

#[test]
fn hearing_that_there_is_a_key_does_not_bring_try_again_back() {
    for (kind, _) in KEY_FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind);
        // The settings say this just by opening.
        rig.send(Event::ApiKey { saved: true });
        assert_eq!(rig.screen(), key_failure(kind, false));
        rig.send(Event::TryAgain);
        rig.saw(Effect::Transcribe);
    }
}

#[test]
fn a_key_that_may_work_brings_try_again_back_and_sends_nothing_by_itself() {
    for (kind, _) in KEY_FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind).wait(60_000);
        rig.send(Event::ApiKeyMayWork).wait(60_000);
        assert_eq!(rig.screen(), key_failure(kind, true));
        rig.saw(Effect::Transcribe);
        rig.never(Effect::DropClip);

        rig.log.clear();
        rig.send(Event::OpenSettings);
        assert_eq!(rig.log, [], "the button is gone");
        rig.send(Event::TryAgain).send(Event::TryAgain);
        rig.saw(Effect::Transcribe);
    }
}

#[test]
fn a_new_key_that_fails_too_leads_back_to_the_settings() {
    for (kind, _) in KEY_FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind);
        rig.send(Event::ApiKeyMayWork).send(Event::TryAgain);
        rig.fail(kind);
        assert_eq!(rig.screen(), key_failure(kind, false));
        rig.never(Effect::DropClip);
    }
}

#[test]
fn a_key_that_may_work_counts_even_while_a_new_phrase_hides_the_failure() {
    let (kind, _) = KEY_FAILURES[0];
    let mut rig = Rig::new();
    rig.hold_and_release().fail(kind);
    rig.down().wait(100).send(Event::ApiKeyMayWork);
    rig.other_key();
    assert_eq!(rig.screen(), key_failure(kind, true));

    // The same, with the key removed and another one saved on the way.
    let mut rig = Rig::new();
    rig.hold_and_release().fail(kind);
    rig.send(Event::ApiKey { saved: false }).down();
    rig.wait(100).send(Event::ApiKeyMayWork);
    rig.other_key();
    assert_eq!(rig.screen(), key_failure(kind, true));
}

#[test]
fn the_answer_to_the_old_key_does_not_blame_the_new_one() {
    for (kind, problem) in KEY_FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().send(Event::ApiKeyMayWork).fail(kind);
        assert_eq!(rig.screen(), key_failure(kind, true));
        rig.never(opened(problem));
        // The next answer is about the new one.
        rig.send(Event::TryAgain).fail(kind);
        assert_eq!(rig.screen(), key_failure(kind, false));
    }
}

#[test]
fn with_the_key_removed_the_settings_ask_for_one() {
    for (kind, _) in KEY_FAILURES {
        let mut rig = Rig::new();
        rig.hold_and_release().fail(kind);
        rig.send(Event::ApiKey { saved: false });
        rig.log.clear();
        rig.send(Event::OpenSettings);
        assert_eq!(rig.log, [MISSING]);
    }
}

#[test]
fn an_answer_that_blames_a_key_already_removed_asks_for_one() {
    // The settings would open on an empty field, so there is nothing there
    // that was rejected.
    let mut rig = Rig::new();
    rig.hold_and_release().send(Event::ApiKey { saved: false });
    rig.log.clear();
    rig.fail(FailureKind::InvalidApiKey);
    rig.saw(MISSING);
    rig.never(REJECTED);
    assert_eq!(rig.screen(), key_failure(FailureKind::InvalidApiKey, false));
    rig.never(Effect::DropClip);
}
