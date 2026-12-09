//! The macOS Trash for the discard of an untracked file (G-14, #148 OQ-4).
//!
//! The `trash` crate with `NSFileManager trashItemAtURL:`, not its default
//! Finder method: that one runs `osascript`, and macOS asks the user to let
//! the app control Finder. The cost: Finder may show no "Put Back" for the
//! file (a macOS bug); the user can drag it out of the Trash.
//!
//! No unit test: it would put a file in the Trash of the user who runs the
//! tests. Smoke step 10.1 checks it in the app.

use std::{path::Path, sync::Arc};

use gpui_kit::App;
use sprig_ui::Trash;
use trash::{
    TrashContext,
    macos::{DeleteMethod, TrashContextExtMacos as _},
};

/// Set the [`Trash`] global of the app.
pub fn install(cx: &mut App) {
    cx.set_global(Trash(Arc::new(move_to_trash)));
}

/// Move the file or folder at `path` to the Trash.
fn move_to_trash(path: &Path) -> Result<(), String> {
    let mut context = TrashContext::new();
    context.set_delete_method(DeleteMethod::NsFileManager);
    context.delete(path).map_err(|err| err.to_string())
}
