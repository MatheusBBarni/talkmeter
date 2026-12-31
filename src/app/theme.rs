//! Colors of the floating window, for the light and the dark appearance.

use gpui::{Rgba, WindowAppearance, rgb};

use super::content::Tone;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub background: Rgba,
    pub text: Rgba,
    pub muted_text: Rgba,
    /// The part of the level meter that is off.
    pub track: Rgba,
    pub button: Rgba,
    pub button_hover: Rgba,
    pub button_pressed: Rgba,
    /// Fields, focus rings and the main button.
    pub field: Rgba,
    pub border: Rgba,
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_pressed: Rgba,
    pub on_accent: Rgba,
    pub selection: Rgba,
    recording: Rgba,
    working: Rgba,
    done: Rgba,
    notice: Rgba,
    problem: Rgba,
}

impl Theme {
    pub fn light() -> Self {
        Self {
            background: rgb(0xfafafb),
            text: rgb(0x1d1d1f),
            muted_text: rgb(0x5f5f66),
            track: rgb(0xd8d8dd),
            button: rgb(0xe9e9ed),
            button_hover: rgb(0xdedee3),
            button_pressed: rgb(0xd0d0d7),
            field: rgb(0xffffff),
            border: rgb(0x8c8c94),
            accent: rgb(0x1769d2),
            accent_hover: rgb(0x125bb8),
            accent_pressed: rgb(0x0e4d9d),
            on_accent: rgb(0xffffff),
            selection: rgb(0xb9d6f8),
            recording: rgb(0xd92d20),
            working: rgb(0x1769d2),
            done: rgb(0x1c7f3e),
            notice: rgb(0xa15c00),
            problem: rgb(0xd92d20),
        }
    }

    pub fn dark() -> Self {
        Self {
            background: rgb(0x242427),
            text: rgb(0xf5f5f7),
            muted_text: rgb(0xb4b4bc),
            track: rgb(0x4a4a50),
            button: rgb(0x3a3a3f),
            button_hover: rgb(0x47474d),
            button_pressed: rgb(0x55555c),
            field: rgb(0x1a1a1c),
            border: rgb(0x7c7c84),
            accent: rgb(0x6cabff),
            accent_hover: rgb(0x86baff),
            accent_pressed: rgb(0x9fc8ff),
            on_accent: rgb(0x10233c),
            selection: rgb(0x2c4a70),
            recording: rgb(0xff6b61),
            working: rgb(0x6cabff),
            done: rgb(0x55cc7c),
            notice: rgb(0xf5b04c),
            problem: rgb(0xff6b61),
        }
    }

    pub fn of(appearance: WindowAppearance) -> Self {
        match appearance {
            WindowAppearance::Light | WindowAppearance::VibrantLight => Self::light(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Self::dark(),
        }
    }

    pub fn tone(&self, tone: Tone) -> Rgba {
        match tone {
            Tone::Recording => self.recording,
            Tone::Working => self.working,
            Tone::Done => self.done,
            Tone::Notice => self.notice,
            Tone::Problem => self.problem,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contrast ratio from WCAG 2.2: <https://www.w3.org/TR/WCAG22/#dfn-contrast-ratio>.
    fn contrast(a: Rgba, b: Rgba) -> f32 {
        fn luminance(color: Rgba) -> f32 {
            let linear = |channel: f32| {
                if channel <= 0.04045 {
                    channel / 12.92
                } else {
                    ((channel + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
        }
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn text_is_readable_in_both_appearances() {
        for theme in [Theme::light(), Theme::dark()] {
            for text in [theme.text, theme.muted_text] {
                assert!(contrast(text, theme.background) >= 4.5);
            }
            for button in [theme.button, theme.button_hover, theme.button_pressed] {
                assert!(contrast(theme.text, button) >= 4.5);
            }
        }
    }

    #[test]
    fn fields_and_buttons_are_readable_in_both_appearances() {
        for theme in [Theme::light(), Theme::dark()] {
            for text in [theme.text, theme.muted_text] {
                assert!(contrast(text, theme.field) >= 4.5);
            }
            assert!(contrast(theme.text, theme.selection) >= 4.5);
            for button in [theme.accent, theme.accent_hover, theme.accent_pressed] {
                assert!(contrast(theme.on_accent, button) >= 4.5);
            }
            // The link is text, and the border and the focus ring are shapes.
            assert!(contrast(theme.accent, theme.background) >= 4.5);
            assert!(contrast(theme.border, theme.background) >= 3.0);
        }
    }

    #[test]
    fn the_dot_stands_out_in_both_appearances() {
        for theme in [Theme::light(), Theme::dark()] {
            for tone in [
                Tone::Recording,
                Tone::Working,
                Tone::Done,
                Tone::Notice,
                Tone::Problem,
            ] {
                assert!(contrast(theme.tone(tone), theme.background) >= 3.0);
            }
        }
    }
}
