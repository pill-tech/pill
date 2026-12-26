import UIKit
import Capacitor
import ObjectiveC.runtime
import PillCore
import UserNotifications
import WebKit

/// The bridge with Pill's own plugin. `PillNativePlugin` lives in the app rather than in an npm package, so the bridge
/// does not find it in `capacitor.config.json` and it is registered here, before the web view loads.
final class MainViewController: CAPBridgeViewController {
    /// The theme the chrome wears: from the bridge's load, the one the page gave on the last launch (see
    /// `savedAppearance`), then whatever `PillNative.setAppearance` gives.
    private var appliedAppearance: (mode: String, followsSystem: Bool)?
    /// Holds the web view's document scroll at its top (kept here: the scroll view holds its delegate weakly).
    private var scrollLock: DocumentScrollLock?
    /// Hands a trackpad's pinch to the page (`pill:trackpad-pinch`): kept here, the recognizer holds its target weakly.
    private var trackpadPinch: TrackpadPinchBridge?
    /// The same for two fingers on the glass, over an HTML file's sandboxed frame alone.
    private var framePinch: TrackpadPinchBridge?

    /// The page's own plugin, told what is chosen in the edit menu.
    private weak var pillNative: PillNativePlugin?

    override var preferredStatusBarStyle: UIStatusBarStyle {
        guard let state = appliedAppearance, !state.followsSystem else { return .default }
        return state.mode == "paper" ? .darkContent : .lightContent
    }

    // MARK: Hardware keyboard shortcuts

    /// The app's own key commands (`KeyCommands.swift`), made once: holding ⌘ lists them in iPadOS's shortcut overlay.
    private lazy var pillKeyCommands: [UIKeyCommand] = PillKeyCommand.keyCommands(action: #selector(handlePillKeyCommand(_:)))

    override var canBecomeFirstResponder: Bool { true }

    /// Drops a held command's repeats where UIKit still repeats it (before iOS 26, or an older SDK).
    private var legacyRepeatGate = PillKeyCommandRepeatGate()

    /// WebKit's content view (the first responder while the page has the focus) passes up to the web view and then here,
    /// so the commands are found from anywhere in the page. Only key commands are added: the web view's own trackpad
    /// pointer interaction (hover, the pointer's shape) stays WebKit's.
    override var keyCommands: [UIKeyCommand]? {
        (super.keyCommands ?? []) + pillKeyCommands
    }

    /// Hands the page the command's fixed `pill:shortcut` event; the page's own guards (`shell/shortcuts.ts`) decide
    /// whether it runs. Nothing for a command not in the catalog, or before there is a web view. UIKit calls a key
    /// command's action on the main thread (this controller is main-actor isolated), where the web view is used.
    @objc private func handlePillKeyCommand(_ command: UIKeyCommand) {
        guard let shortcut = PillKeyCommand.from(command), let webView else { return }
        // On iOS 26 with its SDK the command never repeats (`repeatBehavior = .nonRepeatable`, KeyCommands.swift);
        // before it, a held key's repeats are dropped here.
        #if compiler(>=6.2)
        if #available(iOS 26.0, *) {
            // UIKit does not repeat it.
        } else if legacyRepeatGate.shouldDrop(id: shortcut.rawValue, now: ProcessInfo.processInfo.systemUptime) {
            return
        }
        #else
        if legacyRepeatGate.shouldDrop(id: shortcut.rawValue, now: ProcessInfo.processInfo.systemUptime) {
            return
        }
        #endif
        webView.evaluateJavaScript(shortcut.script, completionHandler: nil)
    }

    /// A key let go (or its press called off): the next press of the same command is a new one, never a repeat.
    override func pressesEnded(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        legacyRepeatGate.reset()
        super.pressesEnded(presses, with: event)
    }

    override func pressesCancelled(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        legacyRepeatGate.reset()
        super.pressesCancelled(presses, with: event)
    }

    // MARK: Selected words

    /// What the page offers for the words selected in it now (`PillNative.setSelectionActions`).
    private var selectionActions = SelectionActions.none

