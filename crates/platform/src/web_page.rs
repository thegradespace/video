//! A web page drawn by the system's own browser engine (WebKit on macOS), for pictures of it.
//!
//! Two uses. A **scene** is a page of ours, loaded from text, with no network: its clock stands still
//! until [`WebPage::run`] moves it, so every frame is drawn exactly once however long it takes. A
//! **site** is a page on the internet that is recorded while someone uses it; its window has to be on
//! screen, because WebKit stops a hidden page's own animations.
//!
//! Everything here belongs to the main thread, which must be running the app's event loop. Answers
//! arrive there later, through the closures.

#![allow(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSBackingStoreType, NSButton, NSFloatingWindowLevel, NSFont, NSImage, NSTextField, NSView, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB};
use objc2_foundation::{NSError, NSNumber, NSRunLoop, NSRunLoopCommonModes, NSString, NSTimer, NSURL, NSURLRequest};
use objc2_web_kit::{
    WKContentWorld, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType, WKSnapshotConfiguration, WKWebView,
    WKWebViewConfiguration, WKWebsiteDataStore,
};

/// How high the page of a website is, in points.
const SITE_HEIGHT: f64 = 720.0;
/// How high the strip above it is, and how many buttons it can have.
const STRIP: f64 = 52.0;
const STRIP_BUTTONS: usize = 3;

/// One picture of a page: rows from the top, four bytes a pixel (red, green, blue, unused).
#[derive(Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgbx: Vec<u8>,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

/// Where a page may go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reach {
    /// Nowhere: it shows the text it was given.
    Nowhere,
    /// This website and its subdomains, such as `example.com`.
    Site(String),
    /// Any website: only while the person's own hands are on it, to sign in for instance.
    Anywhere,
}

impl Reach {
    /// The website `address` belongs to. `None` when it is not a web address.
    pub fn site_of(address: &str) -> Option<Self> {
        let host = host(address)?;
        Some(Self::Site(host.strip_prefix("www.").unwrap_or(&host).to_owned()))
    }

    /// Whether the page itself may go to `address`.
    fn allows(&self, address: &str) -> bool {
        match self {
            Self::Nowhere => address == "about:blank",
            Self::Anywhere => host(address).is_some() || address == "about:blank",
            Self::Site(site) => host(address).is_some_and(|h| h == *site || h.strip_suffix(site.as_str()).is_some_and(|rest| rest.ends_with('.'))),
        }
    }
}

/// The host of an `http` or `https` address, in lower case.
fn host(address: &str) -> Option<String> {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"))?;
    let place = rest.split(['/', '?', '#', '\\']).next()?;
    let name = place.rsplit('@').next()?.split(':').next()?.trim_end_matches('.').to_ascii_lowercase();
    (!name.is_empty()).then_some(name)
}

/// What the guard of a page knows.
#[derive(Debug)]
struct Limits {
    reach: RefCell<Reach>,
    /// The last address it refused, until someone asks.
    refused: RefCell<Option<String>>,
    /// Whether forms that send something may be sent: only by the person.
    sends: Cell<bool>,
    /// The button of the strip that was pressed, until someone asks.
    pressed: Cell<Option<usize>>,
}

