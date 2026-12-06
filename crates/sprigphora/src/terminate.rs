//! The unsaved-changes guard (F-6) for quit requests from macOS: Dock ▸
//! Quit, logout, restart and shut down. macOS sends these to
//! `-[NSApplicationDelegate applicationShouldTerminate:]`, but gpui 0.3.15
//! does not implement it, so the app quits with no question. [`install`]
//! adds the method to gpui's app delegate class at run time.
//!
//! The method answers "later" and runs [`crate::app::quit_guard`]. The
//! guard's answer goes back to macOS with
//! `-[NSApplication replyToApplicationShouldTerminate:]`. A "no" also
//! cancels a logout or restart (macOS tells the user). A quit that the
//! guard approved already ([`approve`]) goes on at once.

use std::{
    cell::{Cell, RefCell},
    ffi::CStr,
};

use gpui_kit::{App, AsyncApp};
use objc2::{
    class, ffi, msg_send,
    runtime::{AnyClass, AnyObject, Bool, Imp, Sel},
    sel,
};

/// The app delegate class that gpui registers.
const APP_DELEGATE_CLASS: &CStr = c"GPUIApplicationDelegate";

/// Type encoding of `applicationShouldTerminate:`: returns an `NSUInteger`
/// (`Q`), takes `self` (`@`), `_cmd` (`:`) and the sender (`@`).
const SHOULD_TERMINATE_TYPES: &CStr = c"Q@:@";

/// `NSApplicationTerminateReply` values (AppKit).
const NS_TERMINATE_NOW: usize = 1;
const NS_TERMINATE_LATER: usize = 2;

thread_local! {
    /// The guard approved the quit: macOS can terminate the app.
    static APPROVED: Cell<bool> = const { Cell::new(false) };
    /// The app, to run the guard from the delegate method.
    static APP: RefCell<Option<AsyncApp>> = const { RefCell::new(None) };
}

/// The guard approved the quit: the next terminate request goes on with no
/// question.
pub fn approve() {
    APPROVED.set(true);
}

/// Add `applicationShouldTerminate:` to gpui's app delegate. Call it once,
/// on the main thread, in the running app (not in tests: they have no
/// `NSApplication`).
pub fn install(cx: &App) {
    APP.with_borrow_mut(|app| *app = Some(cx.to_async()));
    let Some(class) = AnyClass::get(APP_DELEGATE_CLASS) else {
        tracing::warn!("no gpui app delegate class: Dock quit and logout do not ask to save");
        return;
    };
    let selector = sel!(applicationShouldTerminate:);
    if class.instance_method(selector).is_some() {
        // A newer gpui implements it: do not replace its version.
        tracing::warn!("gpui implements applicationShouldTerminate: now; check the F-6 quit guard");
        return;
    }
    let method: extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize = should_terminate;
    // SAFETY: `method` has the ABI and the argument and return types that
    // `SHOULD_TERMINATE_TYPES` gives. The Objective-C runtime calls an
    // `Imp` with the types of the method encoding, so the cast to the
    // untyped `Imp` is sound. `class` is a registered class.
    let added = unsafe {
        let imp: Imp = std::mem::transmute::<
            extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize,
            Imp,
        >(method);
        ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            selector,
            imp,
            SHOULD_TERMINATE_TYPES.as_ptr(),
        )
    };
    if !added.as_bool() {
        tracing::warn!("cannot add applicationShouldTerminate:");
    }
}

/// `-[GPUIApplicationDelegate applicationShouldTerminate:]`.
extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
    if APPROVED.get() {
        return NS_TERMINATE_NOW;
    }
    let Some(cx) = APP.with_borrow(Clone::clone) else {
        return NS_TERMINATE_NOW;
    };
    // The guard shows dialogs, so it cannot run inside this call. The
    // task runs on the main thread after it, when gpui does not hold the
    // app.
    cx.foreground_executor()
        .clone()
        .spawn(async move {
            let guard = cx.update(crate::app::quit_guard);
            let approved = guard.await;
            if approved {
                approve();
            }
            reply(approved);
        })
        .detach();
    NS_TERMINATE_LATER
}

/// Tell macOS whether the app terminates (after [`NS_TERMINATE_LATER`]).
fn reply(terminate: bool) {
    // SAFETY: `NSApplication` methods on the main thread (the foreground
    // executor runs there), with the argument type AppKit declares.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let _: () = msg_send![app, replyToApplicationShouldTerminate: Bool::new(terminate)];
    }
}
