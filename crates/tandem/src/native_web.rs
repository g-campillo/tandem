//! The preview of a question's option: an HTML fragment Claude wrote, shown in a WebKit
//! view above GPUI's view. The page runs no JavaScript, loads nothing (its
//! Content-Security-Policy allows inline styles and `data:` images only, and its link tags
//! become `wbr` tags), keeps no data, takes no clicks and follows no link. The pure parts
//! build the page and decide what may load; the WebKit calls are in `imp`.
use gpui_kit::Hsla;
#[cfg(any(target_os = "macos", test))]
use gpui_kit::{Bounds, Pixels, Rgba};

/// The Content-Security-Policy of every preview page.
#[cfg(any(target_os = "macos", test))]
const PREVIEW_POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:";

/// The only address a preview view may load: the page `WebPreview::load` gives it, which
/// has no base URL.
#[cfg(any(target_os = "macos", test))]
const OWN_PAGE: &str = "about:blank";

/// How a preview page looks: the window's colours and interface font.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewLook {
    pub(crate) dark: bool,
    pub(crate) background: Hsla,
    pub(crate) foreground: Hsla,
    pub(crate) font: String,
}

/// `color` as a CSS colour.
#[cfg(any(target_os = "macos", test))]
fn css_color(color: Hsla) -> String {
    let rgba = Rgba::from(color);
    let byte = |channel: f32| (channel.clamp(0., 1.) * 255.).round() as u8;
    let alpha = (rgba.a.clamp(0., 1.) * 1000.).round() / 1000.;
    format!(
        "rgba({}, {}, {}, {alpha})",
        byte(rgba.r),
        byte(rgba.g),
        byte(rgba.b)
    )
}

/// `fragment` with each link tag turned into a `wbr` tag, which shows nothing and loads
/// nothing: WebKit connects to the host of a `preconnect` link whatever the policy says. The
/// HTML parser names a tag by the letters after `<` up to a space, `/` or `>`, in any case,
/// so this finds every link tag of the fragment.
#[cfg(any(target_os = "macos", test))]
fn inert_link_tags(fragment: &str) -> String {
    let bytes = fragment.as_bytes();
    let mut inert = String::with_capacity(fragment.len());
    let mut copied = 0;
    for (at, _) in fragment.match_indices('<') {
        let name = &bytes[at + 1..];
        let is_link = name.len() >= 4
            && name[..4].eq_ignore_ascii_case(b"link")
            && name.get(4).is_none_or(|end| {
                matches!(end, b'\t' | b'\n' | b'\x0C' | b'\r' | b' ' | b'/' | b'>')
            });
        if is_link {
            inert.push_str(&fragment[copied..at]);
            inert.push_str("<wbr");
            copied = at + "<link".len();
        }
    }
    inert.push_str(&fragment[copied..]);
    inert
}

/// The page for `fragment`: the policy first, so nothing in the fragment loads before it,
/// then the look, then the fragment as Claude wrote it but for its link tags. The font name
/// loses the characters that could end its CSS string or the style element.
#[cfg(any(target_os = "macos", test))]
fn preview_page(fragment: &str, look: &PreviewLook) -> String {
    let fragment = inert_link_tags(fragment);
    let font: String = look
        .font
        .chars()
        .filter(|c| !matches!(c, '"' | '<' | '>' | '\\'))
        .collect();
    let scheme = if look.dark { "dark" } else { "light" };
    let background = css_color(look.background);
    let foreground = css_color(look.foreground);
    format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" content=\"{PREVIEW_POLICY}\">\
         <meta name=\"color-scheme\" content=\"{scheme}\">\
         <style>body{{margin:16px;background:{background};color:{foreground};\
         font:13px \"{font}\",-apple-system,sans-serif;overflow-wrap:anywhere}}</style>\
         </head><body>{fragment}</body></html>"
    )
}

/// Whether a preview view may load `url`: its own page only, so links and redirects go
/// nowhere.
#[cfg(any(target_os = "macos", test))]
fn allows_navigation(url: Option<&str>) -> bool {
    url == Some(OWN_PAGE)
}

