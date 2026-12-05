//! Colors in theme files: `#rgb`, `#rgba`, `#rrggbb` or `#rrggbbaa`.

use std::{fmt, str::FromStr};

/// An sRGB color with alpha, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha: 0 is transparent, 255 is opaque.
    pub a: u8,
}

impl Color {
    /// An opaque color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self {
            r,
            g,
            b,
            a: u8::MAX,
        }
    }

    /// The color as `#rrggbbaa`.
    pub fn to_hex(self) -> String {
        self.to_string()
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Color { r, g, b, a } = self;
        write!(f, "#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

/// The text is not a hex color.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadColor;

impl FromStr for Color {
    type Err = BadColor;

    fn from_str(text: &str) -> Result<Self, BadColor> {
        let hex = text.strip_prefix('#').ok_or(BadColor)?;
        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(BadColor);
        }
        let digit = |i: usize| u8::from_str_radix(&hex[i..=i], 16).map_err(|_| BadColor);
        let pair = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| BadColor);
        // A short digit `x` is the byte `xx` (CSS rule): 0x11 times the digit.
        let short = |i: usize| digit(i).map(|d| d * 0x11);
        match hex.len() {
            3 => Ok(Color::rgb(short(0)?, short(1)?, short(2)?)),
            4 => Ok(Color {
                r: short(0)?,
                g: short(1)?,
                b: short(2)?,
                a: short(3)?,
            }),
            6 => Ok(Color::rgb(pair(0)?, pair(2)?, pair(4)?)),
            8 => Ok(Color {
                r: pair(0)?,
                g: pair(2)?,
                b: pair(4)?,
                a: pair(6)?,
            }),
            _ => Err(BadColor),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_hex_forms() {
        assert_eq!("#abc".parse(), Ok(Color::rgb(0xaa, 0xbb, 0xcc)));
        assert_eq!(
            "#abc8".parse(),
            Ok(Color {
                r: 0xaa,
                g: 0xbb,
                b: 0xcc,
                a: 0x88
            })
        );
        assert_eq!("#1D1D21".parse(), Ok(Color::rgb(0x1d, 0x1d, 0x21)));
        assert_eq!(
            "#2f6fde33".parse(),
            Ok(Color {
                r: 0x2f,
                g: 0x6f,
                b: 0xde,
                a: 0x33
            })
        );
    }

    #[test]
    fn rejects_other_text() {
        for text in [
            "",
            "#",
            "abc",
            "#ab",
            "#abcde",
            "#gggggg",
            "red",
            "neutral-100",
            "#+1+2+3",
        ] {
            assert_eq!(text.parse::<Color>(), Err(BadColor), "{text:?}");
        }
    }

    #[test]
    fn hex_round_trips() {
        let color: Color = "#2f6fde33".parse().unwrap();
        assert_eq!(color.to_hex(), "#2f6fde33");
        assert_eq!(color.to_hex().parse(), Ok(color));
    }
}
