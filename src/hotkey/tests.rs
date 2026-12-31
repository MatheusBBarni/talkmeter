use super::*;
use crate::core::machine::{Effect, Event, Machine};

const SHORTCUT: Modifiers = Modifiers::CMD.union(Modifiers::OPT);
const CMD: Modifiers = Modifiers::CMD_LEFT;
const OPT: Modifiers = Modifiers::OPT_LEFT;
const SHIFT: Modifiers = Modifiers::SHIFT_LEFT;

/// A keyboard that reports events the way `handy-keys` does.
struct Keyboard {
    down: Modifiers,
    translator: Translator,
}

impl Keyboard {
    fn new() -> Self {
        Self {
            down: Modifiers::empty(),
            translator: Translator::new(SHORTCUT),
        }
    }

    fn modifier(&mut self, which: Modifiers, is_key_down: bool) -> Option<KeyInput> {
        self.down.set(which, is_key_down);
        self.translator.translate(&KeyEvent {
            modifiers: self.down,
            key: None,
            is_key_down,
            changed_modifier: Some(which),
        })
    }

    fn press(&mut self, which: Modifiers) -> Option<KeyInput> {
        self.modifier(which, true)
    }

    fn release(&mut self, which: Modifiers) -> Option<KeyInput> {
        self.modifier(which, false)
    }

    fn key(&mut self, key: Key) -> [Option<KeyInput>; 2] {
        [true, false].map(|is_key_down| {
            self.translator.translate(&KeyEvent {
                modifiers: self.down,
                key: Some(key),
                is_key_down,
                changed_modifier: None,
            })
        })
    }
}

const DOWN: Option<KeyInput> = Some(KeyInput::ShortcutDown);
const UP: Option<KeyInput> = Some(KeyInput::ShortcutUp);
const OTHER: Option<KeyInput> = Some(KeyInput::Other);
const ESCAPE: Option<KeyInput> = Some(KeyInput::Escape);

#[test]
fn the_shortcut_is_down_only_with_both_keys_in_any_order() {
    for [first, second] in [[CMD, OPT], [OPT, CMD]] {
        let mut keyboard = Keyboard::new();
        assert_eq!(keyboard.press(first), None);
        assert_eq!(keyboard.press(second), DOWN);
    }
}

#[test]
fn releasing_either_key_is_one_release() {
    for [first, second] in [[CMD, OPT], [OPT, CMD]] {
        let mut keyboard = Keyboard::new();
        keyboard.press(CMD);
        keyboard.press(OPT);
        assert_eq!(keyboard.release(first), UP);
        assert_eq!(keyboard.release(second), None);
    }
}

#[test]
fn one_key_may_stay_down_between_two_taps() {
    let mut keyboard = Keyboard::new();
    keyboard.press(CMD);
    assert_eq!(keyboard.press(OPT), DOWN);
    assert_eq!(keyboard.release(OPT), UP);
    assert_eq!(keyboard.press(OPT), DOWN);
    assert_eq!(keyboard.release(OPT), UP);
}

#[test]
fn the_keys_on_the_right_side_work_too() {
    let mut keyboard = Keyboard::new();
    keyboard.press(Modifiers::CMD_RIGHT);
    assert_eq!(keyboard.press(Modifiers::OPT_RIGHT), DOWN);
}

#[test]
fn a_third_modifier_is_another_key() {
    let mut keyboard = Keyboard::new();
    keyboard.press(CMD);
    keyboard.press(OPT);
    assert_eq!(keyboard.press(SHIFT), OTHER);
    // Letting it go does not start anything again.
    assert_eq!(keyboard.release(SHIFT), None);
    assert_eq!(keyboard.release(CMD), UP);
}

#[test]
fn a_larger_combination_is_not_the_shortcut() {
    let mut keyboard = Keyboard::new();
    keyboard.press(SHIFT);
    keyboard.press(CMD);
    assert_eq!(keyboard.press(OPT), None);
    assert_eq!(keyboard.release(SHIFT), None);
}

