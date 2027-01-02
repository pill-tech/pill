// The web view that draws files and is never shown (`PillCore.OffstageDesk`, which says who has it and for how long). It has
// a web process and a data store of its own, so a file that never ends holds up that process and not the app's page, and it
// has nothing of Capacitor's: no bridge, no plugin, no address. WebKit has no public way to stop a web process, so to end the
// view is to let go of the one page its process has: WebKit drops the process with it, and the next view has a new one.

import Foundation
import Network
import PillCore
import WebKit

/// Made on the main thread, and that thread's only, but for `ask` and `close`, which any may call, and the looking over and the reading of
/// answers, which are done on `queue`. No web view is made before one is asked for.
final class PillOffstage: OffstageStage {
    /// There before anything is asked: set as this is made, and never again.
    private var desk: OffstageDesk!
    /// Files and pictures of megabytes are read and written out here: in order, and never on the app's own thread.
    private let queue = DispatchQueue(label: "dev.pill.app.offstage", qos: .userInitiated)

    /// Compiled once for the app's life: nil until it is.
    private static var rules: WKContentRuleList?

    /// The app page's own process pool, asked for as each view is made.
    private let pool: () -> WKProcessPool?

    init(pool: @escaping () -> WKProcessPool?) {
        self.pool = pool
        desk = OffstageDesk(stage: self)
    }

    /// Gives the view a command: `make` looks it over, and nil is one past what may be asked. `tell` is called once.
    /// Should the page leave (`left`) before the command's turn on the main thread, it is `gone`.
    func ask(_ make: @escaping () -> OffstageAsk?, _ tell: @escaping OffstageDesk.Tell) {
        let turn = desk.turn
        queue.async {
            guard let ask = make() else { return tell(.refused(.refused)) }
            DispatchQueue.main.async { self.desk.ask(ask, turn: turn, tell) }
        }
    }

    /// In its turn after what was asked before it.
    func close(sessionId: String?, kill: Bool, _ done: @escaping () -> Void) {
        queue.async {
            DispatchQueue.main.async {
                self.desk.close(sessionId: sessionId, kill: kill)
                done()
            }
        }
    }

    func left() { desk.left() }

    func raise(id: Int, page: String) -> OffstageView {
        let view = HiddenWebView(
            pool: pool(),
            said: { [weak self] text in
                self?.queue.async {
                    guard let said = OffstageSaid.of(text) else { return }
                    DispatchQueue.main.async { self?.desk.hear(id, said) }
                }
            },
            lost: { [weak self] why in
                // Never while the desk is being told something else.
                DispatchQueue.main.async { self?.desk.lost(id, why) }
            }
        )
        Self.withRules { rules in
            // With no rules to hold it to, it loads nothing.
            if let rules { view.load(page, rules) } else { view.lost(.unavailable) }
        }
        return view
    }

    func after(ms: Double, _ then: @escaping () -> Void) {
        // `asyncAfter` may be let run late, to save power, by a tenth of the wait and more.
        let timer = DispatchSource.makeTimerSource(flags: .strict, queue: .main)
        timer.setEventHandler {
            timer.cancel()
            then()
        }
        timer.schedule(deadline: .now() + .milliseconds(Int(ms)), leeway: .nanoseconds(0))
        timer.activate()
    }

    private static func withRules(_ then: @escaping (WKContentRuleList?) -> Void) {
        if let rules { return then(rules) }
        guard let store = WKContentRuleListStore.default() else { return then(nil) }
        store.compileContentRuleList(forIdentifier: OffstageShut.rulesName, encodedContentRuleList: OffstageShut.rules) { list, _ in
            DispatchQueue.main.async {
                rules = list
                then(list)
            }
        }
    }
}

/// One such view, from its first load to its end.
private final class HiddenWebView: NSObject, OffstageView, WKNavigationDelegate, WKScriptMessageHandler {
    private var web: WKWebView?
    private let said: (String) -> Void
    let lost: (OffstageFault) -> Void
    /// It has been to the one page it goes to.
    private var went = false

    init(pool: WKProcessPool?, said: @escaping (String) -> Void, lost: @escaping (OffstageFault) -> Void) {
        (self.said, self.lost) = (said, lost)
        super.init()
        let config = WKWebViewConfiguration()
        // A pool of its own would set nothing apart: since iOS 15 every pool is one, and its process is its own either way. To
        // make one holds up the app's main thread for half a second and more, each time, so it has the one the page has already.
        if let pool { config.processPool = pool }
        let store = WKWebsiteDataStore.nonPersistent()
        // The rules are asked of a load, not of a connection made ahead of one. All of this store's go by way of a proxy that is not there.
        var nowhere = ProxyConfiguration(socksv5Proxy: .hostPort(host: "127.0.0.1", port: 1))
        nowhere.allowFailover = false
        store.proxyConfigurations = [nowhere]
        config.websiteDataStore = store
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        // It is in no window, and would be put to sleep in the middle of a file.
        config.preferences.inactiveSchedulingPolicy = .none
        config.mediaTypesRequiringUserActionForPlayback = .all
        config.allowsAirPlayForMediaPlayback = false
        config.dataDetectorTypes = []
        config.userContentController.add(self, name: OffstageRules.handler)
        config.userContentController.addUserScript(WKUserScript(source: OffstageShut.noCalls, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        let web = WKWebView(frame: CGRect(x: 0, y: 0, width: 1, height: 1), configuration: config)
        web.navigationDelegate = self
        web.allowsLinkPreview = false
        self.web = web
    }

    func load(_ page: String, _ rules: WKContentRuleList) {
        // Ended while the rules were compiled.
        guard let web else { return }
        web.configuration.userContentController.add(rules)
        web.loadHTMLString(page, baseURL: nil)
    }

    func run(_ js: String) { web?.evaluateJavaScript(js, completionHandler: nil) }

    func end() {
        guard let web else { return }
        self.web = nil
        web.navigationDelegate = nil
        let content = web.configuration.userContentController
        content.removeScriptMessageHandler(forName: OffstageRules.handler)
        content.removeAllContentRuleLists()
        web.stopLoading()
    }

    func userContentController(_: WKUserContentController, didReceive message: WKScriptMessage) {
        guard message.webView === web, web != nil, message.frameInfo.isMainFrame, message.name == OffstageRules.handler, let text = message.body as? String else { return }
        said(text)
    }

    func webView(_: WKWebView, decidePolicyFor action: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        let lets = OffstageShut.lets(action.request.url?.absoluteString, mainFrame: action.targetFrame?.isMainFrame == true, before: went)
        if lets { went = true }
        decisionHandler(lets ? .allow : .cancel)
    }

    func webView(_: WKWebView, decidePolicyFor response: WKNavigationResponse, decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void) {
        decisionHandler(response.isForMainFrame && response.response.url?.absoluteString == "about:blank" ? .allow : .cancel)
    }

    func webView(_: WKWebView, didReceive _: URLAuthenticationChallenge, completionHandler: @escaping (URLSession.AuthChallengeDisposition, URLCredential?) -> Void) {
        completionHandler(.cancelAuthenticationChallenge, nil)
    }

    func webView(_: WKWebView, didFailProvisionalNavigation _: WKNavigation!, withError _: Error) { lost(.gone) }

    func webViewWebContentProcessDidTerminate(_: WKWebView) { lost(.died) }
}
