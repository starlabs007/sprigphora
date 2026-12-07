//! Image fetch and decode for the preview (M-5, TDD §9.1, issue #59).
//!
//! A Markdown document comes from anyone, and a remote image comes from any
//! server. So all image bytes are untrusted, and this crate puts limits on
//! each step:
//!
//! - [`fetch`]: a remote image. GET only, `http` and `https` only, a time
//!   limit for the whole request, a byte limit, a redirect limit, no
//!   downgrade from `https` to `http`, no cookies, no `Referer`, no
//!   credentials from the URL, and no link-local addresses (for example the
//!   cloud metadata address `169.254.169.254`).
//! - [`read_local`]: a local image, with the same byte limit.
//! - [`decode`]: PNG, JPEG, GIF and WebP only for remote images (local
//!   images also BMP, ICO, TIFF), found from the bytes, not from a file
//!   name or a `Content-Type`; pure Rust decoders only, a
//!   pixel limit before the decode starts, a frame limit for animations,
//!   and a decoder panic becomes an error.
//!
//! This crate has no gpui dependency (TDD §2, rule 4). It never writes to
//! disk (F-11): there is no disk cache.

#![forbid(unsafe_code)]

pub mod decode;
pub mod fetch;

pub use decode::{DecodeError, DecodeLimits, Format, LOCAL_FORMATS, REMOTE_FORMATS, decode, sniff};
pub use fetch::{FetchConfig, FetchError, Fetcher, read_local};