define_class!(
    // SAFETY: `NSObject` has no rules for subclasses, and `Guard` has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Limits]
    #[derive(Debug)]
    struct Guard;

    // SAFETY: the protocol asks for nothing but its methods.
    unsafe impl NSObjectProtocol for Guard {}

    impl Guard {
        // SAFETY: the signature of an action.
        #[unsafe(method(stripPressed:))]
        fn strip_pressed(&self, button: &NSButton) {
            self.ivars().pressed.set(usize::try_from(button.tag()).ok());
        }
    }

    // SAFETY: the method has the signature the protocol gives it.
    unsafe impl WKNavigationDelegate for Guard {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, view: &WKWebView, action: &WKNavigationAction, answer: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            // SAFETY: plain getters, on the main thread.
            let (request, frame, form) = unsafe { (action.request(), action.targetFrame(), action.navigationType() == WKNavigationType::FormSubmitted) };
            // SAFETY: as above.
            let part = frame.as_ref().is_some_and(|f| unsafe { !f.isMainFrame() });
            let address = request.URL().and_then(|u| u.absoluteString()).map(|a| a.to_string()).unwrap_or_default();
            let sends = form && request.HTTPMethod().is_none_or(|m| !m.to_string().eq_ignore_ascii_case("GET"));
            let reach = self.ivars().reach.borrow().clone();
            // A frame inside a website, such as a player, is part of that website's page.
            let mut fine = (reach.allows(&address) || (part && reach != Reach::Nowhere)) && (!sends || self.ivars().sends.get());
            if !fine {
                *self.ivars().refused.borrow_mut() = Some(address);
            } else if frame.is_none() {
                // a link that asks for a window of its own opens in this one
                fine = false;
                // SAFETY: as above.
                unsafe { view.loadRequest(&request) };
            }
            answer.call((if fine { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }
    }
);

/// Where websites keep cookies and sign-ins: in memory, forgotten when the last copy goes.
#[derive(Clone, Debug)]
pub struct Cookies(Retained<WKWebsiteDataStore>);

impl Cookies {
    /// None yet. `None` off the main thread.
    pub fn new() -> Option<Self> {
        let main = MainThreadMarker::new()?;
        // SAFETY: plain construction on the main thread.
        Some(Self(unsafe { WKWebsiteDataStore::nonPersistentDataStore(main) }))
    }
}

/// How a page's window is made.
struct Looks<'a> {
    /// In points.
    inside: CGSize,
    /// In pixels.
    picture: (usize, usize),
    cookies: &'a Cookies,
    /// The window's title, when it is one the person sees and uses.
    title: Option<&'a str>,
}

/// The strip above a website: what is going on, and what the person can do about it.
#[derive(Debug)]
struct Strip {
    text: Retained<NSTextField>,
    buttons: Vec<Retained<NSButton>>,
    width: f64,
}

impl Strip {
    fn new(main: MainThreadMarker, within: &NSView, width: f64, bottom: f64, target: &Guard) -> Self {
        let text = NSTextField::wrappingLabelWithString(&NSString::from_str(""), main);
        text.setFont(Some(&NSFont::systemFontOfSize(13.0)));
        text.setFrame(CGRect::new(CGPoint::new(14.0, bottom), CGSize::new(width - 28.0, STRIP)));
        within.addSubview(&text);
        let buttons = (0..STRIP_BUTTONS)
            .map(|n| {
                // SAFETY: `stripPressed:` is an action of `target`, which lives as long as the window's page.
                let b = unsafe { NSButton::buttonWithTitle_target_action(&NSString::from_str(""), Some(target), Some(sel!(stripPressed:)), main) };
                b.setTag(n as isize);
                b.setHidden(true);
                within.addSubview(&b);
                b
            })
            .collect();
        Self { text, buttons, width }
    }

    fn show(&self, text: &str, buttons: &[&str]) {
        let now = self.text.stringValue().to_string();
        let same = self.buttons.iter().enumerate().all(|(n, b)| match buttons.get(n) {
            Some(title) => !b.isHidden() && b.title().to_string() == *title,
            None => b.isHidden(),
        });
        if now == text && same {
            return;
        }
        let bottom = self.text.frame().origin.y;
        let mut right = self.width - 10.0;
        // the first is the one most people want: on the right, and Return presses it
        for (n, b) in self.buttons.iter().enumerate() {
            let title = buttons.get(n);
            b.setHidden(title.is_none());
            b.setKeyEquivalent(&NSString::from_str(if n == 0 && buttons.len() > 1 { "\r" } else { "" }));
            if let Some(title) = title {
                b.setTitle(&NSString::from_str(title));
                b.sizeToFit();
                let size = b.frame().size;
                right -= size.width;
                b.setFrameOrigin(CGPoint::new(right, bottom + (STRIP - size.height) / 2.0));
                right -= 6.0;
            }
        }
        self.text.setStringValue(&NSString::from_str(text));
        let room = (right - 24.0).max(80.0);
        let high = self.text.cell().map_or(STRIP, |c| c.cellSizeForBounds(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(room, STRIP))).height).min(STRIP);
        self.text.setFrame(CGRect::new(CGPoint::new(14.0, bottom), CGSize::new(room, (STRIP + high) / 2.0)));
    }
}

