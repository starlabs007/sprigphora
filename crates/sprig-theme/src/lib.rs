//! Theme model for Sprigphora.
//!
//! Holds the theme model, the built-in themes and the token styles
//! (TDD §12.1). This crate has no gpui dependency (TDD §2, rule 4): colors
//! are [`Color`] values and the UI crate converts them.

#![forbid(unsafe_code)]

mod builtin;
mod color;
mod keys;
mod load;
mod model;

pub use builtin::{DEFAULT_DARK_JSON, DEFAULT_LIGHT_JSON, builtin};
pub use color::{BadColor, Color};
pub use keys::{DiffColor, EDITOR_COLOR_KEYS, GitColor, MdToken, SYNTAX_KEYS, UI_COLOR_KEYS};
pub use load::{LoadedThemes, ThemeError, parse};
pub use model::{Appearance, FONT_WEIGHT_MAX, FONT_WEIGHT_MIN, Theme, TokenStyle};
