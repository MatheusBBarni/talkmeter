use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use handy_keys::{Error, Key};

use super::*;
use crate::logs;

const SHORTCUT: Modifiers = Modifiers::CMD.union(Modifiers::OPT);
const CMD: Modifiers = Modifiers::CMD_LEFT;
const OPT: Modifiers = Modifiers::OPT_LEFT;

const ACTIVE: Event = Event::Shortcut(ShortcutStatus::Active(Shortcut {
    control: false,
    option: true,
    shift: false,
    command: true,
}));
const NO_PERMISSION: Event = Event::Shortcut(ShortcutStatus::NoPermission);
const FAILED: Event = Event::Shortcut(ShortcutStatus::Failed);
const DOWN: Event = Event::Key(KeyInput::ShortcutDown);
const UP: Event = Event::Key(KeyInput::ShortcutUp);

const REFUSED_AFTER_COMING_BACK: &str = "refused after coming back";

/// A Mac whose permission the test controls. Its clock only moves when
/// somebody waits.
struct Mac {
    now: Instant,
    granted: bool,
    /// macOS still tells the app that it has the permission it lost.
    stale: bool,
    /// The tap cannot be created, permission or not.
    broken: bool,
    /// How many more times the tap is refused, although the permission is there.
    refusals: u32,
    /// What macOS says when it refuses the tap.
    reason: &'static str,
    announced: bool,
    /// Some app gains or loses a permission every second.
    restless: bool,
    connected: bool,
    connections: u32,
    /// The connections that got as far as asking for a tap, which is what
    /// costs macOS something.
    taps: u32,
    asked: u32,
    keys: VecDeque<KeyEvent>,
    /// The listener ends by itself at the next key.
    dies: bool,
}

#[derive(Clone)]
struct Fake(Rc<RefCell<Mac>>);

impl System for Fake {
    fn now(&self) -> Instant {
        self.0.borrow().now
    }

    fn wait(&mut self, time: Duration) {
        let mut mac = self.0.borrow_mut();
        mac.now += time;
        mac.announced |= mac.restless;
    }

    fn connect(&mut self) -> handy_keys::Result<()> {
        let mut mac = self.0.borrow_mut();
        assert!(!mac.connected, "two listeners at once");
        mac.connections += 1;
        if !mac.granted && !mac.stale {
            return Err(Error::AccessibilityNotGranted);
        }
        mac.taps += 1;
        let refused = mac.refusals > 0;
        mac.refusals = mac.refusals.saturating_sub(1);
        if !mac.granted || mac.broken || refused {
            return Err(Error::EventTapCreationFailed(mac.reason.into()));
        }
        mac.connected = true;
        Ok(())
    }

    fn disconnect(&mut self) {
        self.0.borrow_mut().connected = false;
    }

    fn next_key(&mut self, limit: Duration) -> handy_keys::Result<KeyEvent> {
        let mut mac = self.0.borrow_mut();
        assert!(mac.connected, "nobody is listening");
        if mac.dies {
            mac.dies = false;
            return Err(Error::EventLoopNotRunning);
        }
        if let Some(key) = mac.keys.pop_front() {
            return Ok(key);
        }
        mac.now += limit;
        Err(Error::Timeout)
    }

    fn permissions_changed(&mut self) -> bool {
        std::mem::take(&mut self.0.borrow_mut().announced)
    }

    fn has_permission(&mut self) -> bool {
        self.0.borrow().granted
    }

    fn ask_for_permission(&mut self) {
        self.0.borrow_mut().asked += 1;
    }
}

struct Rig {
    mac: Rc<RefCell<Mac>>,
    watch: Watch<Fake>,
    events: Vec<Event>,
}

impl Rig {
    fn new(granted: bool) -> Self {
        let mac = Rc::new(RefCell::new(Mac {
            now: Instant::now(),
            granted,
            stale: false,
            broken: false,
            refusals: 0,
            reason: "no tap",
            announced: false,
            restless: false,
            connected: false,
            connections: 0,
            taps: 0,
            asked: 0,
            keys: VecDeque::new(),
            dies: false,
        }));
        Self {
            watch: Watch::new(Fake(Rc::clone(&mac)), SHORTCUT, OwnKeys::default()),
            mac,
            events: Vec::new(),
        }
    }

