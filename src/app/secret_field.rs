//! A one-line text field that never shows, copies or hands out what is in it.
//!
//! GPUI has no text field of its own. This one follows its `input` example,
//! with one difference that matters: everything outside this file, including
//! macOS itself, only ever sees bullets, one per character.
//! There is no copy and no cut on purpose.

use std::ops::Range;

use gpui::{
    App, Bounds, ContentMask, Context, CursorStyle, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyBinding, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Rgba, Role, ShapedLine,
    SharedString, TextAlign, TextRun, UTF16Selection, Window, actions, canvas, div, fill, point,
    prelude::*, px, size,
};
use zeroize::Zeroizing;

const CONTEXT: &str = "SecretField";
const BULLET: &str = "•";
/// Room for any key we know of, so that typing does not leave copies of the
/// secret behind each time the text grows.
const CAPACITY: usize = 512;
const CARET_WIDTH: Pixels = px(1.5);

actions!(
    secret_field,
    [
        Backspace,
        Delete,
        DeleteToStart,
        Left,
        Right,
        Start,
        End,
        SelectLeft,
        SelectRight,
        SelectToStart,
        SelectToEnd,
        SelectAll,
        Paste,
        Submit,
    ]
);

/// Call it once, when the app starts.
pub fn bind_keys(cx: &mut App) {
    let context = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("cmd-backspace", DeleteToStart, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("cmd-left", Start, context),
        KeyBinding::new("cmd-right", End, context),
        KeyBinding::new("home", Start, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("cmd-shift-left", SelectToStart, context),
        KeyBinding::new("cmd-shift-right", SelectToEnd, context),
        KeyBinding::new("shift-home", SelectToStart, context),
        KeyBinding::new("shift-end", SelectToEnd, context),
        KeyBinding::new("cmd-a", SelectAll, context),
        KeyBinding::new("cmd-v", Paste, context),
        KeyBinding::new("enter", Submit, context),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretFieldEvent {
    Changed,
    /// The user pressed Enter.
    Submitted,
}

/// Colors of the field, so that it does not choose any by itself.
#[derive(Debug, Clone, Copy)]
pub struct SecretFieldColors {
    pub text: Rgba,
    pub placeholder: Rgba,
    pub background: Rgba,
    pub border: Rgba,
    pub focus: Rgba,
    pub selection: Rgba,
}

pub struct SecretField {
    focus: FocusHandle,
    text: Zeroizing<String>,
    /// Where the selection started and where the caret is, in characters.
    anchor: usize,
    caret: usize,
    label: SharedString,
    placeholder: SharedString,
    colors: SecretFieldColors,
    disabled: bool,
    dragging: bool,
    painted: Option<Painted>,
}

/// The last thing drawn, to find the character under the mouse.
struct Painted {
    line: ShapedLine,
    /// Left end of the text. It is outside of the field when the text scrolls.
    origin: Point<Pixels>,
}

impl EventEmitter<SecretFieldEvent> for SecretField {}

impl Focusable for SecretField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SecretField {
    pub fn new(
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        colors: SecretFieldColors,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            text: Zeroizing::new(String::with_capacity(CAPACITY)),
            anchor: 0,
            caret: 0,
            label: label.into(),
            placeholder: placeholder.into(),
            colors,
            disabled: false,
            dragging: false,
            painted: None,
        }
    }

    /// The secret itself. Keep it in something that erases itself.
    pub fn secret(&self) -> Zeroizing<String> {
        self.text.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Whether there is nothing but spaces.
    pub fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }

    /// Erases the secret from the field and from its memory.
    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.text = Zeroizing::new(String::with_capacity(CAPACITY));
        self.anchor = 0;
        self.caret = 0;
        self.painted = None;
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        self.disabled = disabled;
        cx.notify();
    }

    pub fn set_colors(&mut self, colors: SecretFieldColors) {
        self.colors = colors;
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn masked(&self) -> String {
        BULLET.repeat(self.len())
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }

    fn byte_at(&self, character: usize) -> usize {
        self.text
            .char_indices()
            .nth(character)
            .map_or(self.text.len(), |(index, _)| index)
    }

    fn move_to(&mut self, caret: usize, cx: &mut Context<Self>) {
        self.select(caret, caret, cx);
    }

    fn select(&mut self, anchor: usize, caret: usize, cx: &mut Context<Self>) {
        self.anchor = anchor.min(self.len());
        self.caret = caret.min(self.len());
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, new: &str, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let bytes = self.byte_at(range.start)..self.byte_at(range.end);
        // A key has one line, and a pasted one often brings the line break along.
        let new = Zeroizing::new(new.chars().filter(|c| !c.is_control()).collect::<String>());
        // `replace_range` can leave the removed text in the spare memory, so
        // the old text is copied and then erased as a whole.
        let mut text = Zeroizing::new(String::with_capacity(
            CAPACITY.max(self.text.len() + new.len()),
        ));
        text.push_str(&self.text[..bytes.start]);
        text.push_str(&new);
        text.push_str(&self.text[bytes.end..]);
        self.text = text;
        self.move_to(range.start + new.chars().count(), cx);
        cx.emit(SecretFieldEvent::Changed);
    }

    /// Deletes the selection, or `otherwise` when nothing is selected.
    fn delete(&mut self, otherwise: Range<usize>, cx: &mut Context<Self>) {
        let selection = self.selection();
        let range = if selection.is_empty() {
            otherwise
        } else {
            selection
        };
        if !range.is_empty() {
            self.replace(range, "", cx);
        }
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            let text = Zeroizing::new(text);
            self.replace(self.selection(), text.trim(), cx);
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        self.painted.as_ref().map_or(0, |painted| {
            painted
                .line
                .closest_index_for_x(position.x - painted.origin.x)
                / BULLET.len()
        })
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.dragging = true;
        let index = self.index_at(event.position);
        if event.click_count > 1 {
            self.select(0, self.len(), cx);
        } else if event.modifiers.shift {
            self.select(self.anchor, index, cx);
        } else {
            self.move_to(index, cx);
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.dragging {
            self.select(self.anchor, self.index_at(event.position), cx);
        }
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.dragging = false;
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
        let (text, color) = if self.is_empty() {
            (self.placeholder.clone(), self.colors.placeholder)
        } else {
            (self.masked().into(), self.colors.text)
        };
        let style = window.text_style();
        let run = TextRun {
            len: text.len(),
            font: style.font(),
            color: color.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &[run], None);

        let x_of = |character: usize| line.x_for_index(character * BULLET.len());
        let (caret, selection) = if self.is_empty() {
            (px(0.), px(0.)..px(0.))
        } else {
            let selection = self.selection();
            (x_of(self.caret), x_of(selection.start)..x_of(selection.end))
        };
        // Keeps the caret in sight when the text is wider than the field.
        let scroll = (caret + CARET_WIDTH - bounds.size.width).max(px(0.));
        let origin = point(bounds.left() - scroll, bounds.top());
        let focused = self.focus.is_focused(window);

        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused && selection.start < selection.end {
                window.paint_quad(fill(
                    Bounds::from_corners(
                        point(origin.x + selection.start, bounds.top()),
                        point(origin.x + selection.end, bounds.bottom()),
                    ),
                    self.colors.selection,
                ));
            }
            let height = window.line_height();
            // The caret must not touch the first letter of the placeholder.
            let start = if self.is_empty() {
                point(origin.x + CARET_WIDTH * 2., origin.y)
            } else {
                origin
            };
            if let Err(error) = line.paint(start, height, TextAlign::Left, None, window, cx) {
                log::error!("could not draw a text field: {error:#}");
            }
            if focused && !self.disabled && selection.start == selection.end {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + caret, bounds.top()),
                        size(CARET_WIDTH, bounds.size.height),
                    ),
                    self.colors.focus,
                ));
            }
        });
        self.painted = (!self.is_empty()).then_some(Painted { line, origin });
    }
}