    /// Main thread only. The menu is made again, so one already built never shows what the last words were offered.
    func offerSelectionActions(_ next: SelectionActions) {
        guard next != selectionActions else { return }
        selectionActions = next
        UIMenuSystem.context.setNeedsRebuild()
    }

    /// Cite beside Copy in the system's edit menu, and Add to vocabulary after it. WebKit's content view passes the menu
    /// up to the web view and then here, as it does the key commands. The main menu (an iPad's menu bar) is never changed.
    override func buildMenu(with builder: UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard builder.system == .context else { return }
        if selectionActions.cite {
            let cite = UICommand(title: "Cite", action: #selector(handleSelectionCite(_:)))
            builder.insertChild(UIMenu(identifier: Self.citeMenu, options: .displayInline, children: [cite]), atStartOfMenu: .standardEdit)
        }
        if selectionActions.vocab {
            let vocab = UICommand(title: "Add to vocabulary", action: #selector(handleSelectionVocab(_:)))
            builder.insertSibling(UIMenu(identifier: Self.vocabMenu, options: .displayInline, children: [vocab]), afterMenu: .standardEdit)
        }
    }

    private static let citeMenu = UIMenu.Identifier("dev.pill.app.selection.cite")
    private static let vocabMenu = UIMenu.Identifier("dev.pill.app.selection.vocab")

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(handleSelectionCite(_:)) { return selectionActions.cite }
        if action == #selector(handleSelectionVocab(_:)) { return selectionActions.vocab }
        return super.canPerformAction(action, withSender: sender)
    }

    @objc private func handleSelectionCite(_ sender: Any?) { pillNative?.selectionActionChosen("cite") }

    @objc private func handleSelectionVocab(_ sender: Any?) { pillNative?.selectionActionChosen("vocab") }

    // Capacitor 9 enables WebKit Element Fullscreen (`isElementFullscreenEnabled = true`) while assigning `view = webView`
    // inside `CAPBridgeViewController.loadView()` (final). Inside SwiftUI's `UIViewControllerRepresentable` (`CapacitorView`),
    // calling `element.requestFullscreen()` causes `WKFullScreenWindowController` to reparent `webView` while
    // `MainViewController.parent` is still SwiftUI's `UIHostingController`, crashing UIKit with
    // `UIViewControllerHierarchyInconsistency`. Disabling Element Fullscreen matches iPhone Safari/PWA so Video.js 10 uses
    // native `AVPlayerViewController` fullscreen (`video.webkitSetPresentationMode("fullscreen")`) without detaching `webView`.
    override func webViewConfiguration(for instanceConfiguration: InstanceConfiguration) -> WKWebViewConfiguration {
        let config = super.webViewConfiguration(for: instanceConfiguration)
        config.preferences.isElementFullscreenEnabled = false
        return config
    }

    override func capacitorDidLoad() {
        super.capacitorDidLoad()
        // First, before the page loads: only the app's own main frame reaches the bridge, never an iframe.
        guardBridgeMessages()
        let plugin = PillNativePlugin()
        bridge?.registerPluginInstance(plugin)
        pillNative = plugin

        // Until the page says, the theme it last gave (Pill's Dark default before it ever has) dresses the frames before
        // it paints: no white flash, and status-bar icons that read on the ground. System stays unpinned, so a page on
        // System still reads the phone's own scheme when it loads.
        webView?.isOpaque = false
        let saved = Self.savedAppearance()
        paint(mode: saved.mode, followsSystem: saved.followsSystem)

        // Back is the app's own: a swipe in from the left edge (`shell/swipeBack.ts`) takes the app's one Back, which also
        // goes up from a screen opened with no history behind it. WebKit's back gesture only walks the history, and with
        // both on one swipe would go back twice, so it stays off.
        webView?.allowsBackForwardNavigationGestures = false

        // The document itself never scrolls (`shell/viewport.ts`): the shell is drawn at what the keyboard leaves and slid
        // above it. WebKit would still pan the web view's own scroll view to reveal a focused field near the foot, and
        // the page then thrown back down by `--vv-top`: the whole app jumping, a void over the keys (#22178). The panes'
        // own scrollers (the transcript, a sheet's body) are scroll views of their own, untouched.
        if let scrollView = webView?.scrollView {
            let lock = DocumentScrollLock()
            lock.install(on: scrollView)
            scrollLock = lock
        }

        // A Magic Keyboard's (or any trackpad's) pinch over a file's canvas zooms the file, as a Mac's does: WebKit sends
        // the page no Ctrl+wheel and no gesture events for it on iPadOS, and would zoom the whole app instead.
        if let webView {
            let pinch = TrackpadPinchBridge()
            pinch.install(on: webView)
            trackpadPinch = pinch
            // Two fingers over a web page's frame (an origin of its own): it keeps those touches, so Pill's page never
            // hears them. A picture or a PDF is pinched by its own pointer events: this one leaves both alone.
            let frame = TrackpadPinchBridge(touches: .direct, within: TrackpadPinchBridge.frameSelector)
            frame.install(on: webView)
            framePinch = frame
        }

        // The keyboard's form bar (`^ v ✓`) only steps between fields the app already moves through itself; without
        // it the keys sit flush under the composer and the bar's ~44pt goes back to the page (`--kb` follows the
        // keyboard's own frame). The iPad shortcut strip (`inputAssistantItem`: undo, paste, QuickType) stays.
        KeyboardAccessoryBar.hide(in: webView)

        // Creating the bridge made Capacitor's notification router the delegate (`ios.handleApplicationNotifications`
        // defaults to true); Pill's handler answers the lock-screen actions and routes taps, so it takes over again.
        UNUserNotificationCenter.current().delegate = QuickApproveHandler.shared
    }

    /// Where the first page loads from, asked once the bridge is made and before `viewDidLoad` loads it: an in-app UI update
    /// in use, else the app's own bundle. In place of Capacitor's, which would take any folder kept in its settings, and
    /// those can be written from the page.
    override func updateAppLocationIfNeeded() {
        PillOta.shared.attach(self)
    }

    /// Puts `BridgeMessageGuard` in front of Capacitor's "bridge" script message handler. WebKit hands that handler
    /// messages from every frame, and Capacitor (pinned at 9.1.1) checks neither the frame nor its origin, so a sandboxed
    /// `HtmlView` iframe could otherwise call `PillNative`. Capacitor registers the handler on its delegation handler's
    /// content controller (the web view's own) when it creates it; this swaps it for the guard, which passes on only
    /// main-frame messages from the app's origin. Should Capacitor's handler ever not be found, the bridge is left with
    /// no handler at all: closed, never open.
    private func guardBridgeMessages() {
        let name = BridgeFrameGuard.handlerName
        guard let capacitor = bridge as? CapacitorBridge else {
            assertionFailure("no CapacitorBridge: the bridge message guard is not installed")
            webView?.configuration.userContentController.removeScriptMessageHandler(forName: name)
            return
        }
        let handler = capacitor.webViewDelegationHandler
        let controller = handler.contentController
        controller.removeScriptMessageHandler(forName: name)
        let origins = [capacitor.config.localURL, capacitor.config.serverURL]
        controller.add(BridgeMessageGuard(forward: handler, appOrigins: origins), name: name)
    }

    // `capacitorDidLoad` runs before the view has a window, so the window's style (which the status bar follows under
    // SwiftUI) is set here, as soon as there is one and before the first frame shows. `viewDidAppear` paints again in
    // case the hosting controller does not pass this call down.
    override func viewIsAppearing(_ animated: Bool) {
        super.viewIsAppearing(animated)
        repaint()
        // Normally done already in `capacitorDidLoad`; a no-op then. Catches a content view that was not there yet.
        KeyboardAccessoryBar.hide(in: webView)
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        repaint()
    }

    /// The theme the chrome wears, again: a theme given before the view had a window reaches the window.
    private func repaint() {
        if let state = appliedAppearance {
            paint(mode: state.mode, followsSystem: state.followsSystem)
        }
    }

    /// The app's own chrome follows the page's theme, now and from the next cold launch on. Main thread only.
    func applyAppearance(mode: String, followsSystem: Bool) {
        let state: [String: Any] = ["mode": mode, "followsSystem": followsSystem]
        UserDefaults.standard.set(state, forKey: Self.appearanceKey)
        paint(mode: mode, followsSystem: followsSystem)
    }

    private static let appearanceKey = "pill.appearance"
    private static let ink = UIColor(red: 0x12 / 255, green: 0x13 / 255, blue: 0x11 / 255, alpha: 1)
    private static let paper = UIColor(red: 0xF4 / 255, green: 0xF4 / 255, blue: 0xF1 / 255, alpha: 1)

    /// The theme the page last gave, kept on this device; the page's own default (Dark) before it ever has.
    private static func savedAppearance() -> (mode: String, followsSystem: Bool) {
        let saved = UserDefaults.standard.dictionary(forKey: appearanceKey)
        guard let mode = saved?["mode"] as? String, mode == "ink" || mode == "paper" else { return ("ink", false) }
        return (mode, saved?["followsSystem"] as? Bool ?? false)
    }

    /// The interface style (and so the status bar, through the window) and the ground behind the web view. Explicit
    /// Light or Dark pins the style; System leaves it unspecified, so the web view keeps reading the phone's scheme,
    /// and the ground follows the phone too.
    private func paint(mode: String, followsSystem: Bool) {
        appliedAppearance = (mode, followsSystem)
        let isLight = mode == "paper"
        let style: UIUserInterfaceStyle = followsSystem ? .unspecified : (isLight ? .light : .dark)
        let bg = followsSystem
            ? UIColor { $0.userInterfaceStyle == .light ? Self.paper : Self.ink }
            : (isLight ? Self.paper : Self.ink)
        overrideUserInterfaceStyle = style
        view.window?.overrideUserInterfaceStyle = style
        view.backgroundColor = bg
        webView?.backgroundColor = bg
        webView?.scrollView.backgroundColor = bg
        // The window's root (SwiftUI's hosting controller) decides the status bar, not this child.
        setNeedsStatusBarAppearanceUpdate()
        view.window?.rootViewController?.setNeedsStatusBarAppearanceUpdate()
    }
}

/// What the page offers for the words selected in it: the edit menu's items of its own.
struct SelectionActions: Equatable {
    var cite: Bool
    var vocab: Bool

