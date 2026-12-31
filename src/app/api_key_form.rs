//! Pastes, saves, tests, replaces and removes the API key.
//!
//! The settings use it now, and the first run will use the same one.
//! A saved key never comes back here: the store only tells how it ends.

use std::{future::Future, sync::Arc};

use gpui::{
    AnyElement, App, ClickEvent, Context, Div, Entity, FocusHandle, Focusable, FontWeight,
    KeyBinding, Role, SharedString, Stateful, Subscription, Task, Window, actions, div, point,
    prelude::*, px, text,
};

use super::{
    content::Tone,
    control::Control,
    secret_field::{self, SecretField, SecretFieldColors, SecretFieldEvent},
    strings::{self, Notice},
    theme::Theme,
};
use crate::{
    core::machine::KeyProblem,
    providers::{ApiKey, KeyCheck, KeyStore, KeyStoreError, SavedKey},
};

const CONTEXT: &str = "ApiKeyForm";

actions!(api_key_form, [Cancel, FocusNext, FocusPrevious]);

/// Call it once, when the app starts.
pub fn bind_keys(cx: &mut App) {
    secret_field::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("escape", Cancel, Some(CONTEXT)),
        KeyBinding::new("tab", FocusNext, Some(CONTEXT)),
        KeyBinding::new("shift-tab", FocusPrevious, Some(CONTEXT)),
    ]);
}

/// Why the form is on screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The user opened it.
    Settings,
    /// The user tried to dictate with no key.
    KeyMissing,
    /// ElevenLabs refused the saved key during a dictation.
    KeyRejected,
    /// The saved key works, but may not transcribe.
    KeyCannotTranscribe,
}