    /// Runs for this long and returns what was said meanwhile.
    fn run(&mut self, seconds: u64) -> Vec<Event> {
        let end = self.mac.borrow().now + Duration::from_secs(seconds);
        let mut steps = 0;
        while self.mac.borrow().now < end {
            self.watch.step(&mut |_, event| self.events.push(event));
            steps += 1;
            assert!(steps < 10_000, "it spins without ever waiting");
        }
        std::mem::take(&mut self.events)
    }

    fn grant(&self, granted: bool) {
        let mut mac = self.mac.borrow_mut();
        mac.granted = granted;
        mac.announced = true;
    }

    fn modifier(&self, down: Modifiers, which: Modifiers, is_key_down: bool) {
        self.mac.borrow_mut().keys.push_back(KeyEvent {
            modifiers: down,
            key: None,
            is_key_down,
            changed_modifier: Some(which),
        });
    }

    fn press(&self) {
        self.modifier(CMD, CMD, true);
        self.modifier(CMD | OPT, OPT, true);
    }

    fn release(&self) {
        self.modifier(CMD, OPT, false);
        self.modifier(Modifiers::empty(), CMD, false);
    }

    fn key(&self, modifiers: Modifiers, key: Key) {
        for is_key_down in [true, false] {
            self.mac.borrow_mut().keys.push_back(KeyEvent {
                modifiers,
                key: Some(key),
                is_key_down,
                changed_modifier: None,
            });
        }
    }
}

#[test]
fn with_the_permission_it_is_active_at_once_and_says_so_once() {
    let mut rig = Rig::new(true);
    assert_eq!(rig.run(1), [ACTIVE]);
    assert_eq!(rig.run(600), []);
    assert_eq!(rig.mac.borrow().asked, 0);
}

#[test]
fn without_the_permission_it_asks_once_and_never_claims_to_be_active() {
    let mut rig = Rig::new(false);
    assert_eq!(rig.run(600), [NO_PERMISSION]);
    assert_eq!(rig.mac.borrow().asked, 1);
}