    static let none = SelectionActions(cite: false, vocab: false)
}

/// Stands in for Capacitor's "bridge" script message handler and passes on only messages `BridgeFrameGuard` allows: from
/// the main frame, at one of the app's own origins. Every other message (an iframe's, sandboxed or not) is dropped
/// silently; the page's own calls are untouched. Holds Capacitor's handler weakly: the bridge owns it, and the content
/// controller (which owns this guard) is owned by that handler.
final class BridgeMessageGuard: NSObject, WKScriptMessageHandler {
    private weak var forward: WKScriptMessageHandler?
    private let appOrigins: [URL]

    init(forward: WKScriptMessageHandler, appOrigins: [URL]) {
        self.forward = forward
        self.appOrigins = appOrigins
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        let frame = message.frameInfo
        let origin = frame.securityOrigin
        guard BridgeFrameGuard.allows(
            isMainFrame: frame.isMainFrame,
            scheme: origin.protocol,
            host: origin.host,
            port: origin.port,
            appOrigins: appOrigins
        ) else { return }
        forward?.userContentController(userContentController, didReceive: message)
    }
}

/// Hides the bar WebKit puts above the keyboard for a focused field (`^ v ✓`): the same result as `@capacitor/keyboard`'s
/// `hideFormAccessoryBar`, by another way. The plugin replaces `inputAccessoryView`'s implementation on WebKit's content
/// view class itself (`method_setImplementation`), for every web view in the process. Here one subclass per content view
/// class is registered once at runtime (`objc_allocateClassPair`), adding only a public `UIResponder.inputAccessoryView`
/// getter that returns `nil`, and this web view's content view alone is moved onto it (`object_setClass`); WebKit's own
/// class is never changed. No private selector is named or called; the content view is found by its class's name alone.
/// Main thread only (UIKit, and the one-time class registration).
@MainActor
enum KeyboardAccessoryBar {
    /// Ends the name of the subclass a content view is moved onto: one per original class, registered once.
    static let suffix = "PillNoAccessory"
    /// Key-value observing's own subclasses: never moved onto another class, or observing would break.
    static let kvoPrefix = "NSKVONotifying_"
    /// WebKit's content view (`WKContentView`, or a later name in its family), the field's first responder.
    static let contentPrefix = "WKContent"

