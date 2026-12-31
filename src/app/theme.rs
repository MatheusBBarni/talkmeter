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
