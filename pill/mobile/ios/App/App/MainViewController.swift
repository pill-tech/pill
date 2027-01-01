import UIKit
import Capacitor
import Combine
import ObjectiveC.runtime
import PillCore
import UserNotifications
import WebKit

/// The bridge with Pill's own plugin. `PillNativePlugin` lives in the app rather than in an npm package, so the bridge
/// does not find it in `capacitor.config.json` and it is registered here, before the web view loads.
final class MainViewController: CAPBridgeViewController {
    /// The theme the chrome wears: from the bridge's load, the one the page gave on the last launch (see
    /// `ChromeGround.saved`), then whatever `PillNative.setAppearance` gives.
    private var appliedAppearance: ChromeAppearance?
    /// Holds the web view's document scroll at its top (kept here: the scroll view holds its delegate weakly).
    private var scrollLock: DocumentScrollLock?
    /// Hands a trackpad's pinch to the page (`pill:trackpad-pinch`): kept here, the recognizer holds its target weakly.
    private var trackpadPinch: TrackpadPinchBridge?
    /// The same for two fingers on the glass, over an HTML file's sandboxed frame alone.
    private var framePinch: TrackpadPinchBridge?
    /// Opens the edit menu iOS leaves out over a word pressed only just long enough to select it.
    private var missedMenu: MissedEditMenu?

    /// The page's own plugin, told what is chosen in the edit menu.
    private weak var pillNative: PillNativePlugin?

    override var preferredStatusBarStyle: UIStatusBarStyle {
        guard let state = appliedAppearance, !state.followsSystem else { return .default }
        return state.isLight ? .darkContent : .lightContent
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
        let first = selectionActions == .none
        selectionActions = next
        UIMenuSystem.context.setNeedsRebuild()
        if first { missedMenu?.wordsSelected() } else if next == .none { missedMenu?.wordsLetGo() }
    }