    /// Moves the web view's content view onto the subclass. Idempotent: a content view already on it is left as it
    /// is. Returns whether the bar is hidden now; a debug build logs why when it is not (`missed`).
    @discardableResult
    static func hide(in webView: WKWebView?) -> Bool {
        guard let webView else { return missed("no web view") }
        var seen: [String] = []
        for view in webView.scrollView.subviews {
            guard let original: AnyClass = object_getClass(view) else { continue }
            let name = NSStringFromClass(original)
            seen.append(name)
            // A KVO subclass of the content view is recognised as one, then left alone.
            let unwrapped = name.hasPrefix(kvoPrefix) ? String(name.dropFirst(kvoPrefix.count)) : name
            guard unwrapped.hasPrefix(contentPrefix) else { continue }
            if name.hasSuffix(suffix) { return true }
            if name.hasPrefix(kvoPrefix) { return missed("the content view is a KVO subclass, left alone: \(name)") }
            guard let subclass = subclass(of: original, named: name + suffix) else {
                return missed("no subclass could be registered for \(name)")
            }
            object_setClass(view, subclass)
            return true
        }
        // Before the content view exists this is expected (`viewIsAppearing` tries again); after it, WebKit may have
        // renamed its content view's class, and `contentPrefix` no longer finds it.
        return missed("no content view among the scroll view's subviews: \(seen)")
    }