/// The AppKit frame `[x, y, width, height]` of `bounds`, which GPUI gives from the window's
/// top-left corner, in a container `container_height` points high whose y axis goes up
/// unless `flipped`.
#[cfg(any(target_os = "macos", test))]
fn appkit_frame(bounds: Bounds<Pixels>, container_height: f64, flipped: bool) -> [f64; 4] {
    let left = f64::from(f32::from(bounds.origin.x));
    let top = f64::from(f32::from(bounds.origin.y));
    let width = f64::from(f32::from(bounds.size.width)).max(0.);
    let height = f64::from(f32::from(bounds.size.height)).max(0.);
    let y = if flipped {
        top
    } else {
        container_height - top - height
    };
    [left, y, width, height]
}

pub(crate) use imp::WebPreview;

#[cfg(target_os = "macos")]
mod imp {
    use super::{PreviewLook, allows_navigation, appkit_frame, preview_page};
    use crate::native_window::gpui_view;
    use block2::DynBlock;
    use gpui_kit::{Bounds, Pixels, Window};
    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send};
    use objc2_app_kit::{NSEvent, NSResponder, NSView, NSWindowOrderingMode};
    use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString};
    use objc2_web_kit::{
        WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKWebView,
        WKWebViewConfiguration, WKWebpagePreferences, WKWebsiteDataStore,
    };
    use std::cell::{Cell, RefCell};

    define_class!(
        // SAFETY: WKWebView has no subclassing requirements, and this class adds no ivars
        // and no Drop.
        #[unsafe(super(WKWebView, NSView, NSResponder, NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "TandemPreviewWebView"]
        struct PreviewWebView;

        impl PreviewWebView {
            /// The keys stay with GPUI's view: a click in the preview does not take them.
            #[unsafe(method(acceptsFirstResponder))]
            fn accepts_first_responder(&self) -> bool {
                false
            }

            /// Clicks stay out of WebKit, which connects to a link's host when a click follows
            /// the link, before the navigation delegate refuses it.
            #[unsafe(method(mouseDown:))]
            fn mouse_down(&self, _event: &NSEvent) {}

            #[unsafe(method(mouseUp:))]
            fn mouse_up(&self, _event: &NSEvent) {}

            #[unsafe(method(rightMouseDown:))]
            fn right_mouse_down(&self, _event: &NSEvent) {}

            #[unsafe(method(rightMouseUp:))]
            fn right_mouse_up(&self, _event: &NSEvent) {}

            #[unsafe(method(otherMouseDown:))]
            fn other_mouse_down(&self, _event: &NSEvent) {}

            #[unsafe(method(otherMouseUp:))]
            fn other_mouse_up(&self, _event: &NSEvent) {}
        }
    );

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and this class adds no ivars
        // and no Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "TandemPreviewNavigation"]
        struct Navigation;

        unsafe impl NSObjectProtocol for Navigation {}

        unsafe impl WKNavigationDelegate for Navigation {
            /// Lets the preview load its own page and nothing else.
            #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
            fn decide_policy(
                &self,
                _web_view: &WKWebView,
                action: &WKNavigationAction,
                decision: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
            ) {
                // SAFETY: WebKit passes a live navigation action on the main thread.
                let request = unsafe { action.request() };
                let url = request
                    .URL()
                    .and_then(|url| url.absoluteString())
                    .map(|url| url.to_string());
                let policy = if allows_navigation(url.as_deref()) {
                    WKNavigationActionPolicy::Allow
                } else {
                    WKNavigationActionPolicy::Cancel
                };
                decision.call((policy,));
            }
        }
    );

    impl PreviewWebView {
        fn new(configuration: &WKWebViewConfiguration, mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            let frame = NSRect::new(NSPoint::new(0., 0.), NSSize::new(0., 0.));
            // SAFETY: `initWithFrame:configuration:` is WKWebView's designated initializer.
            unsafe { msg_send![super(this), initWithFrame: frame, configuration: configuration] }
        }
    }

    impl Navigation {
        fn new(mtm: MainThreadMarker) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(());
            // SAFETY: NSObject's `init`.
            unsafe { msg_send![super(this), init] }
        }
    }

    /// A WebKit view above GPUI's view, hidden until `place` puts it over the preview
    /// column.
    pub(crate) struct WebPreview {
        view: Retained<PreviewWebView>,
        /// The view's navigation delegate, which WebKit holds weakly.
        _navigation: Retained<Navigation>,
        /// The page loaded last.
        page: RefCell<Option<String>>,
        /// The frame set last.
        frame: Cell<Option<[f64; 4]>>,
    }

    impl WebPreview {
        /// A hidden preview view in `window`, above GPUI's view. `None` off the main thread
        /// or when the window has no AppKit view.
        pub(crate) fn new(window: &Window) -> Option<Self> {
            let mtm = MainThreadMarker::new()?;
            let gpui = gpui_view(window)?;
            // SAFETY: GPUI keeps its NSView alive as long as `window`, and the reference
            // does not outlive this call.
            let gpui: &NSView = unsafe { gpui.cast::<NSView>().as_ref() };
            // SAFETY: on the main thread; the superview comes back retained.
            let container = unsafe { gpui.superview() }?;
            // SAFETY: these WebKit calls run on the main thread with live objects.
            let (view, navigation) = unsafe {
                let preferences = WKWebpagePreferences::new(mtm);
                preferences.setAllowsContentJavaScript(false);
                let configuration = WKWebViewConfiguration::new(mtm);
                configuration.setDefaultWebpagePreferences(Some(&preferences));
                configuration.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
                let view = PreviewWebView::new(&configuration, mtm);
                // A force click on a link would load the link in a preview of its own.
                view.setAllowsLinkPreview(false);
                let navigation = Navigation::new(mtm);
                view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*navigation)));
                (view, navigation)
            };
            view.setHidden(true);
            container.addSubview_positioned_relativeTo(
                &view,
                NSWindowOrderingMode::Above,
                Some(gpui),
            );
            Some(Self {
                view,
                _navigation: navigation,
                page: RefCell::new(None),
                frame: Cell::new(None),
            })
        }

        /// Shows `fragment` in `look`, unless the view shows that page already.
        pub(crate) fn load(&self, fragment: &str, look: &PreviewLook) {
            let page = preview_page(fragment, look);
            if self.page.borrow().as_deref() == Some(page.as_str()) {
                return;
            }
            // SAFETY: the view is live and on the main thread. With no base URL the page
            // is `about:blank`, the only address the delegate lets it load.
            unsafe {
                self.view
                    .loadHTMLString_baseURL(&NSString::from_str(&page), None);
            }
            *self.page.borrow_mut() = Some(page);
        }

        /// Puts the view over `bounds`, in GPUI's window coordinates, and shows it.
        pub(crate) fn place(&self, bounds: Bounds<Pixels>) {
            // SAFETY: on the main thread; the superview comes back retained.
            let Some(container) = (unsafe { self.view.superview() }) else {
                return;
            };
            let frame = appkit_frame(
                bounds,
                container.bounds().size.height,
                container.isFlipped(),
            );
            if self.frame.get() != Some(frame) {
                let [x, y, width, height] = frame;
                self.view
                    .setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, height)));
                self.frame.set(Some(frame));
            }
            self.view.setHidden(false);
        }

        pub(crate) fn hide(&self) {
            self.view.setHidden(true);
        }
    }

    impl Drop for WebPreview {
        fn drop(&mut self) {
            self.view.removeFromSuperview();
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use objc2::ClassType as _;
        use objc2::sel;

        #[test]
        fn clicks_never_reach_webkit() {
            let ours = PreviewWebView::class();
            let webkit = WKWebView::class();
            for selector in [
                sel!(mouseDown:),
                sel!(mouseUp:),
                sel!(rightMouseDown:),
                sel!(rightMouseUp:),
                sel!(otherMouseDown:),
                sel!(otherMouseUp:),
            ] {
                let address = |class: &objc2::runtime::AnyClass| {
                    class
                        .instance_method(selector)
                        .map(|method| method.implementation() as *const ())
                };
                assert_ne!(
                    address(ours),
                    address(webkit),
                    "{selector:?} goes to WebKit"
                );
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::PreviewLook;
    use gpui_kit::{Bounds, Pixels, Window};

    /// No web view on this system: previews show as text.
    pub(crate) struct WebPreview;

    impl WebPreview {
        pub(crate) fn new(_: &Window) -> Option<Self> {
            None
        }

        pub(crate) fn load(&self, _: &str, _: &PreviewLook) {}

        pub(crate) fn place(&self, _: Bounds<Pixels>) {}

        pub(crate) fn hide(&self) {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px, size};

    fn look() -> PreviewLook {
        PreviewLook {
            dark: true,
            background: Hsla::black(),
            foreground: Hsla::white(),
            font: "SF Pro".to_owned(),
        }
    }

    #[test]
    fn the_policy_comes_before_the_fragment() {
        let page = preview_page("<p>Hi</p>", &look());
        let policy = page
            .find(&format!("content=\"{PREVIEW_POLICY}\""))
            .expect("the page has the policy");
        let fragment = page.find("<p>Hi</p>").expect("the page has the fragment");
        assert!(policy < fragment);
        assert!(page.contains("<body><p>Hi</p></body>"));
    }

    #[test]
    fn link_tags_become_wbr_tags() {
        let page = preview_page(
            "<link rel=\"preconnect\" href=\"https://a.example\">\
             <LINK REL=dns-prefetch HREF=https://b.example>\
             <Link\trel=preconnect href=https://c.example>\
             <link/rel=preconnect href=https://d.example>\
             <p>x</p><link>",
            &look(),
        );
        assert!(!page.to_ascii_lowercase().contains("<link"));
        assert!(page.contains("<wbr rel=\"preconnect\" href=\"https://a.example\">"));
        assert!(page.contains("<wbr REL=dns-prefetch HREF=https://b.example>"));
        assert!(page.contains("<wbr\trel=preconnect href=https://c.example>"));
        assert!(page.contains("<wbr/rel=preconnect href=https://d.example>"));
        assert!(page.contains("<p>x</p><wbr></body>"));
    }

    #[test]
    fn tags_that_only_start_like_link_stay() {
        let page = preview_page("<link-card>a link</link-card><linked>", &look());
        assert!(page.contains("<body><link-card>a link</link-card><linked></body>"));
    }

    #[test]
    fn the_page_takes_the_look() {
        let page = preview_page("", &look());
        assert!(page.contains("<meta name=\"color-scheme\" content=\"dark\">"));
        assert!(page.contains("background:rgba(0, 0, 0, 1)"));
        assert!(page.contains("color:rgba(255, 255, 255, 1)"));
        let light = preview_page(
            "",
            &PreviewLook {
                dark: false,
                ..look()
            },
        );
        assert!(light.contains("<meta name=\"color-scheme\" content=\"light\">"));
    }

    #[test]
    fn quotes_and_angle_brackets_leave_the_font_name() {
        let page = preview_page(
            "",
            &PreviewLook {
                font: "A\"b<c>\\d".to_owned(),
                ..look()
            },
        );
        assert!(page.contains("13px \"Abcd\","));
    }

    #[test]
    fn css_colours_are_bytes_and_a_rounded_alpha() {
        assert_eq!(css_color(Hsla::white()), "rgba(255, 255, 255, 1)");
        assert_eq!(css_color(Hsla::black().alpha(0.5)), "rgba(0, 0, 0, 0.5)");
    }

    #[test]
    fn only_the_own_page_may_load() {
        assert!(allows_navigation(Some("about:blank")));
        assert!(!allows_navigation(Some("https://example.com/")));
        assert!(!allows_navigation(Some("about:srcdoc")));
        assert!(!allows_navigation(Some("")));
        assert!(!allows_navigation(None));
    }

    #[test]
    fn frames_turn_over_for_appkit() {
        let bounds = Bounds::new(point(px(10.), px(20.)), size(px(300.), px(200.)));
        assert_eq!(appkit_frame(bounds, 800., false), [10., 580., 300., 200.]);
        assert_eq!(appkit_frame(bounds, 800., true), [10., 20., 300., 200.]);
    }
}
