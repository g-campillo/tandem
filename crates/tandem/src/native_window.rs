//! What Tandem asks macOS for that GPUI has no call for: the strength of the blur behind
//! the window, the display settings Tandem follows (Reduce transparency and Increase
//! contrast), Window → Bring All to Front, and menu items that stay dimmed. Every foreign
//! call of this crate is in this file and in `native_web.rs`, which shows question previews
//! in a WebKit view; the functions are safe to call from the main thread, which is where
//! GPUI runs views.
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
/// enables every item. It also puts the Services menu AppKit fills under the app menu's item
/// titled `services_title`. Call it after each `set_menus`, which builds new menus. Returns
/// `false` when there is no menu bar to change.
pub fn stop_menu_autoenable(services_title: &str) -> bool {
    imp::stop_menu_autoenable(services_title)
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
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::NSString;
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

    pub fn stop_menu_autoenable(services_title: &str) -> bool {
        // `objc2-app-kit` is built without its `NSApplication` feature, so the class is
        // found by name.
        let Some(class) = AnyClass::get(c"NSApplication") else {
            return false;
        };
        // SAFETY: this runs on the main thread. `+[NSApplication sharedApplication]` takes no
        // arguments and returns the shared instance, the live NSApplication `services_menu`
        // needs; `mainMenu` takes none and returns an NSMenu or nil, which `ready_menu_bar`
        // gets only when it is not nil, with the NSMenu or null `services_menu` returns.
        unsafe {
            let app: *mut AnyObject = msg_send![class, sharedApplication];
            if app.is_null() {
                return false;
            }
            let menu: *mut AnyObject = msg_send![app, mainMenu];
            if menu.is_null() {
                return false;
            }
            ready_menu_bar(menu, services_menu(app), services_title);
        }
        true
    }

    /// The Services menu AppKit fills, or null when there is none. AppKit keeps the first
    /// menu `setServicesMenu:` registers and ignores every later one. gpui-pre registers the
    /// Services item of each menu bar it builds, and AppKit takes that item's submenu, so this
    /// is the Services submenu of the app's first menu bar.
    ///
    /// # Safety
    /// `app` is the live shared NSApplication and this runs on the main thread.
    unsafe fn services_menu(app: *mut AnyObject) -> *mut AnyObject {
        let Some(menu_class) = AnyClass::get(c"NSMenu") else {
            return std::ptr::null_mut();
        };
        // SAFETY: `servicesMenu` takes no arguments and returns an object or nil, and
        // `isKindOfClass:` takes a class and returns a BOOL.
        unsafe {
            let services: *mut AnyObject = msg_send![app, servicesMenu];
            if services.is_null() {
                return services;
            }
            let is_menu: bool = msg_send![services, isKindOfClass: menu_class];
            if is_menu {
                services
            } else {
                std::ptr::null_mut()
            }
        }
    }

    /// Readies `bar`, a menu bar `set_menus` just built: the item titled `services_title` in
    /// its app menu gets `services`, the Services menu AppKit fills, and every other menu in
    /// `bar` stops auto-enabling.
    ///
    /// # Safety
    /// `bar` is a live NSMenu and `services` a live NSMenu or null. When either is in the
    /// menu bar, this runs on the main thread.
    unsafe fn ready_menu_bar(bar: *mut AnyObject, services: *mut AnyObject, services_title: &str) {
        // SAFETY: the caller's promise, which both functions share.
        unsafe {
            show_services_menu(bar, services, services_title);
            stop_autoenable(bar, services);
        }
    }

    /// Puts `services` under the item titled `title` in `bar`'s app menu, its first menu.
    /// Each menu bar gpui-pre builds has a new, empty Services submenu that AppKit never fills,
    /// because it fills only the first one registered (`services_menu`). So that one moves
    /// from the previous menu bar into each new one. Nothing changes when `services` is null
    /// or the app menu has no such item.
    ///
    /// # Safety
    /// As for `ready_menu_bar`.
    unsafe fn show_services_menu(bar: *mut AnyObject, services: *mut AnyObject, title: &str) {
        if services.is_null() {
            return;
        }
        let title = NSString::from_str(title);
        // SAFETY: `bar` and `services` are live NSMenus (the caller's promise).
        // `numberOfItems` returns an NSInteger; `itemAtIndex:` takes an index below it and
        // returns an NSMenuItem; `submenu` and `supermenu` return an NSMenu or nil, used only
        // when not nil; `indexOfItemWithTitle:` takes an NSString and `indexOfItemWithSubmenu:`
        // an NSMenu, and both return an index or -1, used only when not -1; `setSubmenu:`
        // takes nil or an NSMenu that is no other item's submenu, and returns nothing; and
        // `Retained::retain` gets the live `services`.
        unsafe {
            let count: isize = msg_send![bar, numberOfItems];
            if count == 0 {
                return;
            }
            let app_item: *mut AnyObject = msg_send![bar, itemAtIndex: 0isize];
            let app_menu: *mut AnyObject = msg_send![app_item, submenu];
            if app_menu.is_null() {
                return;
            }
            let index: isize = msg_send![app_menu, indexOfItemWithTitle: &*title];
            if index < 0 {
                return;
            }
            let item: *mut AnyObject = msg_send![app_menu, itemAtIndex: index];
            let shown: *mut AnyObject = msg_send![item, submenu];
            if shown == services {
                return;
            }
            // A menu is the submenu of one item at most, and AppKit throws when it is given to
            // a second, so it first leaves the previous menu bar if that one still exists. That
            // bar's item may hold the only reference to it, so it is held here until it moves.
            let _held = Retained::retain(services);
            let parent: *mut AnyObject = msg_send![services, supermenu];
            if !parent.is_null() {
                let at: isize = msg_send![parent, indexOfItemWithSubmenu: services];
                if at >= 0 {
                    let old: *mut AnyObject = msg_send![parent, itemAtIndex: at];
                    let _: () = msg_send![old, setSubmenu: std::ptr::null_mut::<AnyObject>()];
                }
            }
            let parent: *mut AnyObject = msg_send![services, supermenu];
            if parent.is_null() {
                let _: () = msg_send![item, setSubmenu: services];
            }
        }
    }

    /// Turns off `menu`'s auto-enabling, and that of each of its submenus, except the
    /// Services menu `services`, which AppKit fills and enables for the current selection
    /// itself.
    ///
    /// # Safety
    /// `menu` is a live NSMenu. When it is in the menu bar, this runs on the main thread.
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

    #[cfg(test)]
    mod tests {
        use super::ready_menu_bar;
        use objc2::msg_send;
        use objc2::rc::{Retained, autoreleasepool};
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2_foundation::NSString;
        use std::ffi::CStr;

        /// A new instance of the AppKit class `class`, made with `+new`.
        fn new(class: &CStr) -> Retained<AnyObject> {
            let class = AnyClass::get(class).expect("AppKit is loaded");
            // SAFETY: `+new` takes no arguments and returns a new instance.
            unsafe { msg_send![class, new] }
        }

        /// Adds to `menu` an item titled `title` that opens `submenu`.
        fn add_submenu(menu: &AnyObject, title: &str, submenu: &AnyObject) {
            let item = new(c"NSMenuItem");
            // SAFETY: `item` is an NSMenuItem and `menu` and `submenu` are NSMenus;
            // `setTitle:` takes an NSString, `setSubmenu:` an NSMenu with no supermenu, and
            // `addItem:` an item in no menu. All three return nothing.
            unsafe {
                let _: () = msg_send![&*item, setTitle: &*NSString::from_str(title)];
                let _: () = msg_send![&*item, setSubmenu: submenu];
                let _: () = msg_send![menu, addItem: &*item];
            }
        }

        /// A menu bar shaped like the one `set_menus` builds: the app menu, whose Services
        /// item has a new, empty submenu, then the File menu.
        fn menu_bar() -> Retained<AnyObject> {
            let bar = new(c"NSMenu");
            let app = new(c"NSMenu");
            add_submenu(&app, "Services", &new(c"NSMenu"));
            add_submenu(&bar, "Tandem", &app);
            add_submenu(&bar, "File", &new(c"NSMenu"));
            bar
        }

        /// The submenu of the item at `index` in `menu`.
        fn submenu(menu: *const AnyObject, index: isize) -> *const AnyObject {
            // SAFETY: `menu` is a live NSMenu with an item at `index`; `itemAtIndex:` returns
            // that NSMenuItem and `submenu` its NSMenu or nil.
            unsafe {
                let item: *mut AnyObject = msg_send![menu, itemAtIndex: index];
                let submenu: *mut AnyObject = msg_send![item, submenu];
                submenu
            }
        }

        fn app_menu(bar: &Retained<AnyObject>) -> *const AnyObject {
            submenu(Retained::as_ptr(bar), 0)
        }

        fn file_menu(bar: &Retained<AnyObject>) -> *const AnyObject {
            submenu(Retained::as_ptr(bar), 1)
        }

        fn services_submenu(bar: &Retained<AnyObject>) -> *const AnyObject {
            submenu(app_menu(bar), 0)
        }

        fn autoenables(menu: *const AnyObject) -> bool {
            // SAFETY: `menu` is a live NSMenu and `autoenablesItems` returns a BOOL.
            unsafe { msg_send![menu, autoenablesItems] }
        }

        #[test]
        fn each_new_menu_bar_shows_the_services_menu_appkit_fills() {
            autoreleasepool(|_| {
                // AppKit keeps the Services menu of the first menu bar and ignores the ones
                // later menu bars register.
                let first = menu_bar();
                let services = services_submenu(&first).cast_mut();
                let bar = menu_bar();
                // SAFETY: both are live NSMenus, and neither is in the menu bar.
                unsafe { ready_menu_bar(Retained::as_ptr(&bar).cast_mut(), services, "Services") };
                assert_eq!(services_submenu(&bar), services.cast_const());
                assert!(autoenables(services));
                assert!(services_submenu(&first).is_null());
                assert!(!autoenables(app_menu(&bar)));
                assert!(!autoenables(file_menu(&bar)));
            });
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::DisplayAccessibility;
    use gpui_kit::Window;

    pub fn bring_all_to_front() {}

    pub fn stop_menu_autoenable(_: &str) -> bool {
        false
    }

    pub fn display_accessibility() -> DisplayAccessibility {
        DisplayAccessibility::default()
    }

    pub fn set_blur_radius(_: &Window, _: i32) -> bool {
        false
    }
}
