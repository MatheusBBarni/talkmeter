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

/// A Mac whose permission the test controls. Its clock only moves when
/// somebody waits.
struct Mac {
    now: Instant,
    granted: bool,
    /// macOS still tells the app that it has the permission it lost.
    stale: bool,
    /// The tap cannot be created, permission or not.
    broken: bool,
    announced: bool,
    connected: bool,
    connections: u32,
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
        self.0.borrow_mut().now += time;
    }

    fn connect(&mut self) -> handy_keys::Result<()> {
        let mut mac = self.0.borrow_mut();
        assert!(!mac.connected, "two listeners at once");
        mac.connections += 1;
        if !mac.granted && !mac.stale {
            return Err(Error::AccessibilityNotGranted);
        }
        if !mac.granted || mac.broken {
            return Err(Error::EventTapCreationFailed("no tap".into()));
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
            announced: false,
            connected: false,
            connections: 0,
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
    let allowed = [
        "the shortcut is active",
        "the shortcut waits for the Accessibility permission",
        "the Accessibility permission was taken away",
        "the shortcut does not work: Failed to create event tap: no tap",
        "the shortcut does not work: Event loop not running",
        "shortcut pressed",
        "shortcut released",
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