impl Render for SecretField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = cx.entity();
        let colors = self.colors;
        let focused = self.focus.is_focused(window);
        div()
            .id("secret-field")
            .debug_selector(|| "secret-field".into())
            // Only the kind of field and its name. Never a value.
            .role(Role::PasswordInput)
            .aria_label(self.label.clone())
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(|field, _: &Backspace, _, cx| {
                field.delete(field.caret.saturating_sub(1)..field.caret, cx);
            }))
            .on_action(cx.listener(|field, _: &Delete, _, cx| {
                field.delete(field.caret..(field.caret + 1).min(field.len()), cx);
            }))
            .on_action(cx.listener(|field, _: &DeleteToStart, _, cx| {
                field.delete(0..field.caret, cx);
            }))
            .on_action(cx.listener(|field, _: &Left, _, cx| {
                let selection = field.selection();
                if selection.is_empty() {
                    field.move_to(field.caret.saturating_sub(1), cx);
                } else {
                    field.move_to(selection.start, cx);
                }
            }))
            .on_action(cx.listener(|field, _: &Right, _, cx| {
                let selection = field.selection();
                if selection.is_empty() {
                    field.move_to(field.caret + 1, cx);
                } else {
                    field.move_to(selection.end, cx);
                }
            }))
            .on_action(cx.listener(|field, _: &Start, _, cx| field.move_to(0, cx)))
            .on_action(cx.listener(|field, _: &End, _, cx| field.move_to(field.len(), cx)))
            .on_action(cx.listener(|field, _: &SelectLeft, _, cx| {
                field.select(field.anchor, field.caret.saturating_sub(1), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectRight, _, cx| {
                field.select(field.anchor, field.caret + 1, cx);
            }))
            .on_action(cx.listener(|field, _: &SelectToStart, _, cx| {
                field.select(field.anchor, 0, cx);
            }))
            .on_action(cx.listener(|field, _: &SelectToEnd, _, cx| {
                field.select(field.anchor, field.len(), cx);
            }))
            .on_action(cx.listener(|field, _: &SelectAll, _, cx| {
                field.select(0, field.len(), cx);
            }))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(|_, _: &Submit, _, cx| cx.emit(SecretFieldEvent::Submitted)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .w_full()
            .h(px(32.))
            .px(px(10.))
            .flex()
            .items_center()
            .rounded(px(7.))
            .border_1()
            .border_color(if focused { colors.focus } else { colors.border })
            .bg(colors.background)
            // A second line around the border, so the focus does not depend on color alone.
            .when(focused, |field| {
                field.shadow(vec![gpui::BoxShadow {
                    color: gpui::Hsla::from(colors.focus).opacity(0.35),
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(2.),
                    inset: false,
                }])
            })
            .when(self.disabled, |field| field.opacity(0.6))
            .text_size(px(13.))
            .line_height(px(18.))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, (), window, cx| {
                        let focus = field.read(cx).focus.clone();
                        window.handle_input(
                            &focus,
                            ElementInputHandler::new(bounds, field.clone()),
                            cx,
                        );
                        paint(&field, bounds, window, cx);
                    },
                )
                .w_full()
                .h(px(18.)),
            )
    }
}

