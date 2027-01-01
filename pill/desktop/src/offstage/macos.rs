//! macOS: the hidden view as a `WKWebView` of its own, in no window.
//!
//! It shares nothing with the app's: a data store that keeps nothing (`nonPersistentDataStore`), a process pool and a
//! content controller of its own, and so a web content process that no other view is in. Ending that process ends this
//! view's page and nothing else.
//!
//! The page is loaded only once the rule that stops every load but `data:` is on the view (`RULES`, compiled by WebKit the
//! first time), so there is no moment without it; where it cannot be had, there is no view. The delegate lets the view go
//! to that one page, and nowhere after. There is no UI delegate, so no window is opened and no dialog shown.

use std::cell::{Cell, OnceCell, RefCell};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::thread::LocalKey;

use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_foundation::{NSError, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::{
    WKContentRuleList, WKContentRuleListStore, WKInactiveSchedulingPolicy, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKScriptMessage, WKScriptMessageHandler, WKUserContentController,
    WKWebView, WKWebViewConfiguration, WKWebsiteDataStore,
};

use super::{lost, told, Desk, Fault, View, HANDLER};

/// Every load is stopped but one of what the page already holds, and the page itself.
const RULES: &str = r#"[{"trigger":{"url-filter":".*"},"action":{"type":"block"}},{"trigger":{"url-filter":"^data:","url-filter-is-case-sensitive":true},"action":{"type":"ignore-previous-rules"}},{"trigger":{"url-filter":"^about:blank$","url-filter-is-case-sensitive":true},"action":{"type":"ignore-previous-rules"}}]"#;
const RULES_NAME: &str = "pill-offstage-1";

thread_local! {
    /// The main thread's alone, as WebKit is.
    static DESK: RefCell<Desk<Hidden>> = const { RefCell::new(Desk::new()) };
    static COMPILED: OnceCell<Retained<WKContentRuleList>> = const { OnceCell::new() };
}

struct Heard {
    /// The view it is for.
    id: u64,
    gone_to_its_page: Cell<bool>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and this does not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "PillOffstageDelegate"]
    #[ivars = Heard]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        /// The page it is given, once. The handler is always called back.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn decide(&self, _view: &WKWebView, action: &WKNavigationAction, decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            let may = catch_unwind(AssertUnwindSafe(|| {
                // SAFETY: plain reads of an action WebKit hands over, on the main thread.
                let (in_main, to) = unsafe { (action.targetFrame().is_some_and(|frame| frame.isMainFrame()), action.request().URL()) };
                let to_its_page = to.and_then(|url| url.absoluteString()).is_some_and(|url| url.to_string() == "about:blank");
                in_main && to_its_page && !self.ivars().gone_to_its_page.replace(true)
            }))
            .unwrap_or(false);
            decision_handler.call((if may { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn ended(&self, _view: &WKWebView) {
            let _ = catch_unwind(AssertUnwindSafe(|| lost::<Hidden>(self.ivars().id, Fault::Died)));
        }
    }

    unsafe impl WKScriptMessageHandler for Delegate {
        /// Text from the page itself: never from a frame in it, were there one.
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn said(&self, _content: &WKUserContentController, message: &WKScriptMessage) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                // SAFETY: plain reads of a message WebKit hands over, on the main thread.
                let (in_main, body) = unsafe { (message.frameInfo().isMainFrame(), message.body()) };
                if let (true, Ok(said)) = (in_main, body.downcast::<NSString>()) {
                    told::<Hidden>(self.ivars().id, &said.to_string());
                }
            }));
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, id: u64) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(Heard { id, gone_to_its_page: Cell::new(false) });
        // SAFETY: NSObject's own `init`.
        unsafe { msg_send![super(this), init] }
    }
}

struct Parts {
    view: Retained<WKWebView>,
    content: Retained<WKUserContentController>,
    /// The view holds it weakly.
    delegate: Retained<Delegate>,
    ended: Cell<bool>,
}

#[derive(Clone)]
pub struct Hidden(Rc<Parts>);

