//! Lays out the settings window in every state with the real system font,
//! without opening a window, and checks that everything fits.
//!
//! With `TALKMETER_CAPTURES=<folder>` it also draws the states on the GPU and
//! saves one PNG per state and appearance.
//!
//! The keys are made up, and the keychain and the clipboard are in memory.
//! See `overlay_render.rs` for why it has its own `main`.

use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::{Arc, Mutex},
};

use futures::{FutureExt, future::BoxFuture};
use gpui::{
    AnyWindowHandle, App, AppContext, ClipboardItem, Entity, HeadlessAppContext, KeyUpEvent,
    Keystroke, Pixels, PlatformInput, Window, div, prelude::*, px,
};
use talkmeter::{
    app::{
        api_key_form::{ApiKeyForm, Reason},
        settings_window::{self, PADDING, SIZE, SettingsView},
        theme::Theme,
    },
    core::balance::Balance,
    providers::{ApiKey, KeyCheck, KeyStore, KeyStoreError, SavedKey},
};

const FAKE: &str = "fake-key-not-real-1234";

struct State {
    name: &'static str,
    saved: bool,
    /// The keychain refuses to save.
    refuses: bool,
    reason: Reason,
    /// What the test of the key answers, or `None` to never answer.
    answer: Option<KeyCheck>,
    /// Keys pressed one after the other once the window is open.
    keys: &'static [&'static str],
}

fn main() {
    let captures = std::env::var_os("TALKMETER_CAPTURES").map(PathBuf::from);
    let text_system = gpui_platform::current_platform(true).text_system();
    let draws = captures.is_some();
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(()), move || {
        if draws {
            gpui_platform::current_headless_renderer()
        } else {
            Ok(None)
        }
    });
    cx.update(|cx| {
        settings_window::bind_keys(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(FAKE.into()));
    });

    let states = states();
    let room = SIZE.height - PADDING * 2.;
    for state in &states {
        let height = height_of(&mut cx, state);
        assert!(height > px(0.), "{}: nothing was laid out", state.name);
        assert!(
            height <= room,
            "{} needs {height} and has {room}",
            state.name
        );
    }
    println!("everything fits in {} states", states.len());

    let Some(folder) = captures else { return };
    std::fs::create_dir_all(&folder).expect("the folder for the captures can be created");
    for state in &states {
        for (appearance, theme) in [("light", Theme::light()), ("dark", Theme::dark())] {
            let window = open(&mut cx, state, |window, cx| {
                let form = form(state, theme, window, cx);
                cx.new(|_| SettingsView::new(form).with_theme(theme))
            });
            let image = cx.capture_screenshot(window).expect("the state is drawn");
            assert!(
                image.pixels().any(|pixel| pixel != image.get_pixel(0, 0)),
                "{} in {appearance} is blank",
                state.name
            );
            let file = folder.join(format!("{}-{appearance}.png", state.name));
            image.save(&file).expect("the capture is saved");
        }
    }
    println!("saved {} captures", states.len() * 2);
}

/// How tall the form wants to be, given the width of the window.
fn height_of(cx: &mut HeadlessAppContext, state: &State) -> Pixels {
    let height = Rc::new(Cell::new(px(0.)));
    let measured = height.clone();
    open(cx, state, |window, cx| {
        let form = form(state, Theme::light(), window, cx);
        cx.new(|_| Measured { form, height })
    });
    measured.get()
}

struct Measured {
    form: Entity<ApiKeyForm>,
    height: Rc<Cell<Pixels>>,
}

impl Render for Measured {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let height = self.height.clone();
        // With room to spare, so that nothing is squeezed to fit.
        div().h(SIZE.height * 4.).child(
            div()
                .w(SIZE.width - PADDING * 2.)
                .on_children_prepainted(move |children, _, _| {
                    height.set(children.first().map_or(px(0.), |form| form.size.height));
                })
                .child(self.form.clone()),
        )
    }
}

fn form(state: &State, theme: Theme, window: &mut Window, cx: &mut App) -> Entity<ApiKeyForm> {
    let store = Arc::new(FakeStore {
        key: Mutex::new(state.saved.then(|| ApiKey::new(FAKE).expect("it is valid"))),
        refuses: state.refuses,
        answer: state.answer,
    });
    cx.new(|cx| ApiKeyForm::new(store, state.reason, window, cx).with_theme(theme, cx))
}

