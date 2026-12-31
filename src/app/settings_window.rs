//! The settings window. For now it only has the API key.
//!
//! Unlike the floating window, this one takes the keyboard on purpose.

use std::sync::Arc;

use futures::{Stream, StreamExt};
use gpui::{
    App, AppContext, AsyncApp, Bounds, Context, Entity, KeyBinding, Pixels, Size, TitlebarOptions,
    Window, WindowBounds, WindowHandle, WindowOptions, actions, div, prelude::*, px, size,
};

use super::{
    api_key_form::{self, ApiKeyForm, Reason},
    strings,
    theme::Theme,
};
use crate::providers::KeyStore;

/// Tall enough for the longest answer of a key test.
pub const SIZE: Size<Pixels> = size(px(480.), px(330.));
pub const PADDING: Pixels = px(24.);

actions!(settings, [CloseWindow]);

/// Call it once, when the app starts.
pub fn bind_keys(cx: &mut App) {
    api_key_form::bind_keys(cx);
    // There is no menu bar to bring this one along.
    cx.bind_keys([KeyBinding::new("cmd-w", CloseWindow, Some("Settings"))]);
}

/// Opens the settings, and never two of them.
pub struct Settings {
    store: Arc<dyn KeyStore>,
    window: Option<WindowHandle<SettingsView>>,
}

impl Settings {
    pub fn new(store: Arc<dyn KeyStore>) -> Self {
        Self {
            store,
            window: None,
        }
    }

    /// Opens for every reason that arrives, until the stream ends.
    pub async fn follow(
        mut self,
        mut reasons: impl Stream<Item = Reason> + Unpin,
        cx: &mut AsyncApp,
    ) {
        while let Some(reason) = reasons.next().await {
            self.open(reason, cx).await;
        }
    }

    /// Shows the API key section with the focus where the answer goes.
    pub async fn open(&mut self, reason: Reason, cx: &mut AsyncApp) {
        if let Some(window) = self.window {
            let shown = window.update(cx, |view, window, cx| {
                window.activate_window();
                view.form
                    .update(cx, |form, cx| form.ask(reason, window, cx));
                cx.activate(true);
            });
            if shown.is_ok() {
                return;
            }
        }
        let store = self.store.clone();
        let opening = cx.update(|cx| {
            cx.activate(true);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, SIZE, cx))),
                titlebar: Some(TitlebarOptions {
                    title: Some(strings::SETTINGS_TITLE.into()),
                    ..Default::default()
                }),
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            };
            cx.open_window(options, move |window, cx| {
                let form = cx.new(|cx| ApiKeyForm::new(store, reason, window, cx));
                cx.new(|_| SettingsView::new(form))
            })
        });
        self.window = opening
            .await
            .inspect_err(|error| log::error!("could not open the settings: {error:#}"))
            .ok();
    }
}

pub struct SettingsView {
    form: Entity<ApiKeyForm>,
    theme: Option<Theme>,
}

impl SettingsView {
    pub fn new(form: Entity<ApiKeyForm>) -> Self {
        Self { form, theme: None }
    }

    /// Ignores the appearance of the system. Captures use it.
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = Some(theme);
        self
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme.unwrap_or_else(|| Theme::of(window.appearance()));
        div()
            .key_context("Settings")
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .size_full()
            .p(PADDING)
            .bg(theme.background)
            .child(self.form.clone())
    }
}

#[cfg(test)]
mod tests {
    use futures::{
        FutureExt,
        channel::mpsc::{UnboundedSender, unbounded},
        future::BoxFuture,
    };
    use gpui::{TestAppContext, VisualTestContext};

    use super::*;
    use crate::providers::{ApiKey, KeyCheck, KeyStoreError, SavedKey};

    struct NoKey;

    impl KeyStore for NoKey {
        fn saved(&self) -> Result<Option<SavedKey>, KeyStoreError> {
            Ok(None)
        }

        fn save(&self, _: ApiKey) -> Result<SavedKey, KeyStoreError> {
            Err(KeyStoreError)
        }

        fn remove(&self) -> Result<(), KeyStoreError> {
            Ok(())
        }

        fn check(&self, _: Option<ApiKey>) -> BoxFuture<'static, KeyCheck> {
            async { KeyCheck::Unexpected }.boxed()
        }
    }

    struct Rig<'a> {
        notices: UnboundedSender<Reason>,
        cx: &'a mut TestAppContext,
    }

    impl Rig<'_> {
        fn tell(&mut self, reason: Reason) {
            self.notices.unbounded_send(reason).unwrap();
            self.cx.run_until_parked();
        }

        fn windows(&self) -> usize {
            self.cx.windows().len()
        }

        fn keys(&mut self, keys: &str) {
            let window = self.cx.windows()[0];
            VisualTestContext::from_window(window, self.cx).simulate_keystrokes(keys);
            self.cx.run_until_parked();
        }
    }

    fn follow(cx: &mut TestAppContext) -> Rig<'_> {
        let (notices, reasons) = unbounded();
        cx.update(|cx| {
            bind_keys(cx);
            let settings = Settings::new(Arc::new(NoKey));
            cx.spawn(async move |cx| settings.follow(reasons, cx).await)
                .detach();
        });
        cx.run_until_parked();
        Rig { notices, cx }
    }

    #[gpui::test]
    fn nothing_opens_until_the_core_asks(cx: &mut TestAppContext) {
        assert_eq!(follow(cx).windows(), 0);
    }

    #[gpui::test]
    fn dictating_again_without_a_key_opens_the_settings_again(cx: &mut TestAppContext) {
        let mut rig = follow(cx);
        rig.tell(Reason::KeyMissing);
        assert_eq!(rig.windows(), 1);
        rig.keys("cmd-w");
        assert_eq!(rig.windows(), 0, "it stays closed until the next notice");
        rig.tell(Reason::KeyMissing);
        assert_eq!(rig.windows(), 1);
    }

    #[gpui::test]
    fn there_is_never_a_second_window(cx: &mut TestAppContext) {
        let mut rig = follow(cx);
        rig.tell(Reason::KeyMissing);
        rig.tell(Reason::KeyRejected);
        rig.tell(Reason::Settings);
        assert_eq!(rig.windows(), 1);
    }
}