/// A page in a window of its own.
#[derive(Debug)]
pub struct WebPage {
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    guard: Retained<Guard>,
    strip: Option<Strip>,
    /// Where scripts run that the page cannot see. WebKit forgets the world, and what they left in it, unless it is held.
    apart: Retained<WKContentWorld>,
    size: (usize, usize),
}

impl WebPage {
    /// An empty page of `width` by `height`, out of sight. Nothing it stores (cookies, sign-ins) outlives it. `None` off
    /// the main thread.
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let inside = CGSize::new(width as f64, height as f64);
        Self::make(&Looks { inside, picture: (width, height), cookies: &Cookies::new()?, title: None })
    }

    /// An empty window for a website, on screen and above the others, whose pictures are `width` by `height`.
    pub fn on_screen(width: usize, height: usize, title: &str, cookies: &Cookies) -> Option<Self> {
        // high enough to read and low enough for a small screen; an upright one is as wide as a phone
        let across = SITE_HEIGHT * width as f64 / height.max(1) as f64;
        Self::make(&Looks { inside: CGSize::new(across.round(), SITE_HEIGHT), picture: (width, height), cookies, title: Some(title) })
    }

    fn make(looks: &Looks<'_>) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let strip = if looks.title.is_some() { STRIP } else { 0.0 };
        let frame = CGRect::new(CGPoint::new(-8_000.0, -8_000.0), CGSize::new(looks.inside.width, looks.inside.height + strip));
        let style = if looks.title.is_some() { NSWindowStyleMask::Titled | NSWindowStyleMask::Closable } else { NSWindowStyleMask::Borderless };
        // SAFETY: plain construction on the main thread, which `main` proves.
        let (window, view) = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(main), frame, style, NSBackingStoreType::Buffered, false);
            // The window is ours to free; without this, closing it frees it a second time.
            window.setReleasedWhenClosed(false);
            let setup = WKWebViewConfiguration::new(main);
            setup.setWebsiteDataStore(&looks.cookies.0);
            if looks.title.is_some() {
                // websites know the engine by Safari's name, and send a plain page to one they do not know
                setup.setApplicationNameForUserAgent(Some(&NSString::from_str("Version/18.0 Safari/605.1.15")));
            }
            let inside = CGRect::new(CGPoint::new(0.0, 0.0), looks.inside);
            let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(main), inside, &setup);
            (window, view)
        };
        let guard = Guard::alloc(main).set_ivars(Limits {
            reach: RefCell::new(Reach::Nowhere),
            refused: RefCell::new(None),
            sends: Cell::new(false),
            pressed: Cell::new(None),
        });
        // SAFETY: `NSObject`'s own initialiser. The view keeps a weak reference, and `guard` lives as long as the view.
        let guard: Retained<Guard> = unsafe { msg_send![super(guard), init] };
        // SAFETY: as above.
        unsafe { view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*guard))) };
        let mut strip = None;
        if let Some(title) = looks.title {
            let all = NSView::initWithFrame(NSView::alloc(main), CGRect::new(CGPoint::new(0.0, 0.0), frame.size));
            all.addSubview(&view);
            strip = Some(Strip::new(main, &all, looks.inside.width, looks.inside.height, &guard));
            window.setContentView(Some(&all));
            window.setTitle(&NSString::from_str(title));
            window.setLevel(NSFloatingWindowLevel);
            window.center();
            window.orderFrontRegardless();
        } else {
            window.setContentView(Some(&view));
            // Never put on screen: pictures come out the same, and the screen would go on listing it after it is closed.
        }
        // SAFETY: on the main thread.
        let apart = unsafe { WKContentWorld::worldWithName(&NSString::from_str("gradespace"), main) };
        Some(Self { window, view, guard, strip, apart, size: looks.picture })
    }

    /// Whether the window is still open; the person can close one that is on screen.
    pub fn open_still(&self) -> bool {
        self.window.isVisible()
    }

    /// How wide and high the page is to itself.
    pub fn points(&self) -> (f64, f64) {
        let size = self.view.frame().size;
        (size.width, size.height)
    }

    /// What the strip above a website says and which buttons it has, the first being the one to expect.
    pub fn strip(&self, text: &str, buttons: &[&str]) {
        if let Some(strip) = &self.strip {
            strip.show(text, buttons);
        }
    }

    /// Which button of the strip was pressed, once.
    pub fn pressed(&self) -> Option<usize> {
        self.guard.ivars().pressed.take()
    }

    /// Give the page to the person (`true`), who may go anywhere and send forms, or take it back, which keeps it to the
    /// website of `home`.
    pub fn hands(&self, theirs: bool, home: &str) {
        let limits = self.guard.ivars();
        limits.sends.set(theirs);
        *limits.reach.borrow_mut() = if theirs { Reach::Anywhere } else { Reach::site_of(home).unwrap_or(Reach::Nowhere) };
        if theirs {
            self.window.makeKeyAndOrderFront(None);
        }
    }

    /// Loads a page of ours. It has no address, so it can reach no files; its own text says whether it may reach the
    /// network.
    pub fn show_text(&self, html: &str) {
        *self.guard.ivars().reach.borrow_mut() = Reach::Nowhere;
        // SAFETY: on the main thread, which `self` never leaves (its fields are not `Send`).
        unsafe {
            self.view.loadHTMLString_baseURL(&NSString::from_str(html), None);
        }
    }

    /// Opens `address`, and keeps to its website from then on. `false` when it is not a web address.
    pub fn open(&self, address: &str) -> bool {
        let Some(reach) = Reach::site_of(address) else { return false };
        let Some(url) = NSURL::URLWithString(&NSString::from_str(address)) else { return false };
        *self.guard.ivars().reach.borrow_mut() = reach;
        // SAFETY: as in `show_text`.
        unsafe { self.view.loadRequest(&NSURLRequest::requestWithURL(&url)) }.is_some()
    }

    pub fn loading(&self) -> bool {
        // SAFETY: as in `show_text`.
        unsafe { self.view.isLoading() }
    }

    /// Where the page is now.
    pub fn address(&self) -> Option<String> {
        // SAFETY: as in `show_text`.
        unsafe { self.view.URL() }.and_then(|u| u.absoluteString()).map(|s| s.to_string())
    }

    /// The address the page tried to go to and was not let, once.
    pub fn refused(&self) -> Option<String> {
        self.guard.ivars().refused.borrow_mut().take()
    }

    /// Runs the body of an async function in the page. It answers with a string, or nothing.
    pub fn run(&self, script: &str, done: impl FnOnce(Result<Option<String>, String>) + 'static) {
        let Some(main) = MainThreadMarker::new() else { return };
        // SAFETY: on the main thread.
        let world = unsafe { WKContentWorld::pageWorld(main) };
        self.run_in(&world, script, done);
    }

    /// The same, where the page's own scripts cannot see or change what runs.
    pub fn run_apart(&self, script: &str, done: impl FnOnce(Result<Option<String>, String>) + 'static) {
        self.run_in(&self.apart, script, done);
    }

    fn run_in(&self, world: &WKContentWorld, script: &str, done: impl FnOnce(Result<Option<String>, String>) + 'static) {
        let done = std::cell::Cell::new(Some(done));
        let answer = RcBlock::new(move |value: *mut AnyObject, error: *mut NSError| {
            let Some(done) = done.take() else { return };
            // SAFETY: WebKit passes null or an object that lives until the block returns.
            let (value, error) = unsafe { (value.as_ref(), error.as_ref()) };
            done(match error {
                Some(e) => Err(e.localizedDescription().to_string()),
                None => Ok(value.and_then(|v| v.downcast_ref::<NSString>()).map(ToString::to_string)),
            });
        });
        // SAFETY: on the main thread; the block has the type the method asks for and WebKit keeps its own copy.
        unsafe {
            self.view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&NSString::from_str(script), None, None, world, Some(&answer));
        }
    }

    /// Takes a picture once everything the page changed so far is drawn.
    pub fn picture(&self, done: impl FnOnce(Result<Picture, String>) + 'static) {
        let Some(main) = MainThreadMarker::new() else { return };
        let (width, height) = self.size;
        let done = std::cell::Cell::new(Some(done));
        let answer = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
            let Some(done) = done.take() else { return };
            // SAFETY: as in `run`.
            let (image, error) = unsafe { (image.as_ref(), error.as_ref()) };
            done(match (image, error) {
                (Some(image), _) => pixels(image, width, height).ok_or_else(|| "the picture could not be read".to_owned()),
                (None, Some(e)) => Err(e.localizedDescription().to_string()),
                (None, None) => Err("no picture came back".to_owned()),
            });
        });
        // SAFETY: as in `run`.
        unsafe {
            let setup = WKSnapshotConfiguration::new(main);
            // The width is in points; on a Retina screen a point is two pixels.
            let scale = self.window.backingScaleFactor().max(1.0);
            setup.setSnapshotWidth(Some(&NSNumber::new_f64(width as f64 / scale)));
            setup.setAfterScreenUpdates(true);
            self.view.takeSnapshotWithConfiguration_completionHandler(Some(&setup), &answer);
        }
    }
}

