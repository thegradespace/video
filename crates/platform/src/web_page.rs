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

use std::cell::RefCell;
use std::ptr::NonNull;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSBackingStoreType, NSImage, NSWindow, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo, kCGColorSpaceSRGB};
use objc2_foundation::{NSError, NSNumber, NSString, NSURL, NSURLRequest};
use objc2_web_kit::{
    WKContentWorld, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKSnapshotConfiguration, WKWebView, WKWebViewConfiguration,
    WKWebsiteDataStore,
};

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

    // SAFETY: the method has the signature the protocol gives it.
    unsafe impl WKNavigationDelegate for Guard {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, _view: &WKWebView, action: &WKNavigationAction, answer: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            // SAFETY: plain getters, on the main thread.
            let (address, part) = unsafe { (action.request().URL().and_then(|u| u.absoluteString()), action.targetFrame().is_some_and(|f| !f.isMainFrame())) };
            let address = address.map(|a| a.to_string()).unwrap_or_default();
            let reach = self.ivars().reach.borrow();
            // A frame inside a website, such as a player, is part of that website's page.
            let fine = reach.allows(&address) || (part && *reach != Reach::Nowhere);
            if !fine {
                *self.ivars().refused.borrow_mut() = Some(address);
            }
            answer.call((if fine { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }
    }
);

/// A page in a window of its own.
#[derive(Debug)]
pub struct WebPage {
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    guard: Retained<Guard>,
    size: (usize, usize),
}

impl WebPage {
    /// An empty page of `width` by `height`. Nothing it stores (cookies, sign-ins) outlives it. `None` off the main
    /// thread.
    pub fn new(width: usize, height: usize) -> Option<Self> {
        let main = MainThreadMarker::new()?;
        let frame = CGRect::new(CGPoint::new(-8_000.0, -8_000.0), CGSize::new(width as f64, height as f64));
        // SAFETY: plain construction on the main thread, which `main` proves.
        let (window, view) = unsafe {
            let window = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(main),
                frame,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            );
            // The window is ours to free; without this, closing it frees it a second time.
            window.setReleasedWhenClosed(false);
            let setup = WKWebViewConfiguration::new(main);
            setup.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(main));
            let inside = CGRect::new(CGPoint::new(0.0, 0.0), frame.size);
            let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(main), inside, &setup);
            (window, view)
        };
        let guard = Guard::alloc(main).set_ivars(Limits { reach: RefCell::new(Reach::Nowhere), refused: RefCell::new(None) });
        // SAFETY: `NSObject`'s own initialiser. The view keeps a weak reference, and `guard` lives as long as the view.
        let guard: Retained<Guard> = unsafe { msg_send![super(guard), init] };
        // SAFETY: as above.
        unsafe { view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*guard))) };
        window.setContentView(Some(&view));
        window.orderBack(None);
        Some(Self { window, view, guard, size: (width, height) })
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
            let world = WKContentWorld::pageWorld(main);
            self.view.callAsyncJavaScript_arguments_inFrame_inContentWorld_completionHandler(&NSString::from_str(script), None, None, &world, Some(&answer));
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

impl Drop for WebPage {
    fn drop(&mut self) {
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
        assert_eq!(Reach::site_of("file:///Users"), None);
    }
}
