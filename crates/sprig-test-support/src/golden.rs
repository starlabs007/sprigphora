//! Golden image compare for the screenshot tests (TDD §13.5, C-11).
//!
//! A pixel differs when one RGBA channel moves more than
//! [`CHANNEL_TOLERANCE`]. An image fails when more than
//! [`MAX_DIFF_RATIO`] of its pixels differ, or when the size differs. Local
//! runs give the same pixels; the tolerance is for other GPUs and small
//! font changes (spike S-07 measured a max channel delta of 1 between
//! macOS 15 and 26).

use std::{
    fmt,
    path::{Path, PathBuf},
};

use image::{Rgba, RgbaImage};

/// Largest change of one channel (of 255) that still counts as the same
/// pixel.
pub const CHANNEL_TOLERANCE: u8 = 24;

/// Largest part of the pixels that may differ: 0.1 %.
pub const MAX_DIFF_RATIO: f64 = 0.001;

/// Environment variable: with value `1`, the tests write new goldens.
pub const UPDATE_ENV: &str = "SPRIG_UPDATE_GOLDEN";

/// Color of a differing pixel in the diff image.
const DIFF_COLOR: Rgba<u8> = Rgba([255, 0, 255, 255]);

/// The diff image shows the golden as light gray: this part of the gray
/// comes from the golden pixel, the rest is a fixed light value.
const DIFF_FADE_DIVISOR: u16 = 4;
/// Fixed part of the gray of the diff image.
const DIFF_FADE_BASE: u16 = 190;

/// The result of a compare.
#[derive(Debug)]
pub struct Diff {
    /// Width and height of the golden and of the new image.
    pub sizes: ((u32, u32), (u32, u32)),
    /// Pixels that differ more than the tolerance.
    pub over_tolerance: u64,
    /// All pixels.
    pub total: u64,
    /// The largest channel change.
    pub max_delta: u8,
    /// The golden in gray, with the differing pixels in magenta. `None`
    /// when the sizes differ.
    pub image: Option<RgbaImage>,
}

impl Diff {
    /// Whether the new image passes.
    pub fn passes(&self) -> bool {
        self.sizes.0 == self.sizes.1
            && self.over_tolerance as f64 <= self.total as f64 * MAX_DIFF_RATIO
    }
}

impl fmt::Display for Diff {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.sizes.0 != self.sizes.1 {
            return write!(f, "size differs: {:?} vs {:?}", self.sizes.0, self.sizes.1);
        }
        write!(
            f,
            "{} of {} pixels differ (max {}), max channel delta {}",
            self.over_tolerance,
            self.total,
            (self.total as f64 * MAX_DIFF_RATIO) as u64,
            self.max_delta
        )
    }
}

/// Compare `got` with the golden `want`.
pub fn compare(want: &RgbaImage, got: &RgbaImage) -> Diff {
    let sizes = (want.dimensions(), got.dimensions());
    let total = u64::from(want.width()) * u64::from(want.height());
    if sizes.0 != sizes.1 {
        return Diff {
            sizes,
            over_tolerance: total,
            total,
            max_delta: u8::MAX,
            image: None,
        };
    }
    let mut image = RgbaImage::new(want.width(), want.height());
    let (mut over, mut max_delta) = (0, 0);
    for (x, y, a) in want.enumerate_pixels() {
        let b = got.get_pixel(x, y);
        let delta = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
        max_delta = max_delta.max(delta);
        let pixel = if delta > CHANNEL_TOLERANCE {
            over += 1;
            DIFF_COLOR
        } else {
            let luma = (u16::from(a[0]) + u16::from(a[1]) + u16::from(a[2])) / 3;
            // At most 255 / 4 + 190 = 253: fits in a byte.
            let gray = (luma / DIFF_FADE_DIVISOR + DIFF_FADE_BASE) as u8;
            Rgba([gray, gray, gray, u8::MAX])
        };
        image.put_pixel(x, y, pixel);
    }
    Diff {
        sizes,
        over_tolerance: over,
        total,
        max_delta,
        image: Some(image),
    }
}