/// Calls something about sixty times a second on the main thread, whatever the app's own windows do.
#[derive(Debug)]
pub(crate) struct Beat(Retained<NSTimer>);

impl Beat {
    pub(crate) fn new(work: impl Fn() + 'static) -> Self {
        let block = RcBlock::new(move |_: NonNull<NSTimer>| work());
        // SAFETY: the block is only called on this thread, whose run loop the timer is added to; the timer keeps its own
        // copy.
        let timer = unsafe { NSTimer::timerWithTimeInterval_repeats_block(1.0 / 60.0, true, &block) };
        // SAFETY: a plain call; the common modes go on while a menu is open.
        unsafe { NSRunLoop::currentRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes) };
        Self(timer)
    }
}

impl Drop for Beat {
    fn drop(&mut self) {
        self.0.invalidate();
    }
}

impl Drop for WebPage {
    fn drop(&mut self) {
        self.window.orderOut(None);
        self.window.setContentView(None);
        self.window.close();
    }
}

/// `image` drawn at `width` by `height` in sRGB.
fn pixels(image: &NSImage, width: usize, height: usize) -> Option<Picture> {
    // SAFETY: a null rectangle asks for the whole image; there is no context and there are no hints.
    let image = unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }?;
    let mut rgbx = vec![0u8; width.checked_mul(height)?.checked_mul(4)?];
    let start = NonNull::new(rgbx.as_mut_ptr())?;
    // SAFETY: `rgbx` holds `height` rows of `width * 4` bytes and outlives the context, which is dropped here.
    unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB))?;
        let info = CGImageAlphaInfo::NoneSkipLast.0 | CGImageByteOrderInfo::Order32Big.0;
        let context = CGBitmapContextCreate(start.as_ptr().cast(), width, height, 8, width * 4, Some(&space), info)?;
        CGContext::draw_image(Some(&context), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(width as f64, height as f64)), Some(&image));
    }
    Some(Picture { width, height, rgbx })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_keeps_to_its_own_website() {
        let site = Reach::site_of("https://www.example.com/start?a=1").unwrap();
        for fine in ["https://example.com/", "http://EXAMPLE.com:8080/x", "https://shop.example.com/a#b"] {
            assert!(site.allows(fine), "{fine}");
        }
        for not in [
            "https://example.com.evil.org/",
            "https://badexample.com/",
            "https://evil.org/?example.com",
            "https://example.com@evil.org/",
            "https://evil.org\\@example.com/",
            "file:///etc/hosts",
            "javascript:1",
            "",
        ] {
            assert!(!site.allows(not), "{not}");
        }
        assert!(!Reach::Nowhere.allows("https://example.com/"));
        assert!(Reach::Anywhere.allows("https://accounts.example.org/") && !Reach::Anywhere.allows("file:///etc/hosts"));
        assert_eq!(Reach::site_of("file:///Users"), None);
    }
}