    /// `false`, the bar still shown, said in a debug build's console and nowhere else.
    private static func missed(_ why: String) -> Bool {
        #if DEBUG
        NSLog("KeyboardAccessoryBar: form bar not hidden: %@", why)
        #endif
        return false
    }

    /// `<original>PillNoAccessory`, made and registered the first time, with only `inputAccessoryView` overridden.
    private nonisolated static func subclass(of original: AnyClass, named name: String) -> AnyClass? {
        if let existing = objc_getClass(name) as? AnyClass { return existing }
        guard let made = objc_allocateClassPair(original, name, 0) else { return nil }
        let noAccessory: @convention(block) (AnyObject) -> AnyObject? = { _ in nil }
        // `@@:`: returns an object, takes `self` and `_cmd`, as the getter does.
        let added = class_addMethod(made, #selector(getter: UIResponder.inputAccessoryView), imp_implementationWithBlock(noAccessory), "@@:")
        guard added else {
            objc_disposeClassPair(made)
            return nil
        }
        objc_registerClassPair(made)
        return made
    }
}

/// Keeps a web view's document (its own scroll view, not the panes' scrollers inside it) at its top and uninset, so
/// the page alone moves for the keyboard. A zoomed page (a picture pinched in Review, where the page allows it) still
/// pans while zoomed, and is held at its top again once back at its own size. Every delegate call Capacitor's handler
/// answers (it refuses the pinch while the app's config leaves zoom off) is passed on to it unchanged.
final class DocumentScrollLock: NSObject, UIScrollViewDelegate {
    /// At or under this zoom the page is at its own size.
    static let unzoomed: CGFloat = 1.01

    /// The delegate the scroll view had before: Capacitor's `WebViewDelegationHandler` (zoom off), or none.
    private var forward: UIScrollViewDelegate?

    func install(on scrollView: UIScrollView) {
        if scrollView.delegate !== self {
            forward = scrollView.delegate
            scrollView.delegate = self
        }
        scrollView.contentInsetAdjustmentBehavior = .never
        scrollView.automaticallyAdjustsScrollIndicatorInsets = false
        scrollView.bounces = false
        scrollView.isScrollEnabled = false
        Self.hold(scrollView)
    }

    /// The document put back at its top, with no inset, unless the page is zoomed. Main thread only.
    static func hold(_ scrollView: UIScrollView) {
        guard scrollView.zoomScale <= unzoomed else { return }
        if scrollView.contentInset != .zero {
            scrollView.contentInset = .zero
        }
        if scrollView.contentOffset != .zero {
            // Stops an animated reveal already under way as well as moving it back.
            scrollView.setContentOffset(.zero, animated: false)
        }
    }