/// `None` is the user opening the settings.
impl From<Option<KeyProblem>> for Reason {
    fn from(problem: Option<KeyProblem>) -> Self {
        match problem {
            None => Self::Settings,
            Some(KeyProblem::Missing) => Self::KeyMissing,
            Some(KeyProblem::Rejected) => Self::KeyRejected,
            Some(KeyProblem::CannotTranscribe) => Self::KeyCannotTranscribe,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Stored {
    /// The keychain did not answer yet.
    Loading,
    Nothing,
    Key(SavedKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Saving,
    Testing,
    Removing,
}

pub struct ApiKeyForm {
    store: Arc<dyn KeyStore>,
    stored: Stored,
    field: Entity<SecretField>,
    /// The user is typing a key to take the place of the saved one.
    replacing: bool,
    confirming_removal: bool,
    /// One thing at a time. Dropping the task stops caring about its answer.
    work: Option<(Work, Task<()>)>,
    /// Dropped by any work, whose answer is newer.
    loading: Option<Task<()>>,
    notice: Option<(Tone, Notice)>,
    test_button: FocusHandle,
    keep_button: FocusHandle,
    theme: Option<Theme>,
    _field_events: Subscription,
}

impl Focusable for ApiKeyForm {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.confirming_removal {
            self.keep_button.clone()
        } else if self.shows_field() {
            self.field.focus_handle(cx)
        } else {
            self.test_button.clone()
        }
    }
}

impl ApiKeyForm {
    pub fn new(
        store: Arc<dyn KeyStore>,
        reason: Reason,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let colors = field_colors(&Theme::of(window.appearance()));
        let field = cx
            .new(|cx| SecretField::new(strings::API_KEY, strings::API_KEY_PLACEHOLDER, colors, cx));
        let field_events = cx.subscribe_in(&field, window, |form, _, event, window, cx| {
            match event {
                // What we said was about the text that was there before.
                SecretFieldEvent::Changed => {
                    form.notice = None;
                    cx.notify();
                }
                SecretFieldEvent::Submitted => form.save(window, cx),
            }
        });
        let mut form = Self {
            store,
            stored: Stored::Loading,
            field,
            replacing: false,
            confirming_removal: false,
            work: None,
            loading: None,
            notice: None,
            test_button: cx.focus_handle().tab_stop(true),
            keep_button: cx.focus_handle().tab_stop(true),
            theme: None,
            _field_events: field_events,
        };
        form.ask(reason, window, cx);
        form
    }

    /// Ignores the appearance of the system. Captures use it.
    pub fn with_theme(mut self, theme: Theme, cx: &mut Context<Self>) -> Self {
        self.theme = Some(theme);
        self.field
            .update(cx, |field, _| field.set_colors(field_colors(&theme)));
        self
    }

    /// Tells why the form is here and puts the caret where the answer goes.
    ///
    /// Call it again when the form is already open. It asks the keychain once
    /// more, because the key may have changed outside of the app.
    pub fn ask(&mut self, reason: Reason, window: &mut Window, cx: &mut Context<Self>) {
        // Never interrupts what the user is already doing.
        if self.work.is_none() {
            match reason {
                Reason::Settings => {}
                Reason::KeyMissing => {
                    self.confirming_removal = false;
                    self.notice = Some((Tone::Notice, strings::key_missing()));
                }
                Reason::KeyRejected => {
                    self.replacing = true;
                    self.confirming_removal = false;
                    self.notice = Some((Tone::Problem, strings::key_check(KeyCheck::Invalid)));
                }
                // The user may fix the same key on ElevenLabs, so it stays there
                // to be tested again.
                Reason::KeyCannotTranscribe => {
                    self.confirming_removal = false;
                    self.notice = Some((Tone::Problem, strings::key_cannot_transcribe()));
                }
            }
            self.load(reason, window, cx);
        }
        self.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn load(&mut self, reason: Reason, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.clone();
        let saved = cx.background_spawn(async move { store.saved() });
        self.loading = Some(cx.spawn_in(window, async move |form, cx| {
            let saved = saved.await;
            // An error only means that the window was closed.
            let _ = form.update_in(cx, |form, window, cx| {
                match saved {
                    Ok(Some(key)) => form.stored = Stored::Key(key),
                    Ok(None) => form.forget_saved_key(),
                    Err(KeyStoreError) => {
                        if form.stored == Stored::Loading {
                            form.stored = Stored::Nothing;
                        }
                        form.notice = Some((Tone::Problem, strings::keychain_failed()));
                    }
                }
                // Another app may have saved a key since the dictation failed.
                if reason == Reason::KeyMissing && matches!(form.stored, Stored::Key(_)) {
                    form.notice = None;
                }
                form.focus_handle(cx).focus(window, cx);
                cx.notify();
            });
        }));
    }

    fn forget_saved_key(&mut self) {
        self.stored = Stored::Nothing;
        self.replacing = false;
        self.confirming_removal = false;
    }

    fn shows_field(&self) -> bool {
        self.replacing || !matches!(self.stored, Stored::Key(_))
    }

    fn is_doing(&self, work: Work) -> bool {
        self.work.as_ref().is_some_and(|(doing, _)| *doing == work)
    }

    /// The key in the field, or `None` after telling what is wrong with it.
    ///
    /// Nothing typed is not a mistake, so there is nothing to tell.
    fn typed_key(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<ApiKey> {
        if self.field.read(cx).is_blank() {
            return None;
        }
        let key = ApiKey::new(self.field.read(cx).secret().as_str());
        if key.is_none() {
            self.notice = Some((Tone::Problem, strings::not_a_key()));
            self.field.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
        key
    }

    /// Runs `work` away from the UI thread, unless something is running already.
    fn start<R: 'static>(
        &mut self,
        work: Work,
        result: impl Future<Output = R> + 'static,
        finish: impl FnOnce(&mut Self, R, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.loading = None;
        self.field
            .update(cx, |field, cx| field.set_disabled(true, cx));
        let task = cx.spawn_in(window, async move |form, cx| {
            let result = result.await;
            // An error only means that the window was closed.
            let _ = form.update_in(cx, |form, window, cx| {
                form.work = None;
                form.field
                    .update(cx, |field, cx| field.set_disabled(false, cx));
                finish(form, result, window, cx);
                cx.notify();
            });
        });
        self.work = Some((work, task));
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() || self.stored == Stored::Loading {
            return;
        }
        let Some(key) = self.typed_key(window, cx) else {
            return;
        };
        let store = self.store.clone();
        let saved = cx.background_spawn(async move { store.save(key) });
        self.start(
            Work::Saving,
            saved,
            |form, saved, window, cx| match saved {
                Ok(key) => {
                    form.stored = Stored::Key(key);
                    form.replacing = false;
                    form.field.update(cx, |field, cx| field.clear(cx));
                    form.notice = Some((Tone::Done, strings::key_saved()));
                    form.test_button.focus(window, cx);
                }
                Err(KeyStoreError) => {
                    form.notice = Some((Tone::Problem, strings::keychain_failed()));
                }
            },
            window,
            cx,
        );
    }

    fn test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() || self.stored == Stored::Loading {
            return;
        }
        let key = if self.shows_field() {
            let Some(key) = self.typed_key(window, cx) else {
                return;
            };
            Some(key)
        } else {
            None
        };
        let check = cx.background_spawn(self.store.check(key));
        self.start(
            Work::Testing,
            check,
            |form, check, window, cx| {
                form.notice = Some((tone_of(check), strings::key_check(check)));
                if check == KeyCheck::NoKey {
                    form.forget_saved_key();
                    form.focus_handle(cx).focus(window, cx);
                }
            },
            window,
            cx,
        );
    }

    fn replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_none() {
            self.replacing = true;
            self.notice = None;
            self.field.focus_handle(cx).focus(window, cx);
            cx.notify();
        }
    }

    fn ask_to_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_none() {
            self.confirming_removal = true;
            self.notice = None;
            // Enter must not remove the key right after asking.
            self.keep_button.focus(window, cx);
            cx.notify();
        }
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_some() {
            return;
        }
        let store = self.store.clone();
        let removed = cx.background_spawn(async move { store.remove() });
        self.start(
            Work::Removing,
            removed,
            |form, removed, window, cx| {
                form.confirming_removal = false;
                form.notice = Some(match removed {
                    Ok(()) => {
                        form.forget_saved_key();
                        (Tone::Notice, strings::key_removed())
                    }
                    Err(KeyStoreError) => (Tone::Problem, strings::keychain_failed()),
                });
                form.focus_handle(cx).focus(window, cx);
            },
            window,
            cx,
        );
    }

    /// Goes back to the saved key, if there is one.
    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.work.is_none() && matches!(self.stored, Stored::Key(_)) {
            self.replacing = false;
            self.confirming_removal = false;
            self.notice = None;
            self.field.update(cx, |field, cx| field.clear(cx));
            self.test_button.focus(window, cx);
            cx.notify();
        }
    }

    fn buttons(&self, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let row = div().flex().items_center().gap(px(8.));
        let busy = self.work.is_some() || self.stored == Stored::Loading;
        let nothing_typed = self.shows_field() && self.field.read(cx).is_blank();
        let button = |id, label, look, disabled| button(id, label, look, disabled, theme);
        let test = || {
            let label = if self.is_doing(Work::Testing) {
                strings::TESTING_KEY
            } else {
                strings::TEST_KEY
            };
            let disabled = busy || nothing_typed;
            Control::new(
                button("test-key", label, Look::Plain, disabled).track_focus(&self.test_button),
                disabled,
                cx.listener(|form, _: &ClickEvent, window, cx| form.test(window, cx)),
            )
        };
        if self.confirming_removal {
            let label = if self.is_doing(Work::Removing) {
                strings::REMOVING
            } else {
                strings::REMOVE
            };
            return row
                .child(Control::new(
                    button("keep-key", strings::KEEP_KEY, Look::Plain, busy)
                        .track_focus(&self.keep_button),
                    busy,
                    cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                ))
                .child(Control::new(
                    button("confirm-removal", label, Look::Danger, busy),
                    busy,
                    cx.listener(|form, _, window, cx| form.remove(window, cx)),
                ));
        }
        if self.shows_field() {
            let label = if self.is_doing(Work::Saving) {
                strings::SAVING
            } else {
                strings::SAVE
            };
            let disabled = busy || nothing_typed;
            return row
                .child(Control::new(
                    button("save-key", label, Look::Main, disabled),
                    disabled,
                    cx.listener(|form, _, window, cx| form.save(window, cx)),
                ))
                .child(test())
                .when(matches!(self.stored, Stored::Key(_)), |row| {
                    row.child(Control::new(
                        button("cancel", strings::CANCEL, Look::Plain, busy),
                        busy,
                        cx.listener(|form, _, window, cx| form.cancel(window, cx)),
                    ))
                });
        }
        row.child(test())
            .child(Control::new(
                button("replace-key", strings::REPLACE, Look::Plain, busy),
                busy,
                cx.listener(|form, _, window, cx| form.replace(window, cx)),
            ))
            .child(Control::new(
                button("remove-key", strings::REMOVE, Look::Plain, busy),
                busy,
                cx.listener(|form, _, window, cx| form.ask_to_remove(window, cx)),
            ))
    }
}

fn tone_of(check: KeyCheck) -> Tone {
    match check {
        KeyCheck::Valid { .. } => Tone::Done,
        KeyCheck::Invalid | KeyCheck::KeychainFailed => Tone::Problem,
        // None of these says that the key is wrong.
        KeyCheck::ValidWithoutBalance
        | KeyCheck::NetworkBlocked
        | KeyCheck::Offline
        | KeyCheck::ServiceDown
        | KeyCheck::RateLimited
        | KeyCheck::NoKey
        | KeyCheck::Unexpected => Tone::Notice,
    }
}

fn field_colors(theme: &Theme) -> SecretFieldColors {
    SecretFieldColors {
        text: theme.text,
        placeholder: theme.muted_text,
        background: theme.field,
        border: theme.border,
        focus: theme.accent,
        selection: theme.selection,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Main,
    Plain,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ButtonColors {
    background: gpui::Rgba,
    hover: gpui::Rgba,
    pressed: gpui::Rgba,
    text: gpui::Rgba,
}

impl ButtonColors {
    fn of(look: Look, disabled: bool, theme: &Theme) -> Self {
        let plain = Self {
            background: theme.button,
            hover: theme.button_hover,
            pressed: theme.button_pressed,
            text: theme.text,
        };
        match look {
            // The light text would fade into the color, and gray reads as "off".
            Look::Main if disabled => plain,
            Look::Main => Self {
                background: theme.accent,
                hover: theme.accent_hover,
                pressed: theme.accent_pressed,
                text: theme.on_accent,
            },
            Look::Plain => plain,
            Look::Danger => Self {
                text: theme.tone(Tone::Problem),
                ..plain
            },
        }
    }
}

fn button(
    id: &'static str,
    label: &'static str,
    look: Look,
    disabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let ButtonColors {
        background,
        hover,
        pressed,
        text,
    } = ButtonColors::of(look, disabled, theme);
    let ring = theme.accent;
    let gap = theme.background;
    div()
        .id(id)
        .debug_selector(|| id.into())
        .role(Role::Button)
        .aria_label(label)
        .focusable()
        .tab_stop(true)
        .flex()
        .items_center()
        .justify_center()
        .h(px(28.))
        .px(px(14.))
        .rounded(px(7.))
        .bg(background)
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text)
        .whitespace_nowrap()
        .focus_visible(move |style| {
            // A gap and then a ring, to be seen on a button of the same color.
            style.shadow(vec![shadow(ring, 4.), shadow(gap, 2.)])
        })
        .map(|button| {
            if disabled {
                button.opacity(0.5)
            } else {
                button
                    .hover(move |style| style.bg(hover))
                    .active(move |style| style.bg(pressed))
            }
        })
        .child(label)
}

fn shadow(color: gpui::Rgba, spread: f32) -> gpui::BoxShadow {
    gpui::BoxShadow {
        color: color.into(),
        offset: point(px(0.), px(0.)),
        blur_radius: px(0.),
        spread_radius: px(spread),
        inset: false,
    }
}

fn notice_box(tone: Tone, notice: &Notice, theme: &Theme) -> AnyElement {
    div()
        .id("notice")
        .debug_selector(|| "notice".into())
        .role(Role::Status)
        .aria_label(format!("{}. {}", notice.title, notice.detail))
        .flex()
        .gap(px(10.))
        .child(
            div()
                .flex_none()
                .mt(px(6.))
                .size(px(8.))
                .rounded_full()
                .bg(theme.tone(tone)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(notice.title))
                .child(
                    div()
                        .text_color(theme.muted_text)
                        .child(SharedString::from(notice.detail.clone())),
                ),
        )
        .into_any_element()
}

impl Render for ApiKeyForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme.unwrap_or_else(|| Theme::of(window.appearance()));
        self.field
            .update(cx, |field, _| field.set_colors(field_colors(&theme)));
        let accent = theme.accent;
        let what_is_there: AnyElement = match &self.stored {
            _ if self.confirming_removal => div()
                .child(text!(strings::REMOVE_QUESTION))
                .into_any_element(),
            Stored::Key(key) if !self.replacing => div()
                .debug_selector(|| "saved-key".into())
                .child(text!(strings::saved_key(key.last4.as_deref())))
                .into_any_element(),
            _ => self.field.clone().into_any_element(),
        };
        div()
            .key_context(CONTEXT)
            .on_action(cx.listener(|form, _: &Cancel, window, cx| form.cancel(window, cx)))
            .on_action(|_: &FocusNext, window, cx| window.focus_next(cx))
            .on_action(|_: &FocusPrevious, window, cx| window.focus_prev(cx))
            .flex()
            .flex_col()
            .gap(px(12.))
            .text_color(theme.text)
            .text_size(px(13.))
            .line_height(px(18.))
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(text!(strings::API_KEY)),
            )
            .child(
                div()
                    .text_color(theme.muted_text)
                    .child(text!(strings::AUDIO_NOTICE)),
            )
            .child(
                // As tall as the field, so nothing moves when it comes and goes.
                div().h(px(32.)).flex().items_center().child(what_is_there),
            )
            .child(self.buttons(&theme, cx))
            .children(
                self.notice
                    .as_ref()
                    .map(|(tone, notice)| notice_box(*tone, notice, &theme)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("create-key")
                            .debug_selector(|| "create-key".into())
                            .role(Role::Link)
                            .aria_label(strings::CREATE_KEY)
                            .focusable()
                            .tab_stop(true)
                            .rounded(px(3.))
                            .cursor_pointer()
                            .text_color(theme.accent)
                            .underline()
                            .focus_visible(move |style| {
                                style.shadow(vec![shadow(accent, 2.)]).bg(theme.background)
                            })
                            .on_click(|_, _, cx| cx.open_url(strings::CREATE_KEY_URL))
                            .child(strings::CREATE_KEY),
                    )
                    .child(
                        div()
                            .text_color(theme.muted_text)
                            .child(text!(strings::KEYCHAIN_NOTICE)),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::VecDeque,
        sync::Mutex,
        sync::atomic::{AtomicBool, Ordering},
    };

    use futures::{FutureExt, channel::oneshot, future::BoxFuture};
    use gpui::{
        ClipboardItem, KeyUpEvent, Keystroke, Modifiers, TestAppContext, VisualTestContext, size,
    };
    use serde_json::Value;

    use super::*;
    use crate::core::balance::Balance;

    const FAKE: &str = "fake-key-not-real-1234";
    const OTHER_FAKE: &str = "another-fake-key-5678";
    const BALANCE: Balance = Balance {
        used: 0,
        limit: 100,
        renews_at: None,
    };

    /// A keychain in memory. Each test of a key waits for `answer`.
    #[derive(Default)]
    struct FakeStore {
        key: Mutex<Option<ApiKey>>,
        broken: AtomicBool,
        checks: Mutex<Vec<Option<ApiKey>>>,
        waiting: Mutex<VecDeque<oneshot::Sender<KeyCheck>>>,
    }

    impl FakeStore {
        fn with(key: &str) -> Arc<Self> {
            let store = Self::default();
            *store.key.lock().unwrap() = ApiKey::new(key);
            Arc::new(store)
        }

        fn key(&self) -> Option<ApiKey> {
            self.key.lock().unwrap().clone()
        }

        fn checks(&self) -> Vec<Option<ApiKey>> {
            self.checks.lock().unwrap().clone()
        }

        fn answer(&self, check: KeyCheck) {
            let sender = self.waiting.lock().unwrap().pop_front();
            sender.expect("a key is being tested").send(check).unwrap();
        }

        fn ready(&self) -> Result<(), KeyStoreError> {
            if self.broken.load(Ordering::Relaxed) {
                return Err(KeyStoreError);
            }
            Ok(())
        }
    }

    impl KeyStore for FakeStore {
        fn saved(&self) -> Result<Option<SavedKey>, KeyStoreError> {
            self.ready()?;
            Ok(self.key().map(|key| SavedKey { last4: key.last4() }))
        }

        fn save(&self, key: ApiKey) -> Result<SavedKey, KeyStoreError> {
            self.ready()?;
            let last4 = key.last4();
            *self.key.lock().unwrap() = Some(key);
            Ok(SavedKey { last4 })
        }

        fn remove(&self) -> Result<(), KeyStoreError> {
            self.ready()?;
            *self.key.lock().unwrap() = None;
            Ok(())
        }

        fn check(&self, key: Option<ApiKey>) -> BoxFuture<'static, KeyCheck> {
            let (sender, answer) = oneshot::channel();
            self.checks.lock().unwrap().push(key);
            self.waiting.lock().unwrap().push_back(sender);
            async move { answer.await.expect("the test answers") }.boxed()
        }
    }

    struct Form<'a> {
        store: Arc<FakeStore>,
        form: Entity<ApiKeyForm>,
        cx: &'a mut VisualTestContext,
    }