#[test]
fn a_key_with_the_shortcut_is_another_key_once() {
    let mut keyboard = Keyboard::new();
    keyboard.press(CMD);
    keyboard.press(OPT);
    assert_eq!(keyboard.key(Key::K), [OTHER, None]);
}

#[test]
fn escape_alone_is_not_escape_with_the_shortcut() {
    let mut keyboard = Keyboard::new();
    assert_eq!(keyboard.key(Key::Escape), [ESCAPE, None]);
    keyboard.press(CMD);
    assert_eq!(keyboard.key(Key::Escape), [OTHER, None]);
    keyboard.press(OPT);
    assert_eq!(keyboard.key(Key::Escape), [OTHER, None]);
}

#[test]
fn a_release_that_never_arrived_does_not_leave_the_shortcut_stuck() {
    let mut keyboard = Keyboard::new();
    keyboard.press(CMD);
    keyboard.press(OPT);
    // The system switched the tap off and both releases were lost.
    keyboard.down = Modifiers::empty();
    assert_eq!(keyboard.key(Key::A), [OTHER, None]);
    keyboard.press(CMD);
    assert_eq!(keyboard.press(OPT), DOWN);
}

// The simulated Command + V.

fn own_v(is_key_down: bool) -> KeyEvent {
    KeyEvent {
        modifiers: CMD,
        key: Some(Key::V),
        is_key_down,
        changed_modifier: None,
    }
}

#[test]
fn our_paste_is_claimed_once_and_the_next_one_belongs_to_the_user() {
    let keys = OwnKeys::default();
    let now = Instant::now();
    assert!(!keys.claim(&own_v(true), now));
    keys.expect_paste(now);
    assert!(keys.claim(&own_v(true), now));
    assert!(keys.claim(&own_v(false), now));
    assert!(!keys.claim(&own_v(true), now));
}

#[test]
fn our_paste_is_recognized_on_any_keyboard_layout() {
    // On Dvorak, `V` sits where a US keyboard has the period.
    let keys = OwnKeys::default();
    let now = Instant::now();
    keys.expect_paste(now);
    assert!(keys.claim(
        &KeyEvent {
            key: Some(Key::Period),
            ..own_v(true)
        },
        now
    ));
}

#[test]
fn the_users_keys_are_not_taken_for_ours() {
    let keys = OwnKeys::default();
    let now = Instant::now();
    keys.expect_paste(now);
    let with_shortcut = KeyEvent {
        modifiers: CMD | OPT,
        ..own_v(true)
    };
    let modifier = KeyEvent {
        modifiers: CMD,
        key: None,
        is_key_down: true,
        changed_modifier: Some(CMD),
    };
    assert!(!keys.claim(&with_shortcut, now));
    assert!(!keys.claim(&modifier, now));
    assert!(keys.claim(&own_v(true), now));
}

#[test]
fn a_paste_that_never_came_back_is_forgotten() {
    let keys = OwnKeys::default();
    let now = Instant::now();
    keys.expect_paste(now);
    assert!(!keys.claim(
        &own_v(true),
        now + OWN_KEY_LIFETIME + Duration::from_millis(1)
    ));
}

// Esc.

#[test]
fn only_a_lone_escape_is_blocked_and_only_while_on() {
    let escape = EscapeBlock::default();
    let none = Modifiers::empty();
    assert!(!escape.blocks(none));
    escape.set(true);
    escape.set(true);
    assert!(escape.blocks(none));
    for with in [CMD, OPT, SHIFT, CMD | OPT, Modifiers::CTRL_LEFT] {
        assert!(!escape.blocks(with), "{with:?} + Esc must go through");
    }
    escape.set(false);
    assert!(!escape.blocks(none));
}

/// The keyboard, the translator, the state machine and the `Esc` block
/// together, as the user meets them.
struct Desk {
    keyboard: Keyboard,
    machine: Machine,
    escape: EscapeBlock,
    now: Instant,
    effects: Vec<Effect>,
}