    func scrollViewDidScroll(_ scrollView: UIScrollView) {
        Self.hold(scrollView)
        forward?.scrollViewDidScroll?(scrollView)
    }

    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        // Panned only while zoomed in; at its own size again, locked and back at its top.
        let zoomed = scrollView.zoomScale > Self.unzoomed
        if scrollView.isScrollEnabled != zoomed {
            scrollView.isScrollEnabled = zoomed
        }
        Self.hold(scrollView)
        forward?.scrollViewDidZoom?(scrollView)
    }

    // Capacitor's handler refuses the pinch here while zoom is off: passed on by name, so it never rests on WebKit's
    // forwarder finding the method's signature for a selector only the previous delegate answers.
    func scrollViewWillBeginZooming(_ scrollView: UIScrollView, with view: UIView?) {
        forward?.scrollViewWillBeginZooming?(scrollView, with: view)
    }

    // Anything else the previous delegate answers goes to it as before (whatever a later Capacitor adds).
    override func responds(to aSelector: Selector!) -> Bool {
        super.responds(to: aSelector) || (forward?.responds(to: aSelector) ?? false)
    }

    override func forwardingTarget(for aSelector: Selector!) -> Any? {
        if let forward, forward.responds(to: aSelector) { return forward }
        return super.forwardingTarget(for: aSelector)
    }
}

/// A trackpad's pinch on iPadOS (a Magic Keyboard's, or any indirect pointer's: never fingers on the glass, which WebKit
/// gives the page as touches already) handed to the element under the pointer as the page's own
/// `pill:trackpad-pinch` event (`deliverables/pinch.ts`): `phase` start, change or end, `scale` since the start, and the
/// point in the page's client coordinates. WebKit sends the page neither a Ctrl+wheel nor gesture events for it, and
/// would zoom the whole app where the page allows zoom (an Expanded picture or PDF, `allowZoom`). When the element
/// under the pointer takes the pinch (it cancels the start: `data-pinch-zoom`), the web view's own pinch sits that one
/// out, so the file zooms and the app never zooms with it. Anywhere else nothing changes. Main thread only.
///
/// Fingers on the glass are a second one of these (`touches: .direct`), held to what `within` names: a view whose frame
/// keeps its touches from the page (`frameSelector`). A pinch that starts anywhere else sends nothing at all.
@MainActor
final class TrackpadPinchBridge: NSObject, UIGestureRecognizerDelegate {
    /// The page's event (`TRACKPAD_PINCH_EVENT` in `deliverables/pinch.ts`).
    static let eventName = "pill:trackpad-pinch"
    /// The view of an HTML file's sandboxed frame (`PINCH_FRAME_ATTR` in `deliverables/pinch.ts`).
    static let frameSelector = "[data-pinch-iframe]"

    /// The one kind of touch this bridge hears.
    private let touches: UITouch.TouchType
    /// A selector the start's target must stand in, or nil for any element.
    private let within: String?
    /// The page did not take this pinch: the rest of it is not sent. Only for a bridge held to a selector.
    private var refused = false
    /// Which pinch the page's answer is for: a late one never refuses the next.
    private var turn = 0

    /// A trackpad's pinch alone unless said: a finger on the screen is never that one's.
    init(touches: UITouch.TouchType = .indirectPointer, within: String? = nil) {
        self.touches = touches
        self.within = within
        super.init()
    }

    private weak var webView: WKWebView?
    private let recognizer = UIPinchGestureRecognizer()
    /// The web view's own pinch is off while the page takes this one.
    private var pageZoomHeld = false
    /// Whether the web view's own pinch was on before it was held off (Capacitor turns it off for good at its first zoom).
    private var pageZoomWasEnabled = true