/// Check `got` against the golden `<dir>/<name>.png`.
///
/// With [`UPDATE_ENV`]` = 1`, write `got` as the new golden and pass. A
/// missing golden fails (a new test needs an explicit update). On a fail,
/// write `<out>/<name>.png` and `<out>/<name>.diff.png` and return the
/// message.
pub fn check(dir: &Path, out: &Path, name: &str, got: &RgbaImage) -> Result<(), String> {
    let golden = dir.join(format!("{name}.png"));
    if std::env::var(UPDATE_ENV).is_ok_and(|v| v == "1") {
        save(got, &golden)?;
        return Ok(());
    }
    let fail = |message: String| -> Result<(), String> {
        let actual = out.join(format!("{name}.png"));
        save(got, &actual)?;
        Err(format!(
            "{name}: {message}; new image: {}; to accept it, run again with {UPDATE_ENV}=1",
            actual.display()
        ))
    };
    let want = match image::open(&golden) {
        Ok(want) => want.to_rgba8(),
        Err(err) => return fail(format!("cannot read golden {}: {err}", golden.display())),
    };
    let diff = compare(&want, got);
    if diff.passes() {
        return Ok(());
    }
    if let Some(image) = &diff.image {
        save(image, &out.join(format!("{name}.diff.png")))?;
    }
    fail(diff.to_string())
}

fn save(image: &RgbaImage, path: &Path) -> Result<(), String> {
    let dir: PathBuf = path.parent().map(Path::to_path_buf).unwrap_or_default();
    std::fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
    image
        .save(path)
        .map_err(|err| format!("{}: {err}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, value: u8) -> RgbaImage {
        RgbaImage::from_pixel(width, height, Rgba([value, value, value, u8::MAX]))
    }

    #[test]
    fn same_image_passes() {
        let a = image(10, 10, 100);
        let diff = compare(&a, &a);
        assert!(diff.passes());
        assert_eq!((diff.over_tolerance, diff.max_delta), (0, 0));
    }

    #[test]
    fn small_channel_changes_pass() {
        let diff = compare(&image(10, 10, 100), &image(10, 10, 100 + CHANNEL_TOLERANCE));
        assert!(diff.passes());
        assert_eq!(diff.max_delta, CHANNEL_TOLERANCE);
    }

    #[test]
    fn too_many_differing_pixels_fail() {
        // 100 × 100 = 10,000 pixels: 10 may differ.
        let want = image(100, 100, 0);
        let mut got = want.clone();
        for x in 0..10 {
            got.put_pixel(x, 0, Rgba([u8::MAX; 4]));
        }
        assert!(compare(&want, &got).passes());
        got.put_pixel(10, 0, Rgba([u8::MAX; 4]));
        let diff = compare(&want, &got);
        assert!(!diff.passes());
        assert_eq!(diff.over_tolerance, 11);
        assert_eq!(diff.image.unwrap().get_pixel(10, 0), &DIFF_COLOR);
    }

    #[test]
    fn size_change_fails() {
        assert!(!compare(&image(10, 10, 0), &image(10, 11, 0)).passes());
    }

    #[test]
    fn check_writes_the_new_image_on_a_fail() {
        let dir = tempfile::tempdir().unwrap();
        let (golden, out) = (dir.path().join("golden"), dir.path().join("out"));
        // A missing golden fails.
        let err = check(&golden, &out, "a", &image(4, 4, 0)).unwrap_err();
        assert!(err.contains(UPDATE_ENV), "{err}");
        assert!(out.join("a.png").exists());
        save(&image(4, 4, 0), &golden.join("a.png")).unwrap();
        assert_eq!(check(&golden, &out, "a", &image(4, 4, 0)), Ok(()));
        assert!(check(&golden, &out, "a", &image(4, 4, u8::MAX)).is_err());
        assert!(out.join("a.diff.png").exists());
    }
}