fn paint(field: &Entity<SecretField>, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    field.update(cx, |field, cx| field.paint(bounds, window, cx));
}

/// What macOS sees: a line of bullets. One bullet is one UTF-16 unit, so the
/// positions macOS uses are the positions we use.
impl EntityInputHandler for SecretField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = range.start.min(self.len())..range.end.min(self.len());
        *adjusted = Some(range.clone());
        Some(BULLET.repeat(range.len()))
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.selection(),
            reversed: self.caret < self.anchor,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {}

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range.unwrap_or_else(|| self.selection());
        let range = range.start.min(self.len())..range.end.min(self.len());
        self.replace(range, text, cx);
    }

    /// Text still being composed, such as an accent waiting for its letter.
    /// A key has none of it, and showing it would show part of the secret.
    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        _: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let painted = self.painted.as_ref()?;
        let x_of = |character: usize| {
            painted.origin.x + painted.line.x_for_index(character * BULLET.len())
        };
        Some(Bounds::from_corners(
            point(x_of(range.start), bounds.top()),
            point(x_of(range.end), bounds.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.index_at(position))
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        !self.disabled
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, rc::Rc};

    use gpui::{ClipboardItem, TestAppContext, VisualTestContext, rgb};

    use super::*;

    const FAKE: &str = "fake-key-not-real-1234";

    fn open(cx: &mut TestAppContext) -> (Entity<SecretField>, &mut VisualTestContext) {
        cx.update(bind_keys);
        let any = rgb(0x808080);
        let colors = SecretFieldColors {
            text: any,
            placeholder: any,
            background: any,
            border: any,
            focus: any,
            selection: any,
        };
        let (field, cx) =
            cx.add_window_view(|_, cx| SecretField::new("API key", "Paste it here", colors, cx));
        cx.update(|window, cx| field.focus_handle(cx).focus(window, cx));
        cx.run_until_parked();
        (field, cx)
    }

    fn text(field: &Entity<SecretField>, cx: &mut VisualTestContext) -> String {
        field.read_with(cx, |field, _| field.secret().to_string())
    }

    fn copy(text: &str, cx: &VisualTestContext) {
        cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
    }

    fn clipboard(cx: &VisualTestContext) -> Option<String> {
        cx.read_from_clipboard().and_then(|item| item.text())
    }

    #[gpui::test]
    fn typing_and_deleting(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input("abcd");
        assert_eq!(text(&field, cx), "abcd");
        cx.simulate_keystrokes("backspace left left delete");
        assert_eq!(text(&field, cx), "ac");
        cx.simulate_keystrokes("right cmd-backspace");
        assert_eq!(text(&field, cx), "");
        cx.simulate_keystrokes("backspace delete left right");
        assert_eq!(
            text(&field, cx),
            "",
            "an empty field takes every key calmly"
        );
    }

    #[gpui::test]
    fn typing_replaces_the_selection(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input("abcd");
        cx.simulate_keystrokes("shift-left shift-left");
        cx.simulate_input("X");
        assert_eq!(text(&field, cx), "abX");
        cx.simulate_keystrokes("cmd-a");
        cx.simulate_input("new");
        assert_eq!(text(&field, cx), "new");
        cx.simulate_keystrokes("home shift-right shift-end backspace");
        assert_eq!(text(&field, cx), "");
    }

    #[gpui::test]
    fn pasting_drops_the_spaces_and_the_line_break_around_a_key(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        copy(&format!("  {FAKE}\r\n"), cx);
        cx.simulate_keystrokes("cmd-v");
        assert_eq!(text(&field, cx), FAKE);
        cx.simulate_keystrokes("cmd-a cmd-v");
        assert_eq!(
            text(&field, cx),
            FAKE,
            "pasting again replaces the selection"
        );
    }

    #[gpui::test]
    fn copy_and_cut_do_not_take_the_secret_out(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input(FAKE);
        copy("something else", cx);
        cx.simulate_keystrokes("cmd-a cmd-c");
        assert_eq!(clipboard(cx).as_deref(), Some("something else"));
        cx.simulate_keystrokes("cmd-x");
        assert_eq!(clipboard(cx).as_deref(), Some("something else"));
        assert_eq!(text(&field, cx), FAKE, "cut does not delete either");
    }

    #[gpui::test]
    fn the_screen_only_shows_bullets(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input("abc");
        cx.run_until_parked();
        let drawn = field.read_with(cx, |field, _| {
            let painted = field.painted.as_ref().expect("the field was drawn");
            painted.line.text.clone()
        });
        assert_eq!(drawn, "•••");
    }

    #[gpui::test]
    fn macos_only_sees_bullets(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input("abc");
        let mut adjusted = None;
        let seen = cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.text_for_range(0..99, &mut adjusted, window, cx)
            })
        });
        assert_eq!(seen.as_deref(), Some("•••"));
        assert_eq!(adjusted, Some(0..3));
    }

    #[gpui::test]
    fn voiceover_hears_the_name_of_the_field_and_never_the_secret(cx: &mut TestAppContext) {
        let (_, cx) = open(cx);
        cx.simulate_accessibility_activation();
        cx.simulate_input(FAKE);
        cx.run_until_parked();
        let tree = cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("the accessibility tree is on");
        assert!(tree.contains("API key"), "{tree}");
        assert!(!tree.contains(FAKE));
    }

    #[gpui::test]
    fn a_disabled_field_does_not_change(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input("abc");
        field.update(cx, |field, cx| field.set_disabled(true, cx));
        copy("pasted", cx);
        cx.simulate_input("d");
        cx.simulate_keystrokes("backspace cmd-v");
        assert_eq!(text(&field, cx), "abc");
    }

    #[gpui::test]
    fn it_tells_when_it_changes_and_when_enter_is_pressed(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        let events = Rc::new(RefCell::new(Vec::new()));
        cx.update(|_, cx| {
            let events = events.clone();
            cx.subscribe(&field, move |_, event, _| events.borrow_mut().push(*event))
                .detach();
        });
        cx.simulate_input("a");
        cx.simulate_keystrokes("left enter");
        assert_eq!(
            *events.borrow(),
            [SecretFieldEvent::Changed, SecretFieldEvent::Submitted]
        );
    }

    #[gpui::test]
    fn clearing_leaves_nothing(cx: &mut TestAppContext) {
        let (field, cx) = open(cx);
        cx.simulate_input(FAKE);
        field.update(cx, |field, cx| field.clear(cx));
        assert!(field.read_with(cx, |field, _| field.is_empty()));
        cx.simulate_input("z");
        assert_eq!(text(&field, cx), "z");
    }
}