    func install(on webView: WKWebView) {
        self.webView = webView
        recognizer.addTarget(self, action: #selector(pinched(_:)))
        recognizer.allowedTouchTypes = [NSNumber(value: touches.rawValue)]
        recognizer.cancelsTouchesInView = false
        recognizer.delaysTouchesBegan = false
        recognizer.delaysTouchesEnded = false
        recognizer.delegate = self
        webView.addGestureRecognizer(recognizer)
    }

    @objc private func pinched(_ pinch: UIPinchGestureRecognizer) {
        guard let webView else { return }
        let phase: String
        switch pinch.state {
        case .began: phase = "start"
        case .changed: phase = "change"
        case .ended, .cancelled, .failed: phase = "end"
        default: return
        }
        if phase == "start" {
            refused = false
            turn += 1
        }
        // The end is always sent: a start refused late may have left the page a target to let go.
        guard !refused || phase == "end" else { return }
        let point = Self.clientPoint(of: pinch, in: webView)
        let script = Self.script(phase: phase, scale: pinch.scale, x: point.x, y: point.y, within: within)
        if phase == "start" {
            // The page says whether it took the pinch (`defaultPrevented`): then the web view's own zoom is held off.
            let mine = turn
            webView.evaluateJavaScript(script) { [weak self] result, _ in
                guard let self, self.turn == mine else { return }
                guard (result as? Bool) == true else {
                    self.refused = self.within != nil
                    return
                }
                let state = self.recognizer.state
                guard state == .began || state == .changed else { return }
                self.holdPageZoom(true)
            }
        } else {
            webView.evaluateJavaScript(script, completionHandler: nil)
        }
        if phase == "end" { holdPageZoom(false) }
    }

    /// The web view's own pinch off (which ends any zoom it began on this pinch), or back as it was before.
    private func holdPageZoom(_ hold: Bool) {
        guard pageZoomHeld != hold, let zoom = webView?.scrollView.pinchGestureRecognizer else { return }
        pageZoomHeld = hold
        if hold {
            pageZoomWasEnabled = zoom.isEnabled
            zoom.isEnabled = false
        } else {
            zoom.isEnabled = pageZoomWasEnabled
        }
    }

    /// The pointer in the page's client coordinates: the scroll view's content point, less its zoom (the document is
    /// held at its top, `DocumentScrollLock`, so a zoomed page's pan is the content offset).
    static func clientPoint(of pinch: UIGestureRecognizer, in webView: WKWebView) -> CGPoint {
        let scrollView = webView.scrollView
        let p = pinch.location(in: scrollView)
        let zoom = max(scrollView.zoomScale, 0.01)
        return CGPoint(x: p.x / zoom, y: p.y / zoom)
    }

    /// The page's side: the start's target is kept (`__pillPinchEl`), so the pinch stays the element's as the pointer
    /// leaves it; returns whether the page cancelled the event. Every figure is written as a finite number. Held to
    /// `within`, only a start inside it has a target, and nothing is sent without one (a target of its own,
    /// `__pillFramePinchEl`, so a trackpad and two fingers never take each other's).
    static func script(phase: String, scale: CGFloat, x: CGFloat, y: CGFloat, within: String? = nil) -> String {
        let n = { (v: CGFloat) -> String in v.isFinite ? String(format: "%.4f", Double(v)) : "0" }
        let s = scale.isFinite && scale > 0 ? n(scale) : "1"
        let fire = "var ev=new CustomEvent(\"\(eventName)\",{bubbles:true,cancelable:true,detail:{phase:p,scale:\(s),clientX:x,clientY:y}});"
        let open = "(function(){var x=\(n(x)),y=\(n(y)),p=\"\(phase)\",w=window;"
        let send = "el.dispatchEvent(ev);return ev.defaultPrevented;})()"
        let target = "var el=(p!==\"start\"&&w.__pillPinchEl&&w.__pillPinchEl.isConnected)?w.__pillPinchEl:(document.elementFromPoint(x,y)||document.body);"
        if let within {
            let start = "var h=p===\"start\"?document.elementFromPoint(x,y):null;if(p===\"start\")w.__pillFramePinchEl=h&&h.closest(\"\(within)\")?h:null;"
            let held = "var el=w.__pillFramePinchEl;if(p===\"end\")w.__pillFramePinchEl=null;if(!el||!el.isConnected)return false;"
            return open + start + held + fire + send
        }
        return open + target + "if(!el)return false;w.__pillPinchEl=p===\"end\"?null:el;" + fire + send
    }

    /// Alongside the web view's own recognizers: this one only tells the page; the page's answer decides the zoom.
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool {
        true
    }
}
