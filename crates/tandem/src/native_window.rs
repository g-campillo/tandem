//! What Tandem asks macOS for that GPUI has no call for: the strength of the blur behind the
//! window, the display settings Tandem follows (Reduce transparency and Increase contrast),
//! Window → Bring All to Front, and menu items that stay dimmed. Every foreign call of this crate is in this file and in
//! `native_web.rs`, which shows question previews in a WebKit view; the functions are safe to
//! call from the main thread, which is where GPUI runs views.
//!
//! Opacity is drawn by Tandem itself, as the alpha of its backgrounds
//! (`appearance::PaletteLook`): panels and popups let the blur behind the window show
//! through, and text stays opaque.
//!
//! Blur strength is the window server's background blur radius, set with the private
//! `CGSSetWindowBackgroundBlurRadius`, as iTerm2, kitty and Alacritty do. The symbol is
//! looked up when it is needed, so a system without it is reported, not a crash.
//!
//! The display settings come from `NSWorkspace`, and Bring All to Front and the menu bar
//! from `NSApplication`; both classes are looked up by name, so a system without them reports
//! both settings off, brings nothing to the front and leaves every menu item enabled.
use gpui_kit::Window;

/// The macOS display settings Tandem follows (System Settings → Accessibility → Display).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayAccessibility {
    pub reduce_transparency: bool,
    pub increase_contrast: bool,
}

/// Reads the display settings now. Tandem reads them at launch and each time one of its
/// windows comes to the front, which is when a change made in System Settings arrives.
pub fn display_accessibility() -> DisplayAccessibility {
    imp::display_accessibility()
}

/// Sets the radius of the blur the window server draws behind `window`; 0 turns it off.
/// The blur shows wherever the window is not opaque. Returns `false` when this system has
/// no such call or refused it, and the caller should fall back to GPUI's built-in blur.
pub fn set_blur_radius(window: &Window, radius: i32) -> bool {
    imp::set_blur_radius(window, radius.max(0))
}

/// Brings every Tandem window in front of other apps' windows, keeping their order (Window →
/// Bring All to Front).
pub fn bring_all_to_front() {
    imp::bring_all_to_front()
}

/// Makes the menu bar show each item's own enabled state: AppKit otherwise asks GPUI, which
/// enables every item. Call it after each `set_menus`, which builds new menus. Returns
/// `false` when there is no menu bar to change.
pub fn stop_menu_autoenable() -> bool {
    imp::stop_menu_autoenable()
}

/// GPUI's view in a window: the NSView GPUI draws into. `native_web` puts the preview's
/// web view above it.
#[cfg(target_os = "macos")]
pub(crate) use imp::view as gpui_view;

#[cfg(target_os = "macos")]
mod imp {
    use super::DisplayAccessibility;
    use gpui_kit::Window;
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::ffi::{CStr, c_void};
    use std::ptr::NonNull;