    /// Cite beside Copy in the system's edit menu, and Add to vocabulary after it. WebKit's content view passes the menu
    /// up to the web view and then here, as it does the key commands. The main menu (an iPad's menu bar) is never changed.
    override func buildMenu(with builder: UIMenuBuilder) {
        super.buildMenu(with: builder)
        guard builder.system == .context else { return }
        if selectionActions.cite {
            let cite = UICommand(title: NSLocalizedString("Cite", comment: "Quotes the selected words"), action: #selector(handleSelectionCite(_:)))
            builder.insertChild(UIMenu(identifier: Self.citeMenu, options: .displayInline, children: [cite]), atStartOfMenu: .standardEdit)
        }
        if selectionActions.vocab {
            let vocab = UICommand(title: NSLocalizedString("Add to vocabulary", comment: "Teaches dictation the selected words"), action: #selector(handleSelectionVocab(_:)))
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
    //
    // A cloud simulator's or browser's live stream plays in its own frame, in place and with no tap first: both are set
    // here, never left to what Capacitor happens to give.
    override func webViewConfiguration(for instanceConfiguration: InstanceConfiguration) -> WKWebViewConfiguration {
        let config = super.webViewConfiguration(for: instanceConfiguration)
        config.preferences.isElementFullscreenEnabled = false
        config.allowsInlineMediaPlayback = true
        config.mediaTypesRequiringUserActionForPlayback = []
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
        paint(ChromeGround.saved())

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
            let missed = MissedEditMenu { [weak self] in self?.selectionActions != SelectionActions.none }
            missed.install(on: webView)
            missedMenu = missed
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
    /// messages from every frame, and before 9.2.0 Capacitor checked neither the frame nor its origin
    /// (GHSA-7h4g-wwcm-g79w), so a sandboxed `HtmlView` iframe could call `PillNative`. Capacitor now checks both itself;
    /// this stays as a second lock that takes no `allowNavigation` host and does not rest on the release pinned.
    /// Capacitor registers the handler on its delegation handler's content controller (the web view's own) when it
    /// creates it; this swaps it for the guard, which passes on only main-frame messages from the app's origin. Should
    /// Capacitor's handler ever not be found, the bridge is left with no handler at all: closed, never open.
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
            paint(state)
        }
    }

    /// The app's own chrome follows the page's theme, now and from the next cold launch on. Main thread only.
    func applyAppearance(_ appearance: ChromeAppearance) {
        UserDefaults.standard.set(appearance.saved, forKey: ChromeAppearance.key)
        paint(appearance)
    }

    /// The interface style (and so the status bar, through the window) and the ground behind the web view. Explicit
    /// Light or Dark pins the style; System leaves it unspecified, so the web view keeps reading the phone's scheme,
    /// and the ground follows the phone too. Every layer the ground may show through wears it: the window and its root
    /// (SwiftUI's hosting controller) are seen past this view's edges while a window is resized or turned.
    private func paint(_ appearance: ChromeAppearance) {
        appliedAppearance = appearance
        let style: UIUserInterfaceStyle = appearance.followsSystem ? .unspecified : (appearance.isLight ? .light : .dark)
        let bg = ChromeGround.color(of: appearance)
        overrideUserInterfaceStyle = style
        view.window?.overrideUserInterfaceStyle = style
        let layers: [UIView?] = [view, view.window, view.window?.rootViewController?.view, webView, webView?.scrollView]
        for layer in layers { layer?.backgroundColor = bg }
        webView?.underPageBackgroundColor = bg
        ChromeGround.shared.wear(appearance)
        // The window's root (SwiftUI's hosting controller) decides the status bar, not this child.
        setNeedsStatusBarAppearanceUpdate()
        view.window?.rootViewController?.setNeedsStatusBarAppearanceUpdate()
    }
}

/// The ground behind the web view, for SwiftUI too (`App.swift`): the page's own, from the theme kept on this device at
/// launch, then as the page gives it (`MainViewController.paint`). Main thread only.
final class ChromeGround: ObservableObject {
    static let shared = ChromeGround()

    @Published private var worn: ChromeAppearance = ChromeGround.saved()

    var color: UIColor { ChromeGround.color(of: worn) }

    /// Says nothing for the theme already worn: a repaint never draws the scene again.
    func wear(_ next: ChromeAppearance) {
        if next != worn { worn = next }
    }

    private static let ink = UIColor(red: 0x12 / 255, green: 0x13 / 255, blue: 0x11 / 255, alpha: 1)
    private static let paper = UIColor(red: 0xF4 / 255, green: 0xF4 / 255, blue: 0xF1 / 255, alpha: 1)

    /// The theme the page last gave, kept on this device; the page's own default (Dark) before it ever has.
    static func saved() -> ChromeAppearance {
        ChromeAppearance(saved: UserDefaults.standard.dictionary(forKey: ChromeAppearance.key))
    }

    /// The palette's ground, or Pill Default's; on System, the one of the scheme the view it is in wears.
    static func color(of appearance: ChromeAppearance) -> UIColor {
        let light = appearance.ground(light: true).map(UIColor.init(pill:)) ?? paper
        let dark = appearance.ground(light: false).map(UIColor.init(pill:)) ?? ink
        guard appearance.followsSystem else { return appearance.isLight ? light : dark }
        return UIColor { $0.userInterfaceStyle == .light ? light : dark }
    }
}

private extension UIColor {
    convenience init(pill color: HexColor) {
        self.init(red: CGFloat(color.red) / 255, green: CGFloat(color.green) / 255, blue: CGFloat(color.blue) / 255, alpha: 1)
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

/// Opens the system's edit menu over words just selected where iOS opens none. A long press has WebKit select the word in
/// the page's own process; a finger lifted before that is back (let go right as the word is selected) finds nothing
/// selected yet, and iOS then never opens its menu, in any web view. With words already selected it does.
///
/// So only for words the page offers something for, selected by a finger or a pen since lifted, and only where WebKit has not
/// opened its own menu for them a moment later. It is made from the responders (`buildMenu`) as WebKit's is, without what WebKit
/// alone adds (Search Web), and as WebKit's it never stands over words that move. Stands before the web view's UI delegate
/// (Capacitor's, which the bridge owns) to hear of WebKit's menu, and passes everything else on to it. Main thread only.
final class MissedEditMenu: NSObject, WKUIDelegate, UIEditMenuInteractionDelegate {
    /// How long WebKit's own menu is waited for, from the words: mostly it opens within a few milliseconds of them, though 169 ms
    /// was seen. One that comes later still takes this one's place.
    static let wait: TimeInterval = 0.15
    /// The same from the finger being lifted, where it may take longer.
    static let waitFromLift: TimeInterval = 0.35
    /// How long after the finger was lifted words are still the ones it selected: a page busy with a long reply still coming
    /// may be seconds late with them.
    static let recent: TimeInterval = 3
    /// Where the page's selected words are, in its client coordinates; nothing with none selected.
    static let wordsScript = "(function(){var s=getSelection();if(!s||s.isCollapsed||!s.rangeCount)return null;var r=s.getRangeAt(0).getBoundingClientRect();return [r.x,r.y,r.width,r.height];})()"

    private weak var webView: WKWebView?
    private weak var forward: WKUIDelegate?
    /// Whether the page offers anything for the words selected now.
    private let offered: () -> Bool
    private let touches = TouchWatch(target: nil, action: nil)
    private lazy var menu = UIEditMenuInteraction(delegate: self)
    /// When WebKit last opened its own menu. Never whether one is open now: the page it stood over may go, and nothing says it went.
    private var openedAt: TimeInterval = 0
    /// The words this menu is open over; nil while it is not.
    private var over: CGRect?
    /// The words there were as the finger came down: a press that leaves them selected has selected nothing.
    private var before: CGRect?
    /// Which look at the page is the last: an earlier one opens nothing.
    private var turn = 0

    init(offered: @escaping () -> Bool) {
        self.offered = offered
        super.init()
    }

    func install(on webView: WKWebView) {
        self.webView = webView
        forward = webView.uiDelegate
        webView.uiDelegate = self
        webView.addInteraction(menu)
        webView.addGestureRecognizer(touches)
        touches.onDown = { [weak self] in
            guard let self else { return }
            self.before = nil
            let began = self.touches.beganAt
            self.readWords { [weak self] words in
                // Told later than that, they may be the press's own.
                guard let self, self.touches.beganAt == began, ProcessInfo.processInfo.systemUptime - began < TouchWatch.press else { return }
                self.before = words
            }
        }
        // The page says what it offers only as that changes: words let go and others selected while it was busy are no
        // change to it, so a press is looked at in any case.
        touches.onPress = { [weak self] in self?.look(after: Self.waitFromLift) }
    }

    /// The page has words selected, where it had none.
    func wordsSelected() {
        if touches.lifted(within: Self.recent) { look(after: Self.wait) }
    }

    func wordsLetGo() {
        menu.dismissMenu()
    }

    private func look(after wait: TimeInterval) {
        turn += 1
        let mine = turn
        readWords { [weak self] in self?.look(mine, last: $0, after: wait) }
    }

    /// Opens the menu once the words are there, offered something and where they were at the last look.
    private func look(_ mine: Int, last: CGRect?, after wait: TimeInterval) {
        DispatchQueue.main.asyncAfter(deadline: .now() + wait) { [weak self] in
            guard let self, self.missing(mine) else { return }
            self.readWords { [weak self] now in
                guard let self, self.missing(mine) else { return }
                if let now, self.offered(), Self.same(now, last) {
                    guard !Self.same(now, self.before) else { return }
                    self.over = now
                    self.menu.presentEditMenu(with: UIEditMenuConfiguration(identifier: nil, sourcePoint: CGPoint(x: now.midX, y: now.midY)))
                    self.follow()
                } else {
                    self.look(mine, last: now, after: Self.wait)
                }
            }
        }
    }

    /// Closes the menu as soon as its words move or are let go.
    private func follow() {
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.wait) { [weak self] in
            guard let self, self.over != nil else { return }
            self.readWords { [weak self] now in
                guard let self, let over = self.over else { return }
                if Self.same(now, over) { self.follow() } else { self.menu.dismissMenu() }
            }
        }
    }

    private func missing(_ mine: Int) -> Bool {
        turn == mine && touches.lifted(within: Self.recent) && openedAt < touches.beganAt
    }

    private static func same(_ a: CGRect?, _ b: CGRect?) -> Bool {
        guard let a, let b else { return false }
        return abs(a.minX - b.minX) < 1 && abs(a.minY - b.minY) < 1 && abs(a.width - b.width) < 1 && abs(a.height - b.height) < 1
    }

    /// The selected words' place in the web view, as the page has them now.
    private func readWords(_ then: @escaping (CGRect?) -> Void) {
        guard let webView else { return }
        webView.evaluateJavaScript(Self.wordsScript) { result, _ in
            guard let at = result as? [Double], at.count == 4 else { return then(nil) }
            let zoom = webView.scrollView.zoomScale
            then(webView.convert(CGRect(x: at[0] * zoom, y: at[1] * zoom, width: at[2] * zoom, height: at[3] * zoom), from: webView.scrollView))
        }
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, targetRectFor configuration: UIEditMenuConfiguration) -> CGRect {
        over ?? CGRect(origin: configuration.sourcePoint, size: .zero)
    }

    func editMenuInteraction(_ interaction: UIEditMenuInteraction, willDismissMenuFor configuration: UIEditMenuConfiguration, animator: any UIEditMenuInteractionAnimating) {
        over = nil
    }

    func webView(_ webView: WKWebView, willPresentEditMenuWithAnimator animator: any UIEditMenuInteractionAnimating) {
        openedAt = ProcessInfo.processInfo.systemUptime
        // Never two: WebKit's stands, as the handles are dragged.
        menu.dismissMenu()
        forward?.webView?(webView, willPresentEditMenuWithAnimator: animator)
    }

    override func responds(to aSelector: Selector!) -> Bool {
        super.responds(to: aSelector) || (forward?.responds(to: aSelector) ?? false)
    }

    override func forwardingTarget(for aSelector: Selector!) -> Any? {
        if let forward, forward.responds(to: aSelector) { return forward }
        return super.forwardingTarget(for: aSelector)
    }
}

/// When a finger or a pen last came down, and was lifted from a touch that selects words: a still press or a double tap, never a
/// tap or a scroll. A trackpad's or a mouse's press is heard only to forget that lift: the words it selects are its own. Never
/// recognizes anything, so no touch is held up or taken from the page.
private final class TouchWatch: UIGestureRecognizer, UIGestureRecognizerDelegate {
    /// The least a finger is held to select a word: a little under iOS's own half second.
    static let press: TimeInterval = 0.4
    /// How far it may move and still be pressing, not scrolling or dragging a handle.
    static let slop: CGFloat = 10

    var onDown: (() -> Void)?
    /// One finger was lifted where it came down, after long enough to select a word.
    var onPress: (() -> Void)?
    private var held: Set<UITouch> = []
    /// Where the one finger came down; nil once it moved away or another joined it.
    private var still: CGPoint?
    /// When the first finger of the last touch came down.
    private(set) var beganAt: TimeInterval = 0
    /// When the last touch was lifted, if it was one that selects words and no pointer was pressed since.
    private var liftedAt: TimeInterval?

    /// Whether the last touch selects words, and was lifted no longer ago than that.
    func lifted(within seconds: TimeInterval) -> Bool {
        guard held.isEmpty, let liftedAt else { return false }
        return ProcessInfo.processInfo.systemUptime - liftedAt <= seconds
    }

    override init(target: Any?, action: Selector?) {
        super.init(target: target, action: action)
        allowedTouchTypes = [UITouch.TouchType.direct, .pencil, .indirectPointer].map { NSNumber(value: $0.rawValue) }
        cancelsTouchesInView = false
        delaysTouchesBegan = false
        delaysTouchesEnded = false
        delegate = self
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent) {
        if held.isEmpty {
            beganAt = ProcessInfo.processInfo.systemUptime
            still = touches.count == 1 ? touches.first?.location(in: view) : nil
            onDown?()
        } else {
            still = nil
        }
        held.formUnion(touches)
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent) {
        guard let from = still, let at = touches.first?.location(in: view) else { return }
        if hypot(at.x - from.x, at.y - from.y) > Self.slop { still = nil }
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent) { lift(touches) }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent) { lift(touches) }

    override func reset() {
        super.reset()
        held = []
    }

    override func canPrevent(_ preventedGestureRecognizer: UIGestureRecognizer) -> Bool { false }

    override func canBePrevented(by preventingGestureRecognizer: UIGestureRecognizer) -> Bool { false }

    private func lift(_ touches: Set<UITouch>) {
        held.subtract(touches)
        guard held.isEmpty else { return }
        let now = ProcessInfo.processInfo.systemUptime
        let pressed = still != nil && now - beganAt >= Self.press
        let tappedAgain = still != nil && touches.contains { $0.tapCount > 1 }
        liftedAt = pressed || tappedAgain ? now : nil
        if pressed { onPress?() }
        state = .failed
    }

    /// Asked of each touch as it comes down. A pointer's goes no further than this.
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldReceive touch: UITouch) -> Bool {
        guard touch.type == .indirectPointer else { return true }
        liftedAt = nil
        return false
    }

    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer, shouldRecognizeSimultaneouslyWith otherGestureRecognizer: UIGestureRecognizer) -> Bool {
        true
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