fn open<V: Render + 'static>(
    cx: &mut HeadlessAppContext,
    state: &State,
    root: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> AnyWindowHandle {
    let window: AnyWindowHandle = cx
        .open_window(SIZE, root)
        .expect("a window with no screen opens")
        .into();
    cx.run_until_parked();
    for key in state.keys {
        let keystroke = Keystroke::parse(key).expect("it is a key");
        cx.update_window(window, |_, window, cx| {
            window.dispatch_keystroke(keystroke.clone(), cx);
            // A focused button is clicked when the key goes up.
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        })
        .expect("the window is open");
        cx.run_until_parked();
    }
    window
}

fn states() -> Vec<State> {
    let state = |name, saved, reason, keys| State {
        name,
        saved,
        refuses: false,
        reason,
        answer: None,
        keys,
    };
    let tested = |name, answer| State {
        name,
        saved: true,
        refuses: false,
        reason: Reason::Settings,
        answer: Some(answer),
        // The focus starts on "Test key".
        keys: &["enter"],
    };
    let balance = Balance {
        used: 0,
        limit: 12_345_678,
        renews_at: None,
    };
    vec![
        state("empty", false, Reason::Settings, &[]),
        state("missing", false, Reason::KeyMissing, &[]),
        state("typed", false, Reason::Settings, &["cmd-v"]),
        State {
            answer: Some(KeyCheck::Invalid),
            // From the field to "Save" and then "Test key".
            ..state(
                "typed-rejected",
                false,
                Reason::Settings,
                &["cmd-v", "tab", "tab", "enter"],
            )
        },
        State {
            refuses: true,
            ..state(
                "typed-keychain-refused",
                false,
                Reason::Settings,
                &["cmd-v", "enter"],
            )
        },
        state("saved", true, Reason::Settings, &[]),
        state("just-saved", false, Reason::Settings, &["cmd-v", "enter"]),
        state("rejected", true, Reason::KeyRejected, &[]),
        state("cannot-transcribe", true, Reason::KeyCannotTranscribe, &[]),
        state("testing", true, Reason::Settings, &["enter"]),
        state("removal", true, Reason::Settings, &["tab", "tab", "enter"]),
        tested("tested-valid", KeyCheck::Valid { balance }),
        tested("tested-no-balance", KeyCheck::ValidWithoutBalance),
        tested("tested-invalid", KeyCheck::Invalid),
        tested("tested-network-blocked", KeyCheck::NetworkBlocked),
        tested("tested-offline", KeyCheck::Offline),
        tested("tested-service-down", KeyCheck::ServiceDown),
        tested("tested-rate-limited", KeyCheck::RateLimited),
        tested("tested-unexpected", KeyCheck::Unexpected),
        tested("tested-no-key", KeyCheck::NoKey),
        tested("tested-keychain-failed", KeyCheck::KeychainFailed),
    ]
}

struct FakeStore {
    key: Mutex<Option<ApiKey>>,
    refuses: bool,
    answer: Option<KeyCheck>,
}

impl KeyStore for FakeStore {
    fn saved(&self) -> Result<Option<SavedKey>, KeyStoreError> {
        let key = self.key.lock().unwrap();
        Ok(key.as_ref().map(|key| SavedKey { last4: key.last4() }))
    }

    fn save(&self, key: ApiKey) -> Result<SavedKey, KeyStoreError> {
        if self.refuses {
            return Err(KeyStoreError);
        }
        let last4 = key.last4();
        *self.key.lock().unwrap() = Some(key);
        Ok(SavedKey { last4 })
    }

    fn remove(&self) -> Result<(), KeyStoreError> {
        *self.key.lock().unwrap() = None;
        Ok(())
    }

    fn check(&self, _: Option<ApiKey>) -> BoxFuture<'static, KeyCheck> {
        match self.answer {
            Some(answer) => async move { answer }.boxed(),
            None => futures::future::pending().boxed(),
        }
    }
}