    /// GPUI's view in the window: the `NSView` whose layer GPUI renders into.
    pub fn view(window: &Window) -> Option<NonNull<AnyObject>> {
        // `Window` also has a method of its own named `window_handle`.
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::AppKit(handle) => Some(handle.ns_view.cast()),
            _ => None,
        }
    }

    /// The `NSWindow` that holds `view`, if it is in one.
    fn ns_window(view: NonNull<AnyObject>) -> Option<NonNull<AnyObject>> {
        // SAFETY: `view` is a live NSView (GPUI keeps it for as long as the `Window`
        // exists), `-[NSView window]` takes no arguments and returns an object or nil,
        // and this runs on the main thread.
        let window: *mut AnyObject = unsafe { msg_send![view.as_ptr(), window] };
        NonNull::new(window)
    }

    pub fn bring_all_to_front() {
        // `objc2-app-kit` is built without its `NSApplication` feature, so the class is
        // found by name.
        let Some(class) = AnyClass::get(c"NSApplication") else {
            return;
        };
        // SAFETY: this runs on the main thread. `+[NSApplication sharedApplication]` takes no
        // arguments and returns the shared instance, and `-[NSApplication arrangeInFront:]`
        // takes a sender, which may be nil, and returns nothing.
        unsafe {
            let app: *mut AnyObject = msg_send![class, sharedApplication];
            if app.is_null() {
                return;
            }
            let _: () = msg_send![app, arrangeInFront: std::ptr::null_mut::<AnyObject>()];
        }
    }

    pub fn stop_menu_autoenable() -> bool {
        // `objc2-app-kit` is built without its `NSApplication` feature, so the class is
        // found by name.
        let Some(class) = AnyClass::get(c"NSApplication") else {
            return false;
        };
        // SAFETY: this runs on the main thread. `+[NSApplication sharedApplication]` takes no
        // arguments and returns the shared instance, the live NSApplication `services_menu`
        // needs; `mainMenu` takes none and returns an NSMenu or nil; `servicesMenu` and
        // `setServicesMenu:` are sent by `services_menu`.
        unsafe {
            let app: *mut AnyObject = msg_send![class, sharedApplication];
            if app.is_null() {
                return false;
            }
            let menu: *mut AnyObject = msg_send![app, mainMenu];
            if menu.is_null() {
                return false;
            }
            let services = services_menu(app);
            stop_autoenable(menu, services);
        }
        true
    }

    /// The Services menu as an NSMenu, or null when there is none. gpui-pre registers the
    /// Services item, an NSMenuItem, with `setServicesMenu:`, which wants the item's NSMenu,
    /// so AppKit neither fills that menu nor reports it back. This hands AppKit the submenu
    /// instead, after each `set_menus`, and returns it.
    ///
    /// # Safety
    /// `app` is the live shared NSApplication and this runs on the main thread.
    unsafe fn services_menu(app: *mut AnyObject) -> *mut AnyObject {
        // SAFETY: `servicesMenu` takes no arguments and returns an object or nil;
        // `isKindOfClass:` takes a class and returns a BOOL; `submenu` returns an NSMenu or
        // nil; `setServicesMenu:` takes an NSMenu and returns nothing.
        unsafe {
            let services: *mut AnyObject = msg_send![app, servicesMenu];
            let Some(item_class) = AnyClass::get(c"NSMenuItem") else {
                return services;
            };
            if services.is_null() {
                return services;
            }
            let is_item: bool = msg_send![services, isKindOfClass: item_class];
            if !is_item {
                return services;
            }
            let submenu: *mut AnyObject = msg_send![services, submenu];
            if !submenu.is_null() {
                let _: () = msg_send![app, setServicesMenu: submenu];
            }
            submenu
        }
    }

    /// Turns off `menu`'s auto-enabling, and that of each of its submenus, except the
    /// Services menu `services`, which AppKit fills and enables for the current selection
    /// itself.
    ///
    /// # Safety
    /// `menu` is a live NSMenu and this runs on the main thread.
    unsafe fn stop_autoenable(menu: *mut AnyObject, services: *mut AnyObject) {
        // SAFETY: `menu` is a live NSMenu (the caller's promise). `setAutoenablesItems:`
        // takes a BOOL and returns nothing, `numberOfItems` returns an NSInteger, `itemAtIndex:`
        // takes an index below it and returns an NSMenuItem, and `submenu` returns an NSMenu or
        // nil, which the recursion gets only when it is not nil.
        unsafe {
            let _: () = msg_send![menu, setAutoenablesItems: false];
            let count: isize = msg_send![menu, numberOfItems];
            for index in 0..count {
                let item: *mut AnyObject = msg_send![menu, itemAtIndex: index];
                if item.is_null() {
                    continue;
                }
                let submenu: *mut AnyObject = msg_send![item, submenu];
                if !submenu.is_null() && submenu != services {
                    stop_autoenable(submenu, services);
                }
            }
        }
    }

    pub fn display_accessibility() -> DisplayAccessibility {
        // `objc2-app-kit` is built without its `NSWorkspace` feature, so the class is found
        // by name.
        let Some(class) = AnyClass::get(c"NSWorkspace") else {
            return DisplayAccessibility::default();
        };
        // SAFETY: this runs on the main thread. `+[NSWorkspace sharedWorkspace]` takes no
        // arguments and returns the shared instance; both getters take none and return
        // `BOOL`, which `msg_send!` turns into `bool`.
        unsafe {
            let workspace: *mut AnyObject = msg_send![class, sharedWorkspace];
            if workspace.is_null() {
                return DisplayAccessibility::default();
            }
            DisplayAccessibility {
                reduce_transparency: msg_send![
                    workspace,
                    accessibilityDisplayShouldReduceTransparency
                ],
                increase_contrast: msg_send![workspace, accessibilityDisplayShouldIncreaseContrast],
            }
        }
    }

    type MainConnection = unsafe extern "C" fn() -> i32;
    type SetBlurRadius = unsafe extern "C" fn(i32, i32, i32) -> i32;

    /// The address of a function in a library the app has loaded, or null.
    fn symbol(name: &CStr) -> *mut c_void {
        // SAFETY: `name` is a valid C string and RTLD_DEFAULT searches the images that
        // are already loaded; nothing is loaded or run.
        unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) }
    }

    pub fn set_blur_radius(window: &Window, radius: i32) -> bool {
        let Some(ns_window) = view(window).and_then(ns_window) else {
            return false;
        };
        let connection = symbol(c"CGSMainConnectionID");
        let set_radius = symbol(c"CGSSetWindowBackgroundBlurRadius");
        if connection.is_null() || set_radius.is_null() {
            return false;
        }
        // SAFETY: `ns_window` is a live NSWindow on the main thread and `windowNumber`
        // returns an NSInteger.
        let number: isize = unsafe { msg_send![ns_window.as_ptr(), windowNumber] };
        let Ok(number) = i32::try_from(number) else {
            return false;
        };
        if number <= 0 {
            // The window is not known to the window server yet.
            return false;
        }
        // SAFETY: both addresses were just resolved, and these are the C signatures of the
        // two CoreGraphics functions: `int CGSMainConnectionID(void)` and
        // `CGError CGSSetWindowBackgroundBlurRadius(int connection, int window, int radius)`.
        // The call only changes how the window server draws this app's own window.
        unsafe {
            let connection: MainConnection = std::mem::transmute(connection);
            let set_radius: SetBlurRadius = std::mem::transmute(set_radius);
            set_radius(connection(), number, radius) == 0
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::DisplayAccessibility;
    use gpui_kit::Window;

    pub fn bring_all_to_front() {}

    pub fn stop_menu_autoenable() -> bool {
        false
    }

    pub fn display_accessibility() -> DisplayAccessibility {
        DisplayAccessibility::default()
    }

    pub fn set_blur_radius(_: &Window, _: i32) -> bool {
        false
    }
}