impl Desk {
    fn new() -> Self {
        Self {
            keyboard: Keyboard::new(),
            machine: Machine::new(),
            escape: EscapeBlock::default(),
            now: Instant::now(),
            effects: Vec::new(),
        }
    }

    fn send(&mut self, event: Event) {
        for effect in self.machine.handle(self.now, event) {
            if let Effect::BlockEscape(on) = effect {
                self.escape.set(on);
            }
            self.effects.push(effect);
        }
    }

    fn wait(&mut self, ms: u64) {
        self.now += Duration::from_millis(ms);
    }

    fn press(&mut self, keys: &[Modifiers]) {
        for key in keys {
            if let Some(input) = self.keyboard.press(*key) {
                self.send(Event::Key(input));
            }
        }
    }

    fn release(&mut self, keys: &[Modifiers]) {
        for key in keys {
            if let Some(input) = self.keyboard.release(*key) {
                self.send(Event::Key(input));
            }
        }
    }

    fn key(&mut self, key: Key) {
        for input in self.keyboard.key(key).into_iter().flatten() {
            self.send(Event::Key(input));
        }
    }

    fn tap(&mut self) {
        self.press(&[CMD, OPT]);
        self.wait(80);
        self.release(&[OPT, CMD]);
    }

    fn hands_free(&mut self) {
        self.tap();
        self.wait(120);
        self.tap();
        self.wait(2_000);
    }

    fn escape_reaches_the_app(&self) -> bool {
        !self.escape.blocks(self.keyboard.down)
    }

    fn has(&self, effect: &Effect) -> bool {
        self.effects.contains(effect)
    }
}

#[test]
fn escape_reaches_the_app_in_front_except_while_hands_free() {
    let mut desk = Desk::new();
    assert!(desk.escape_reaches_the_app(), "idle");

    desk.press(&[CMD, OPT]);
    desk.wait(1_000);
    assert!(desk.escape_reaches_the_app(), "holding");
    desk.release(&[CMD, OPT]);
    assert!(desk.escape_reaches_the_app(), "transcribing");

    desk = Desk::new();
    desk.tap();
    assert!(desk.escape_reaches_the_app(), "after one tap");

    desk = Desk::new();
    desk.hands_free();
    assert!(!desk.escape_reaches_the_app(), "hands-free");
    desk.key(Key::Escape);
    assert!(desk.has(&Effect::DiscardCapture));
    assert!(desk.escape_reaches_the_app(), "right after cancelling");

    desk = Desk::new();
    desk.hands_free();
    desk.tap();
    assert!(desk.has(&Effect::Transcribe));
    assert!(desk.escape_reaches_the_app(), "right after finishing");
}

#[test]
fn force_quit_works_and_drops_the_audio_while_holding() {
    let mut desk = Desk::new();
    desk.press(&[CMD, OPT]);
    desk.wait(150);
    assert!(desk.escape_reaches_the_app());
    desk.key(Key::Escape);
    desk.release(&[OPT, CMD]);
    assert!(desk.has(&Effect::DiscardCapture));
    assert!(!desk.has(&Effect::Transcribe));
}

#[test]
fn force_quit_works_and_drops_the_audio_while_hands_free() {
    let mut desk = Desk::new();
    desk.hands_free();
    desk.press(&[CMD, OPT]);
    desk.wait(150);
    assert!(desk.escape_reaches_the_app());
    desk.key(Key::Escape);
    desk.release(&[OPT, CMD]);
    assert!(desk.has(&Effect::DiscardCapture));
    assert!(!desk.has(&Effect::Transcribe));
}

#[test]
fn letting_go_of_a_single_key_sends_the_recording_once() {
    let mut desk = Desk::new();
    desk.press(&[CMD, OPT]);
    desk.wait(1_000);
    desk.release(&[OPT]);
    assert!(desk.has(&Effect::Transcribe));
    let effects = desk.effects.len();
    desk.wait(3_000);
    desk.release(&[CMD]);
    assert_eq!(desk.effects.len(), effects);
}