    impl Form<'_> {
        fn click(&mut self, id: &'static str) {
            let button = self
                .cx
                .debug_bounds(id)
                .unwrap_or_else(|| panic!("no {id}"));
            self.cx.simulate_click(button.center(), Modifiers::none());
            self.cx.run_until_parked();
        }

        fn has(&mut self, id: &'static str) -> bool {
            self.cx.debug_bounds(id).is_some()
        }

        /// Whether a screen reader can press the button with this name.
        fn is_on(&mut self, name: &str) -> bool {
            fn find<'a>(tree: &'a Value, name: &str) -> Option<&'a Value> {
                match tree {
                    Value::Object(_) if tree["role"] == "Button" && tree["label"] == name => {
                        Some(tree)
                    }
                    Value::Object(node) => node.values().find_map(|child| find(child, name)),
                    Value::Array(nodes) => nodes.iter().find_map(|child| find(child, name)),
                    _ => None,
                }
            }
            self.cx.run_until_parked();
            let tree = self
                .cx
                .update(|window, _| window.debug_a11y_tree_json())
                .expect("the accessibility tree is on");
            let tree: Value = serde_json::from_str(&tree).unwrap();
            let button = find(&tree, name).unwrap_or_else(|| panic!("no button called {name}"));
            button["on_action"]
                .as_array()
                .is_some_and(|actions| actions.iter().any(|action| action == "Click"))
        }

        fn paste(&mut self, text: &str) {
            self.cx
                .write_to_clipboard(ClipboardItem::new_string(text.into()));
            self.keys("cmd-v");
        }

        fn keys(&mut self, keys: &str) {
            self.cx.simulate_keystrokes(keys);
            self.cx.run_until_parked();
        }

        /// Presses and lets go, which is what clicks a focused button.
        fn press(&mut self, key: &'static str) {
            self.keys(key);
            self.cx.simulate_event(KeyUpEvent {
                keystroke: Keystroke::parse(key).unwrap(),
            });
            self.cx.run_until_parked();
        }

        fn ask(&mut self, reason: Reason) {
            let form = self.form.clone();
            self.cx.update(|window, cx| {
                form.update(cx, |form, cx| form.ask(reason, window, cx));
            });
            self.cx.run_until_parked();
        }

        fn answer(&mut self, check: KeyCheck) {
            self.store.answer(check);
            self.cx.run_until_parked();
        }

        fn notice(&mut self) -> Option<Notice> {
            self.form
                .read_with(self.cx, |form, _| Some(form.notice.clone()?.1))
        }

        fn typed(&mut self) -> String {
            self.form
                .read_with(self.cx, |form, cx| form.field.read(cx).secret().to_string())
        }

        fn field_has_focus(&mut self) -> bool {
            let form = self.form.clone();
            self.cx.update(|window, cx| {
                let focus = form.read(cx).field.focus_handle(cx);
                focus.is_focused(window)
            })
        }
    }

    fn open(store: Arc<FakeStore>, reason: Reason, cx: &mut TestAppContext) -> Form<'_> {
        cx.update(bind_keys);
        let (form, cx) = {
            let store = store.clone();
            cx.add_window_view(move |window, cx| ApiKeyForm::new(store, reason, window, cx))
        };
        cx.simulate_resize(size(px(480.), px(400.)));
        cx.run_until_parked();
        Form { store, form, cx }
    }

    #[gpui::test]
    fn pasting_and_saving_a_key(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        assert!(form.field_has_focus());
        form.paste(FAKE);
        form.click("save-key");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
        assert_eq!(form.notice(), Some(strings::key_saved()));
        assert!(form.has("saved-key"));
        assert!(!form.has("secret-field"), "a saved key has no field");
        assert_eq!(form.typed(), "", "the key does not stay in the field");
        assert_eq!(form.store.checks(), [], "saving does not call ElevenLabs");
    }

    #[gpui::test]
    fn everything_works_with_the_keyboard(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::KeyMissing, cx);
        form.paste(FAKE);
        form.press("enter");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
        assert_eq!(form.store.checks(), [], "one Enter does one thing");
        // The focus goes to "Test key", then "Replace" and "Remove".
        form.press("enter");
        assert_eq!(form.store.checks(), [None]);
        form.answer(KeyCheck::Invalid);
        form.press("tab");
        form.press("space");
        assert!(form.field_has_focus());
        form.press("escape");
        form.press("tab");
        form.press("tab");
        form.press("enter");
        assert!(form.has("confirm-removal"));
        form.press("enter");
        assert!(form.store.key().is_some(), "Enter keeps the key by default");
        assert!(form.has("saved-key"));
        form.press("shift-tab");
        assert!(form.has("saved-key"));
    }

    #[gpui::test]
    fn what_is_not_a_key_is_not_saved_nor_sent(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.paste("two words");
        form.click("test-key");
        assert_eq!(form.notice(), Some(strings::not_a_key()));
        form.click("save-key");
        assert_eq!(form.notice(), Some(strings::not_a_key()));
        assert_eq!(form.store.key(), None);
        assert_eq!(form.store.checks(), []);
        form.paste("x");
        assert_eq!(form.notice(), None, "typing again clears the complaint");
    }

    #[gpui::test]
    fn with_nothing_typed_there_is_nothing_to_save_or_test(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        for typed in ["", "   "] {
            form.cx.simulate_input(typed);
            form.click("save-key");
            form.click("test-key");
            let view = form.form.clone();
            form.cx.update(|window, cx| {
                let focus = view.read(cx).field.focus_handle(cx);
                focus.focus(window, cx);
            });
            form.press("enter");
            assert_eq!(form.notice(), None, "an empty field is not a mistake");
            assert!(form.field_has_focus());
            assert_eq!(form.store.key(), None);
            assert_eq!(form.store.checks(), []);
        }
        form.cx.simulate_input("x");
        form.click("test-key");
        assert_eq!(form.store.checks().len(), 1, "one letter turns them on");
    }

    #[test]
    fn the_main_button_loses_its_color_while_it_is_off() {
        for theme in [Theme::light(), Theme::dark()] {
            let off = ButtonColors::of(Look::Main, true, &theme);
            assert_eq!(off, ButtonColors::of(Look::Plain, true, &theme));
            assert_ne!(off, ButtonColors::of(Look::Main, false, &theme));
        }
    }

    #[gpui::test]
    fn a_button_is_off_while_it_has_nothing_to_do(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.cx.simulate_accessibility_activation();
        for typed in ["", "   "] {
            form.cx.simulate_input(typed);
            assert!(!form.is_on(strings::SAVE), "typed {typed:?}");
            assert!(!form.is_on(strings::TEST_KEY), "typed {typed:?}");
        }
        form.cx.simulate_input("x");
        assert!(form.is_on(strings::SAVE));
        assert!(form.is_on(strings::TEST_KEY));

        form.click("test-key");
        assert!(!form.is_on(strings::SAVE), "one thing at a time");
        assert!(!form.is_on(strings::TESTING_KEY), "one thing at a time");
        form.answer(KeyCheck::Offline);
        assert!(form.is_on(strings::SAVE));
    }

    #[gpui::test]
    fn enter_on_an_empty_field_keeps_what_the_form_was_saying(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::KeyMissing, cx);
        form.press("enter");
        assert_eq!(form.notice(), Some(strings::key_missing()));
    }

    #[gpui::test]
    fn a_typed_key_stays_after_a_test_that_fails(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.paste(FAKE);
        for check in [KeyCheck::Invalid, KeyCheck::Offline] {
            form.click("test-key");
            form.answer(check);
            assert_eq!(form.notice(), Some(strings::key_check(check)));
            assert!(form.has("secret-field"));
            assert_eq!(form.typed(), FAKE, "nobody pastes a key twice");
            assert_eq!(form.store.key(), None, "a test saves nothing");
        }
        form.click("save-key");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
    }

    #[gpui::test]
    fn a_typed_key_stays_when_the_keychain_refuses_it(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.paste(FAKE);
        form.store.broken.store(true, Ordering::Relaxed);
        form.click("save-key");
        assert_eq!(form.notice(), Some(strings::keychain_failed()));
        assert!(form.has("secret-field"));
        assert_eq!(form.typed(), FAKE);
        form.store.broken.store(false, Ordering::Relaxed);
        form.click("save-key");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
    }

    #[gpui::test]
    fn every_answer_of_a_test_is_shown(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        for (check, tone) in [
            (KeyCheck::Valid { balance: BALANCE }, Tone::Done),
            (KeyCheck::ValidWithoutBalance, Tone::Notice),
            (KeyCheck::Invalid, Tone::Problem),
            (KeyCheck::NetworkBlocked, Tone::Notice),
            (KeyCheck::Offline, Tone::Notice),
            (KeyCheck::ServiceDown, Tone::Notice),
            (KeyCheck::RateLimited, Tone::Notice),
            (KeyCheck::Unexpected, Tone::Notice),
            (KeyCheck::KeychainFailed, Tone::Problem),
        ] {
            form.click("test-key");
            assert_eq!(form.notice(), None, "the old answer goes away");
            form.answer(check);
            let shown = form.form.read_with(form.cx, |form, _| form.notice.clone());
            assert_eq!(shown, Some((tone, strings::key_check(check))));
            assert!(form.has("notice"));
        }
    }

    #[gpui::test]
    fn a_test_runs_once_and_does_not_freeze_the_form(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.paste(FAKE);
        form.click("test-key");
        form.click("test-key");
        form.click("save-key");
        form.keys("enter escape");
        assert_eq!(form.store.checks(), [ApiKey::new(FAKE)]);
        assert_eq!(form.store.key(), None, "nothing is saved in the middle");
        form.paste("x");
        assert_eq!(form.typed(), FAKE, "the answer is about the key on screen");
        form.answer(KeyCheck::Valid { balance: BALANCE });
        form.click("save-key");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
    }

    #[gpui::test]
    fn replacing_a_key(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        form.click("replace-key");
        assert!(form.field_has_focus());
        form.paste(OTHER_FAKE);
        form.click("cancel");
        assert_eq!(form.typed(), "");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));

        form.click("replace-key");
        form.paste(OTHER_FAKE);
        form.click("test-key");
        assert_eq!(form.store.checks(), [ApiKey::new(OTHER_FAKE)]);
        form.answer(KeyCheck::Valid { balance: BALANCE });
        form.click("save-key");
        assert_eq!(form.store.key(), ApiKey::new(OTHER_FAKE));
    }

    #[gpui::test]
    fn removing_a_key_asks_first(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        form.click("remove-key");
        assert!(form.store.key().is_some());
        form.click("keep-key");
        assert!(form.has("saved-key"));
        form.click("remove-key");
        form.click("confirm-removal");
        assert_eq!(form.store.key(), None);
        assert_eq!(form.notice(), Some(strings::key_removed()));
        assert!(form.field_has_focus());
    }

    #[gpui::test]
    fn a_keychain_that_refuses_changes_nothing(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        form.store.broken.store(true, Ordering::Relaxed);
        form.click("remove-key");
        form.click("confirm-removal");
        assert_eq!(form.notice(), Some(strings::keychain_failed()));
        assert!(form.has("saved-key"));
        form.click("replace-key");
        form.paste(OTHER_FAKE);
        form.click("save-key");
        assert_eq!(form.notice(), Some(strings::keychain_failed()));
        assert_eq!(form.typed(), OTHER_FAKE, "the user can try again");
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
    }

    #[gpui::test]
    fn dictating_with_no_key_explains_what_to_do(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::KeyMissing, cx);
        assert!(form.field_has_focus());
        assert_eq!(form.notice(), Some(strings::key_missing()));
    }

    #[gpui::test]
    fn dictating_with_a_rejected_key_opens_the_field(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::KeyRejected, cx);
        assert!(form.field_has_focus());
        assert!(form.has("secret-field"));
        assert_eq!(form.notice(), Some(strings::key_check(KeyCheck::Invalid)));
        form.click("cancel");
        assert!(form.has("saved-key"));
    }

    #[test]
    fn each_problem_opens_the_form_with_its_own_reason() {
        for (problem, reason) in [
            (None, Reason::Settings),
            (Some(KeyProblem::Missing), Reason::KeyMissing),
            (Some(KeyProblem::Rejected), Reason::KeyRejected),
            (
                Some(KeyProblem::CannotTranscribe),
                Reason::KeyCannotTranscribe,
            ),
        ] {
            assert_eq!(Reason::from(problem), reason);
        }
    }

    #[gpui::test]
    fn a_key_that_may_not_transcribe_can_be_fixed_or_replaced(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::KeyCannotTranscribe, cx);
        assert_eq!(form.notice(), Some(strings::key_cannot_transcribe()));
        assert!(form.has("saved-key"));
        assert!(form.has("replace-key"));
        // The focus is on "Test key", for who fixed the key on ElevenLabs.
        form.press("enter");
        assert_eq!(form.store.checks(), [None]);
        assert_eq!(form.store.key(), ApiKey::new(FAKE));
    }

    #[gpui::test]
    fn a_key_that_is_gone_brings_the_field_back(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        form.click("test-key");
        form.answer(KeyCheck::NoKey);
        assert_eq!(form.notice(), Some(strings::key_missing()));
        assert!(form.field_has_focus());
    }

    #[gpui::test]
    fn asking_again_looks_at_the_keychain_again(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        assert!(form.has("saved-key"));
        *form.store.key.lock().unwrap() = None;
        form.ask(Reason::KeyMissing);
        assert_eq!(form.notice(), Some(strings::key_missing()));
        assert!(form.field_has_focus());

        *form.store.key.lock().unwrap() = ApiKey::new(FAKE);
        form.ask(Reason::KeyMissing);
        assert_eq!(form.notice(), None, "there is a key now");
        assert!(form.has("saved-key"));
    }

    #[gpui::test]
    fn asking_again_never_interrupts_a_test(cx: &mut TestAppContext) {
        let mut form = open(FakeStore::with(FAKE), Reason::Settings, cx);
        form.click("test-key");
        form.ask(Reason::KeyRejected);
        assert!(form.has("saved-key"));
        form.answer(KeyCheck::Offline);
        assert_eq!(form.notice(), Some(strings::key_check(KeyCheck::Offline)));
    }

    #[gpui::test]
    fn the_link_opens_the_page_that_creates_keys(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.click("create-key");
        assert_eq!(
            form.cx.opened_url().as_deref(),
            Some("https://elevenlabs.io/app/api/api-keys")
        );
    }

    #[gpui::test]
    fn the_key_never_reaches_voiceover(cx: &mut TestAppContext) {
        let mut form = open(Arc::default(), Reason::Settings, cx);
        form.cx.simulate_accessibility_activation();
        form.paste(FAKE);
        let tree = |form: &mut Form| {
            form.cx
                .update(|window, _| window.debug_a11y_tree_json())
                .expect("the accessibility tree is on")
        };
        assert!(tree(&mut form).contains(strings::API_KEY));
        assert!(!tree(&mut form).contains(FAKE));
        form.click("save-key");
        assert!(tree(&mut form).contains("ending in 1234"));
        assert!(!tree(&mut form).contains(FAKE));
    }
}