impl View for Hidden {
    fn raise(id: u64, page: &str) -> Result<Self, Fault> {
        let mtm = MainThreadMarker::new().ok_or(Fault::Unavailable)?;
        let delegate = Delegate::new(mtm, id);
        // SAFETY: on the main thread, each call as WebKit documents it; what is newer than the oldest macOS Pill runs on is
        // asked for first.
        let hidden = unsafe {
            let content = WKUserContentController::new(mtm);
            content.addScriptMessageHandler_name(ProtocolObject::from_ref(&*delegate), &NSString::from_str(HANDLER));
            let config = WKWebViewConfiguration::new(mtm);
            config.setWebsiteDataStore(&WKWebsiteDataStore::nonPersistentDataStore(mtm));
            // What macOS 12 and later do by themselves, and 11 only when told.
            #[allow(deprecated)]
            config.setProcessPool(&objc2_web_kit::WKProcessPool::new(mtm));
            config.setUserContentController(&content);
            let preferences = config.preferences();
            preferences.setJavaScriptCanOpenWindowsAutomatically(false);
            // A view in no window is otherwise put to sleep.
            if preferences.respondsToSelector(sel!(setInactiveSchedulingPolicy:)) {
                preferences.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
            }
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
            let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &config);
            view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            Self(Rc::new(Parts { view, content, delegate, ended: Cell::new(false) }))
        };
        with_rules(mtm, id, {
            let (hidden, page) = (hidden.clone(), NSString::from_str(page));
            move |rules| {
                if !hidden.0.ended.get() {
                    // SAFETY: as above.
                    unsafe {
                        hidden.0.content.addContentRuleList(rules);
                        hidden.0.view.loadHTMLString_baseURL(&page, None);
                    }
                }
            }
        })?;
        Ok(hidden)
    }

    fn run(&self, js: &str) {
        // SAFETY: on the main thread; what it evaluates to is nobody's concern.
        unsafe { self.0.view.evaluateJavaScript_completionHandler(&NSString::from_str(js), None) };
    }

    fn end(self) {
        let Parts { view, content, delegate, ended } = &*self.0;
        if ended.replace(true) {
            return;
        }
        // This may be a word of WebKit's to the delegate about this very view: both outlast it.
        let _ = (Retained::autorelease_ptr(view.clone()), Retained::autorelease_ptr(delegate.clone()));
        // SAFETY: on the main thread; a selector is sent only where it is there, and each of these takes and gives nothing.
        unsafe {
            view.setNavigationDelegate(None);
            content.removeScriptMessageHandlerForName(&NSString::from_str(HANDLER));
            view.stopLoading();
            // At once, whatever it is doing. WebKit has these two and documents neither; without them the process ends
            // as its view is let go.
            if view.respondsToSelector(sel!(_killWebContentProcessAndResetState)) {
                let _: () = msg_send![&**view, _killWebContentProcessAndResetState];
            } else if view.respondsToSelector(sel!(_killWebContentProcess)) {
                let _: () = msg_send![&**view, _killWebContentProcess];
            }
        }
    }

    fn desk() -> &'static LocalKey<RefCell<Desk<Self>>> {
        &DESK
    }
}

/// Calls `then` with the compiled rules: now, or once WebKit has compiled them. View `id` is lost if it cannot.
fn with_rules(mtm: MainThreadMarker, id: u64, then: impl Fn(&WKContentRuleList) + 'static) -> Result<(), Fault> {
    if let Some(rules) = COMPILED.with(|rules| rules.get().cloned()) {
        then(&rules);
        return Ok(());
    }
    // SAFETY: on the main thread, as WebKit documents it.
    let store = unsafe { WKContentRuleListStore::defaultStore(mtm) }.ok_or(Fault::Unavailable)?;
    let compiled = RcBlock::new(move |rules: *mut WKContentRuleList, _error: *mut NSError| {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: the list WebKit hands over, or null.
            match unsafe { Retained::retain(rules) } {
                Some(rules) => {
                    COMPILED.with(|kept| drop(kept.set(rules.clone())));
                    then(&rules);
                }
                None => lost::<Hidden>(id, Fault::Unavailable),
            }
        }));
    });
    // SAFETY: as above; the block is kept by WebKit until it has called it, on the main thread.
    unsafe { store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(Some(&NSString::from_str(RULES_NAME)), Some(&NSString::from_str(RULES)), Some(&compiled)) };
    Ok(())
}