#[test]
fn it_becomes_active_by_itself_soon_after_the_permission_arrives() {
    for announced in [true, false] {
        let mut rig = Rig::new(false);
        rig.run(60);
        rig.mac.borrow_mut().granted = true;
        rig.mac.borrow_mut().announced = announced;
        assert_eq!(rig.run(2), [ACTIVE], "announced: {announced}");
        assert_eq!(rig.run(60), []);

        rig.press();
        rig.release();
        assert_eq!(rig.run(1), [DOWN, UP]);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Before {
    Never,
    TakenAway,
    /// Taken away, and macOS went on saying that it was there.
    Stale,
}

/// A Mac that just got the permission.
fn rig_with_a_new_permission(before: Before, announced: bool) -> Rig {
    let mut rig = Rig::new(before != Before::Never);
    rig.run(1);
    if before != Before::Never {
        rig.mac.borrow_mut().stale = before == Before::Stale;
        rig.grant(false);
    }
    rig.run(60);
    rig.mac.borrow_mut().granted = true;
    rig.mac.borrow_mut().announced = announced;
    rig.mac.borrow_mut().connections = 0;
    rig
}

#[test]
fn a_tap_refused_right_after_the_permission_arrives_is_not_a_failure() {
    // While macOS says that the permission is missing it is looked for all the
    // time, so the announcement makes no difference.
    for (before, announced) in [
        (Before::Never, true),
        (Before::Never, false),
        (Before::TakenAway, true),
        (Before::TakenAway, false),
    ] {
        for refusals in 1..=3 {
            let mut rig = rig_with_a_new_permission(before, announced);
            rig.mac.borrow_mut().refusals = refusals;
            let events = rig.run(u64::from(refusals) + 2);
            let case = format!("before: {before:?}, announced: {announced}, {refusals}");
            assert_eq!(events, [ACTIVE], "{case}");
            assert_eq!(rig.mac.borrow().connections, refusals + 1, "{case}");
        }
    }
}

#[test]
fn a_tap_always_refused_after_the_permission_arrives_is_a_failure_and_the_haste_ends() {
    for before in [Before::Never, Before::TakenAway] {
        for announced in [true, false] {
            let case = format!("before: {before:?}, announced: {announced}");
            let mut rig = rig_with_a_new_permission(before, announced);
            rig.mac.borrow_mut().broken = true;
            assert_eq!(rig.run(10), [FAILED], "{case}");
            assert!(rig.mac.borrow().connections <= 7, "{case}");
            rig.mac.borrow_mut().connections = 0;
            assert_eq!(rig.run(600), [], "{case}");
            let connections = rig.mac.borrow().connections;
            assert!(connections <= 21, "{connections} in ten minutes, {case}");

            rig.mac.borrow_mut().broken = false;
            assert_eq!(rig.run(31), [ACTIVE], "{case}");
        }
    }
}

#[test]
fn a_permission_that_came_back_and_is_refused_is_explained_in_the_log() {
    logs::capture();
    let mut rig = rig_with_a_new_permission(Before::TakenAway, true);
    rig.mac.borrow_mut().broken = true;
    rig.mac.borrow_mut().reason = REFUSED_AFTER_COMING_BACK;
    rig.run(10);
    assert!(logs::captured().contains(REFUSED_AFTER_COMING_BACK));
}

#[test]
fn a_permission_that_comes_back_soon_after_the_listener_died_is_not_missed() {
    // Nothing is announced, so only looking shows that it was gone.
    let mut rig = Rig::new(true);
    rig.run(1);
    rig.mac.borrow_mut().dies = true;
    rig.mac.borrow_mut().granted = false;
    assert_eq!(rig.run(5), [NO_PERMISSION]);
    rig.mac.borrow_mut().granted = true;
    rig.mac.borrow_mut().broken = true;
    assert_eq!(rig.run(10), [FAILED]);
}

#[test]
fn after_a_stale_answer_a_refused_tap_stays_quiet_and_waits_for_the_slow_retry() {
    let mut rig = rig_with_a_new_permission(Before::Stale, true);
    rig.mac.borrow_mut().refusals = 2;
    assert_eq!(rig.run(10), [], "it could still be the old answer");
    assert_eq!(rig.run(25), [ACTIVE]);
}

#[test]
fn changes_in_other_apps_all_the_time_bring_no_endless_tries() {
    let failed = || {
        let mut rig = Rig::new(true);
        rig.mac.borrow_mut().broken = true;
        assert_eq!(rig.run(5), [FAILED]);
        rig
    };
    let stale = || {
        let rig = rig_with_a_new_permission(Before::Stale, false);
        rig.mac.borrow_mut().granted = false;
        rig
    };
    let refused_after_coming_back = || {
        let mut rig = rig_with_a_new_permission(Before::TakenAway, true);
        rig.mac.borrow_mut().broken = true;
        rig.run(10);
        rig
    };
    let cases: [(&str, &dyn Fn() -> Rig); 3] = [
        ("failed", &failed),
        ("stale", &stale),
        ("refused after coming back", &refused_after_coming_back),
    ];
    let mut taps = Vec::new();
    for (case, rig) in cases {
        let mut rig = rig();
        rig.mac.borrow_mut().restless = true;
        rig.mac.borrow_mut().taps = 0;
        assert_eq!(rig.run(600), [], "{case}");
        taps.push((case, rig.mac.borrow().taps));

        // The shortcut still comes back by itself.
        rig.mac.borrow_mut().granted = true;
        rig.mac.borrow_mut().broken = false;
        assert_eq!(rig.run(31), [ACTIVE], "{case}");
    }
    assert!(
        taps.iter().all(|(_, taps)| *taps <= 50),
        "in ten minutes: {taps:?}"
    );
}

#[test]
fn a_change_is_looked_at_soon_again_after_a_storm_of_them() {
    // At every moment between two slow retries, so that none of them helps.
    for quiet in 60..60 + SLOW_RETRY.as_secs() {
        let mut rig = rig_with_a_new_permission(Before::Stale, false);
        rig.mac.borrow_mut().granted = false;
        rig.mac.borrow_mut().restless = true;
        rig.run(600);
        rig.mac.borrow_mut().restless = false;
        rig.run(quiet);
        rig.grant(true);
        assert_eq!(rig.run(2), [ACTIVE], "after {quiet} seconds");
    }
}

#[test]
fn changes_in_other_apps_do_not_put_off_a_failure() {
    let mut rig = rig_with_a_new_permission(Before::TakenAway, true);
    rig.mac.borrow_mut().restless = true;
    rig.mac.borrow_mut().broken = true;
    assert_eq!(rig.run(10), [FAILED]);
}

#[test]
fn waiting_for_a_permission_that_macos_denies_never_asks_for_a_tap() {
    for restless in [true, false] {
        let mut rig = Rig::new(false);
        rig.mac.borrow_mut().restless = restless;
        assert_eq!(rig.run(600), [NO_PERMISSION]);
        assert_eq!(rig.mac.borrow().taps, 0);
    }
}

#[test]
fn a_change_in_another_app_brings_no_haste_to_a_shortcut_that_failed() {
    let mut rig = Rig::new(true);
    rig.mac.borrow_mut().broken = true;
    assert_eq!(rig.run(5), [FAILED]);
    rig.mac.borrow_mut().connections = 0;
    rig.mac.borrow_mut().announced = true;
    assert_eq!(rig.run(20), []);
    assert_eq!(
        rig.mac.borrow().connections,
        2,
        "every change gets two looks"
    );
}

#[test]
fn a_permission_that_only_seems_to_be_back_does_not_bring_haste_for_long() {
    let mut rig = rig_with_a_new_permission(Before::Stale, true);
    rig.mac.borrow_mut().granted = false;
    assert_eq!(rig.run(600), [], "the notice of the permission stays");
    let connections = rig.mac.borrow().connections;
    assert!(connections <= 27, "{connections} in ten minutes");
}

#[test]
fn a_permission_taken_away_is_noticed_without_asking_again() {
    for stale in [true, false] {
        let mut rig = Rig::new(true);
        rig.run(60);
        rig.mac.borrow_mut().stale = stale;
        rig.grant(false);
        assert_eq!(rig.run(2), [NO_PERMISSION], "stale: {stale}");
        assert!(!rig.mac.borrow().connected, "it must leave the keyboard");
        assert_eq!(rig.run(600), []);
        assert_eq!(rig.mac.borrow().asked, 0);

        rig.grant(true);
        assert_eq!(rig.run(2), [ACTIVE], "stale: {stale}");
    }
}

#[test]
fn a_change_that_macos_applies_a_moment_later_is_noticed() {
    let mut rig = Rig::new(true);
    rig.run(60);
    rig.mac.borrow_mut().announced = true;
    assert_eq!(rig.run(1), []);
    rig.mac.borrow_mut().granted = false;
    assert_eq!(rig.run(2), [NO_PERMISSION]);
}

#[test]
fn a_change_in_the_permissions_of_another_app_changes_nothing() {
    let mut rig = Rig::new(true);
    rig.run(1);
    rig.grant(true);
    assert_eq!(rig.run(60), []);
    assert_eq!(rig.mac.borrow().connections, 1);
}

#[test]
fn waiting_with_a_stale_answer_rarely_bothers_macos() {
    let mut rig = Rig::new(true);
    rig.run(1);
    rig.mac.borrow_mut().stale = true;
    rig.grant(false);
    rig.run(600);
    let connections = rig.mac.borrow().connections;
    assert!(connections <= 25, "{connections} in ten minutes");
}

#[test]
fn a_shortcut_that_cannot_start_says_so_once_and_recovers() {
    let mut rig = Rig::new(true);
    rig.mac.borrow_mut().broken = true;
    assert_eq!(rig.run(600), [FAILED]);
    assert_eq!(rig.mac.borrow().asked, 0);
    let connections = rig.mac.borrow().connections;
    assert!(connections <= 25, "{connections} in ten minutes");

    rig.mac.borrow_mut().broken = false;
    assert_eq!(rig.run(31), [ACTIVE]);
}

#[test]
fn a_listener_that_dies_is_replaced() {
    let mut rig = Rig::new(true);
    rig.run(1);
    rig.mac.borrow_mut().dies = true;
    assert_eq!(rig.run(31), [FAILED, ACTIVE]);
}

#[test]
fn a_listener_that_dies_for_lack_of_permission_is_not_a_failure() {
    let mut rig = Rig::new(true);
    rig.run(1);
    rig.mac.borrow_mut().dies = true;
    rig.mac.borrow_mut().granted = false;
    assert_eq!(rig.run(1), [NO_PERMISSION]);
}

#[test]
fn a_shortcut_held_while_the_permission_goes_away_is_not_stuck_afterwards() {
    let mut rig = Rig::new(true);
    rig.run(1);
    rig.press();
    assert_eq!(rig.run(1), [DOWN]);
    rig.grant(false);
    rig.run(2);
    rig.grant(true);
    rig.run(2);
    rig.press();
    assert_eq!(rig.run(1), [DOWN]);
}

#[test]
fn the_log_follows_the_shortcut_and_never_what_is_typed() {
    logs::capture();
    let mut rig = Rig::new(false);
    rig.run(1);
    rig.grant(true);
    rig.run(1);
    rig.press();
    rig.key(CMD | OPT, Key::K);
    rig.release();
    rig.key(Modifiers::empty(), Key::Escape);
    rig.key(Modifiers::SHIFT_LEFT, Key::S);
    rig.run(1);
    rig.grant(false);
    rig.run(1);
    rig.grant(true);
    rig.mac.borrow_mut().broken = true;
    rig.run(1);

    // Everything this module may ever say. Tests that run at the same time
    // only add lines of the same kind.
    let explained = format!(
        "the shortcut does not work: Failed to create event tap: {REFUSED_AFTER_COMING_BACK}"
    );
    let allowed = [
        "the shortcut is active",
        "the shortcut waits for the Accessibility permission",
        "the Accessibility permission was taken away",
        "the shortcut does not work: Failed to create event tap: no tap",
        "the shortcut does not work: Event loop not running",
        "shortcut pressed",
        "shortcut released",
        &explained,
    ];
    let logs = logs::captured();
    let said: Vec<_> = logs
        .lines()
        .filter_map(|line| line.strip_prefix("talkmeter::hotkey"))
        .map(|line| line.split_once(' ').expect("a target and a message").1)
        .collect();
    for line in &said {
        assert!(allowed.contains(line), "unexpected: {line:?}");
    }
    for expected in [allowed[0], allowed[1], allowed[2], allowed[5], allowed[6]] {
        assert!(said.contains(&expected), "missing: {expected:?}");
    }
}

#[test]
fn retries_never_leave_a_second_listener_behind() {
    // The fake Mac refuses a connection while there is another one.
    let mut rig = Rig::new(true);
    rig.mac.borrow_mut().broken = true;
    rig.run(300);
    rig.mac.borrow_mut().broken = false;
    assert_eq!(rig.run(31), [ACTIVE]);
    let connections = rig.mac.borrow().connections;
    rig.run(300);
    assert_eq!(rig.mac.borrow().connections, connections);

    for _ in 0..3 {
        rig.mac.borrow_mut().dies = true;
        assert_eq!(rig.run(31), [FAILED, ACTIVE]);
        rig.grant(false);
        assert_eq!(rig.run(31), [NO_PERMISSION]);
        rig.grant(true);
        assert_eq!(rig.run(2), [ACTIVE]);
    }
}
