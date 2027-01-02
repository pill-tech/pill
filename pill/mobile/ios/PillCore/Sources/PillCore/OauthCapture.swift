// The OAuth catcher on iPhone and iPad: for one sign-in at a time, a loopback HTTP/1.1 listener that takes the browser's
// return (`http://127.0.0.1:<port><path>?code=…&state=…`), so nobody copies an address out of a browser. The page that
// asked gets the query string as it came and hands it to the hub; the code's exchange, its verifier and any client
// secret stay the hub's, and are never here.
//
// The rules for a return, the limits and the page the browser is left on are the desktop's (`desktop/src/oauth_capture.rs`)
// and Android's (`OauthCapture.kt`); `scripts/oauth-capture-contract.test.mjs` keeps the three in step.
//
// Hard rules: bound to 127.0.0.1 only (never another address, never advertised, so iOS asks for no local network
// permission). A return is taken only as a `GET` of the exact path, addressed to this device (`Host`), with exactly one
// `state`, equal in constant time to the sign-in's; anything else is refused, with nothing it sent said back, and leaves
// it listening. The first return taken ends it. A page the browser is left on, the return taken or refused, takes the code
// and the state off its own address. Nothing here is ever logged: not a state, not a query, not a port.
//
// `OauthCaptureEngine` is free of Network.framework and tested on Linux too; `OauthCapture` puts it behind an
// `NWListener` on Apple platforms.

import Foundation
#if canImport(Network)
import Network
#endif

// MARK: - What is asked

/// A checked request for a capture. Never printed: it holds the sign-in's `state`.
public struct OauthCaptureAsk {
    /// The redirect address's host.
    public enum Host: String {
        case ipv4 = "127.0.0.1"
        /// As the browser resolves it: 127.0.0.1 here, though it may try `[::1]` first.
        case localhost
    }

    public struct Refusal: Error, Equatable {
        public let detail: String
    }

    static let maxPath = 512
    static let maxState = 1024
    static let minTTL: TimeInterval = 5
    static let maxTTL: TimeInterval = 15 * 60
    /// As long as the hub keeps a sign-in waiting.
    static let defaultTTL: TimeInterval = 10 * 60

    public let host: Host
    /// 0 for one the system picks.
    public let port: UInt16
    public let path: String
    public let state: String
    public var ttl: TimeInterval

    /// Reads what the page sent; a refusal says which part was wrong, never what it held.
    public static func check(host: String?, port: Double?, path: String?, state: String?, ttlMs: Double?) -> Result<OauthCaptureAsk, Refusal> {
        guard let host = host.flatMap(Host.init(rawValue:)) else { return .failure(Refusal(detail: "not a loopback host")) }
        guard let port, let number = UInt16(exactly: port) else { return .failure(Refusal(detail: "not a port")) }
        guard let path, path.hasPrefix("/"), path.utf8.count <= maxPath, isPrintable(path), !path.contains("?"), !path.contains("#") else {
            return .failure(Refusal(detail: "not a path"))
        }
        guard let state, !state.isEmpty, state.utf8.count <= maxState, isPrintable(state) else {
            return .failure(Refusal(detail: "not a state"))
        }
        let asked = ttlMs.flatMap { $0.isNaN ? nil : $0 / 1000 } ?? defaultTTL
        return .success(OauthCaptureAsk(host: host, port: number, path: path, state: state, ttl: min(maxTTL, max(minTTL, asked))))
    }
}

/// Visible ASCII alone: no space, control or other byte.
private func isPrintable(_ text: String) -> Bool {
    text.utf8.allSatisfy { (0x21...0x7E).contains($0) }
}

// MARK: - A return's query

enum OauthQuery {
    /// The longest query taken, as the hub keeps it.
    static let most = 8 * 1024

    /// The pairs, decoded as a form (a leading `?` is part of the first name, not dropped).
    static func pairs(_ query: String) -> [(String, String)] {
        DeepLink.formParams("?" + query)
    }

    static func hasValue(_ query: String, _ name: String) -> Bool {
        pairs(query).contains { $0.0 == name && !$0.1.isEmpty }
    }

    /// The one `state`; nil when it is missing or given twice.
    static func state(_ query: String) -> String? {
        let states = pairs(query).filter { $0.0 == "state" }
        return states.count == 1 ? states[0].1 : nil
    }

    /// Whether this is the sign-in's answer or refusal: its one `state` equal, in constant time, to the expected one.
    static func isReturn(_ query: String, state expected: String) -> Bool {
        guard query.utf8.count <= most, let given = state(query),
              MediaProxyToken.matches(given, expected: Array(expected.utf8)) else { return false }
        return hasValue(query, "code") || hasValue(query, "error")
    }
}

// MARK: - Links

/// The addresses a sign-in opens and comes back to.
public enum OauthLink {
    /// The one scheme a sign-in may come back on: the app's own, on both platforms.
    public static let scheme = "pill"
    private static let callback = "pill://oauth-callback"
    private static let done = "pill://oauth-done"
    /// The app's own page a sign-in may come back to, whose link this app takes (`applinks:`, `webcredentials:`), in its
    /// two parts: a host in any case, a path in this one alone.
    public static let appHost = "app.pill.link"
    public static let appPath = "/oauth/callback"
    /// It whole, as the page asks for it and a provider is given it.
    public static let appCallback = "https://\(appHost)\(appPath)"
    private static let longest = 16 * 1024

    /// A provider's sign-in page, when it is one: https, with a host and no user or password.
    public static func authorizeURL(_ text: String) -> URL? {
        guard text.utf8.count <= longest, isPrintable(text), let c = URLComponents(string: text), c.scheme?.lowercased() == "https",
              let host = c.host, !host.isEmpty, c.user == nil, c.password == nil else { return nil }
        return c.url
    }

    /// The one `state` a sign-in page was asked with: what its return must carry.
    public static func state(of authorize: URL) -> String? {
        guard let query = URLComponents(url: authorize, resolvingAgainstBaseURL: false)?.percentEncodedQuery,
              let state = OauthQuery.state(query), !state.isEmpty else { return nil }
        return state
    }

    /// The query of `pill://oauth-callback?…` or `https://app.pill.link/oauth/callback?…` when it is that sign-in's return,
    /// as it came; nil for anything else.
    public static func returned(_ link: String, state: String) -> String? {
        guard link.utf8.count <= longest, isPrintable(link), let query = split(link, callback) ?? appQuery(link), OauthQuery.isReturn(query, state: state) else { return nil }
        return query
    }

    /// A sign-in's return, for this native side alone: never handed to the page as a link. One to the app's own page is that
    /// very address, the only one the system brings here: no other host, port or path.
    public static func isReturn(_ link: String) -> Bool {
        split(link, callback) != nil || split(link, done) != nil || isAppPage(link.prefix(while: { $0 != "?" && $0 != "#" }))
    }

    /// Whether `address`, its query and fragment aside, is the app's own page: the host in any case, the path in this one alone.
    private static func isAppPage(_ address: Substring) -> Bool {
        address.hasSuffix(appPath) && DeepLink.asciiLower(String(address.dropLast(appPath.count))) == "https://\(appHost)"
    }

    /// A return to the app's own page that no sign-in here waits for: one begun in this device's browser, whose tab hears
    /// it from that page. The link to open there, as it came; nil for any other.
    public static func browsers(_ link: String) -> String? {
        guard link.utf8.count <= longest, isPrintable(link), let query = appQuery(link), !query.isEmpty else { return nil }
        return link
    }

    /// Whether the system's sign-in session was closed by the person, by the error it ended with. iOS says the same code
    /// (`cancelled`) of a page it never showed, as when it does not hold this app to be `appHost`'s, but then says why
    /// (`NSLocalizedFailureReason`): that is a failure, which another way back may mend.
    public static func isClosed(_ error: NSError?, domain: String, cancelled: Int) -> Bool {
        guard let error, error.domain == domain, error.code == cancelled else { return false }
        return (error.userInfo[NSLocalizedFailureReasonErrorKey] as? String ?? "").isEmpty
    }

    /// The query of a link to the app's own page, and to it exactly.
    private static func appQuery(_ link: String) -> String? {
        let whole = link.prefix(while: { $0 != "#" })
        guard let cut = whole.firstIndex(of: "?"), isAppPage(whole[..<cut]) else { return nil }
        return String(whole[whole.index(after: cut)...])
    }

    /// The query after `head`, a slash and the fragment aside; nil when the link is not `head`.
    private static func split(_ link: String, _ head: String) -> String? {
        let whole = link.prefix(while: { $0 != "#" })
        let cut = whole.firstIndex(of: "?") ?? whole.endIndex
        var address = whole[..<cut]
        if address.hasSuffix("/") { address = address.dropLast() }
        guard address.utf8.count == head.utf8.count, address.lowercased() == head else { return nil }
        return cut == whole.endIndex ? "" : String(whole[whole.index(after: cut)...])
    }
}

// MARK: - HTTP

enum OauthHTTP {
    /// The longest request head: the query, and what a browser sends beside it (the cookies of every `localhost` site
    /// are sent here too).
    static let maxHead = 32 * 1024

    struct Refused: Error, Equatable {
        let status: Int
    }

    /// The query of the sign-in's return, or the status anything else gets. Only the request line and `Host` need be
    /// text: a cookie of another `localhost` site may be any bytes.
    static func returned(_ head: Data, ask: OauthCaptureAsk, port: UInt16) -> Result<String, Refused> {
        let refused = { (status: Int) in Result<String, Refused>.failure(Refused(status: status)) }
        var lines = split(head)[...]
        guard let first = lines.popFirst(), let request = String(bytes: first, encoding: .utf8) else { return refused(400) }
        let parts = request.split(separator: " ", omittingEmptySubsequences: false).map(String.init)
        guard parts.count == 3, parts[2] == "HTTP/1.1" || parts[2] == "HTTP/1.0",
              parts[1].hasPrefix("/"), !parts[1].contains("#"), isPrintable(parts[1]) else { return refused(400) }
        // A name of another's that resolves here is not this device's address.
        let hosts = lines.compactMap { line -> [UInt8]? in
            guard let colon = line.firstIndex(of: UInt8(ascii: ":")),
                  DeepLink.asciiLower(String(decoding: line[..<colon], as: UTF8.self)).utf8.elementsEqual("host".utf8) else { return nil }
            return Array(line[(colon + 1)...])
        }
        guard hosts.count == 1, let host = String(bytes: hosts[0], encoding: .utf8),
              isOwnHost(host.trimmingCharacters(in: CharacterSet(charactersIn: " \t")), port: port) else { return refused(400) }
        guard parts[0] == "GET" else { return refused(405) }
        let target = parts[1]
        let cut = target.firstIndex(of: "?") ?? target.endIndex
        let query = cut == target.endIndex ? "" : String(target[target.index(after: cut)...])
        guard target[..<cut] == ask.path else { return refused(404) }
        guard query.utf8.count <= OauthQuery.most else { return refused(414) }
        guard OauthQuery.isReturn(query, state: ask.state) else { return refused(400) }
        return .success(query)
    }

    /// The head's lines, each ended by CRLF.
    private static func split(_ head: Data) -> [[UInt8]] {
        let bytes = [UInt8](head)
        var lines: [[UInt8]] = []
        var start = 0
        var i = 0
        while i + 1 < bytes.count {
            if bytes[i] == 0x0D, bytes[i + 1] == 0x0A {
                lines.append(Array(bytes[start..<i]))
                i += 2
                start = i
            } else {
                i += 1
            }
        }
        lines.append(Array(bytes[start...]))
        return lines
    }

    /// A `Host` that names this listener: loopback, and its port (left out for 80).
    static func isOwnHost(_ host: String, port: UInt16) -> Bool {
        // By bytes: Swift's `==` takes some characters for one another (the Kelvin sign for `K`).
        let host = DeepLink.asciiLower(host).utf8
        return ["127.0.0.1", "localhost", "[::1]"].contains {
            host.elementsEqual("\($0):\(port)".utf8) || (port == 80 && host.elementsEqual($0.utf8))
        }
    }

    private static func reason(_ status: Int) -> String {
        switch status {
        case 200: return "OK"
        case 404: return "Not Found"
        case 405: return "Method Not Allowed"
        case 414: return "URI Too Long"
        case 431: return "Request Header Fields Too Large"
        default: return "Bad Request"
        }
    }

    private static func response(_ status: Int, type: String, extra: String = "", body: String) -> Data {
        Data(("HTTP/1.1 \(status) \(reason(status))\r\nContent-Type: \(type); charset=utf-8\r\nContent-Length: \(body.utf8.count)\r\n"
            + "Content-Security-Policy: default-src 'none'; script-src 'sha256-\(scrubUrlScriptSha256)'; style-src 'sha256-\(pageStyleSha256)'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n"
            + "Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nPermissions-Policy: camera=(), geolocation=(), microphone=()\r\n\(extra)Connection: close\r\n\r\n\(body)").utf8)
    }

    /// The failed page and not why: a browser may be left on it with a code in its address. What is no `GET` brings none,
    /// and gets a bare status.
    static func refusal(_ status: Int) -> Data {
        if status == 405 { return response(status, type: "text/plain", extra: "Allow: GET\r\n", body: reason(status)) }
        return response(status, type: "text/html", body: page(failed))
    }

    /// The desktop's page, letter for letter: Pill's ground, text and second text, Light then Dark, nothing loaded.
    static let pageStyle = ":root{color-scheme:light dark;--ground:#f4f4f1;--text:#121311;--text-2:#5a5c54}@media(prefers-color-scheme:dark){:root{--ground:#121311;--text:#f4f4f1;--text-2:#9fa197}}body{margin:0;min-height:100vh;min-height:100svh;display:grid;place-items:center;background:var(--ground);color:var(--text);font:400 15px/24px ui-sans-serif,system-ui,sans-serif;-webkit-text-size-adjust:100%}main{padding:24px 24px 12vh;text-align:center;text-wrap:balance}svg{display:block;width:88px;height:auto;margin:0 auto 32px}h1{margin:0;font-size:22px;line-height:28px;font-weight:600;letter-spacing:-.01em}p{margin:6px 0 0;color:var(--text-2)}"
    /// `pageStyle`'s SHA-256, in base64: the one style the policy lets the page have. The tests hold it to the style.
    static let pageStyleSha256 = "+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc="
    /// What the page runs, and all it runs: it takes the query, the code and the `state` in it, off the address bar and the
    /// tab's current history entry. The browser's own history on disk may still have the address as it first came. A path
    /// that begins `//` keeps one: as it is, the browser would read a host in it and refuse. It reads and sends nothing.
    static let scrubUrlScript = #"try{history.replaceState(null,"",location.pathname.replace(/^\/+/,"/"))}catch(e){}"#
    /// `scrubUrlScript`'s SHA-256, in base64: the one script the policy lets the page run, held to it as the style's is.
    static let scrubUrlScriptSha256 = "JVgBvf/txvxtn0ROWp9MAGvuA9VtP+9LSYJmGJ9Xkqk="
    static let wordmark = ##"<svg viewBox="0 4 679.71 252" role="img" aria-label="pill.dev"><circle cx="56" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="14" y1="102" x2="14" y2="200" stroke="currentColor" stroke-width="28"/><circle cx="14" cy="102" r="14" fill="currentColor"/><line x1="14" y1="200" x2="14" y2="242" stroke="#FF4019" stroke-width="28"/><circle cx="14" cy="242" r="14" fill="#FF4019"/><line x1="140.01" y1="102" x2="140.01" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="140.01" cy="56.64" r="14" fill="currentColor"/><line x1="185.97" y1="18" x2="185.97" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="231.93" y1="18" x2="231.93" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><circle cx="279.33" cy="186" r="14" fill="currentColor"/><circle cx="371.78" cy="144" r="42" fill="none" stroke="currentColor" stroke-width="28"/><line x1="413.78" y1="18" x2="413.78" y2="186" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><path d="M541.58 144 A42 42 0 1 0 524.27 177.98" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round"/><line x1="457.58" y1="144" x2="541.58" y2="144" stroke="currentColor" stroke-width="28" stroke-linecap="butt"/><polyline points="583.95,102 624.83,186 665.71,102" fill="none" stroke="currentColor" stroke-width="28" stroke-linecap="round" stroke-linejoin="round"/></svg>"##

    /// The page the browser is left on: the code is only received here, the hub has yet to exchange it. It says nothing
    /// the request sent.
    static func completionPage(_ query: String) -> Data {
        let said: (title: String, line: String)
        if OauthQuery.pairs(query).contains(where: { $0.0 == "error" && $0.1 == "access_denied" }) {
            said = ("Sign-in cancelled", "You can close this tab and return to Pill.")
        } else if OauthQuery.hasValue(query, "error") || !OauthQuery.hasValue(query, "code") {
            said = failed
        } else {
            said = ("Sign-in received", "You can close this tab and return to Pill.")
        }
        return response(200, type: "text/html", body: page(said))
    }

    /// How a sign-in the page can't finish reads, whatever was wrong.
    private static let failed = (title: "Sign-in failed", line: "You can close this tab and try again in Pill.")

    /// `said` in the phone's language, by its English: the desktop's page keeps those words too.
    private static func page(_ english: (title: String, line: String)) -> String {
        let said = (title: NSLocalizedString(english.title, comment: ""), line: NSLocalizedString(english.line, comment: ""))
        let lang = NSLocalizedString("html.lang", value: "en", comment: "The language of these words, as HTML names it")
        return "<!doctype html><html lang=\"\(lang)\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>\(said.title)</title>"
            + "<style>\(pageStyle)</style></head><body><main>\(wordmark)<h1>\(said.title)</h1><p>\(said.line)</p></main><script>\(scrubUrlScript)</script></body></html>"
    }
}

// MARK: - Engine

/// One TCP connection as the engine sees it. Every call into it, and every completion out of it, is on its queue.
protocol OauthCaptureConnection: AnyObject {
    /// `completion` once it is sent, or cannot be.
    func write(_ data: Data, completion: @escaping () -> Void)
    /// Closes once everything written is out.
    func finish()
    /// Cuts the connection now.
    func abort()
}

/// One capture's requests: reads each connection's head, refuses what is not the return, and takes the one that is.
final class OauthCaptureEngine {
    /// Connections at once. Well over what one browser opens.
    static let maxConnections = 64
    static let headTimeout: TimeInterval = 10
    static let answerTimeout: TimeInterval = 2

    private final class Conn {
        let io: OauthCaptureConnection
        var head = Data()
        init(_ io: OauthCaptureConnection) { self.io = io }
    }

    private let ask: OauthCaptureAsk
    private let queue: DispatchQueue
    private let headTimeout: TimeInterval
    /// Set once bound, before the first connection.
    var port: UInt16
    /// The return is here: listen no more. Called once, before it is answered.
    var onTaken: (() -> Void)?
    /// The browser has its page (or never will): the return's query, once.
    var onAnswered: ((String) -> Void)?
    /// Whether the app's page that asked is still there to be told.
    var hasPage: () -> Bool = { true }

    private var conns: [Int: Conn] = [:]
    private var nextId = 1
    private(set) var isOver = false

    init(ask: OauthCaptureAsk, port: UInt16, queue: DispatchQueue, headTimeout: TimeInterval = OauthCaptureEngine.headTimeout) {
        self.ask = ask
        self.port = port
        self.queue = queue
        self.headTimeout = headTimeout
    }

    /// Nil when it is one too many.
    func accept(_ io: OauthCaptureConnection) -> Int? {
        guard conns.count < Self.maxConnections else { return nil }
        let id = nextId
        nextId += 1
        conns[id] = Conn(io)
        queue.asyncAfter(deadline: .now() + headTimeout) { [weak self] in
            self?.conns.removeValue(forKey: id)?.io.abort()
        }
        return id
    }

    func received(_ id: Int, _ data: Data) {
        guard let conn = conns[id] else { return }
        let from = max(0, conn.head.count - 3)
        conn.head.append(data)
        let end = conn.head.range(of: Data("\r\n\r\n".utf8), in: from..<conn.head.count)?.lowerBound
        guard (end ?? conn.head.count) <= OauthHTTP.maxHead else { return refuse(id, 431) }
        guard let end else { return }
        // Ended (taken, cancelled, out of time) since this one connected.
        guard !isOver else { return refuse(id, 400) }
        switch OauthHTTP.returned(conn.head[..<end], ask: ask, port: port) {
        case .failure(let refused): refuse(id, refused.status)
        case .success(let query): take(id, query)
        }
    }

    func closed(_ id: Int) {
        conns[id] = nil
    }

    /// Takes nothing from here on.
    func stop() {
        isOver = true
        onTaken = nil
        onAnswered = nil
    }

    private func take(_ id: Int, _ query: String) {
        guard let conn = conns.removeValue(forKey: id) else { return }
        let taken = onTaken
        var answered = onAnswered
        stop()
        taken?()
        // Nobody left to give it to: the sign-in is started again in Pill.
        guard hasPage() else { return answer(conn, OauthHTTP.refusal(400)) }
        let once = { [hasPage] in
            if hasPage() { answered?(query) }
            answered = nil
        }
        // The return is here whether or not the browser reads its page.
        queue.asyncAfter(deadline: .now() + Self.answerTimeout) { once() }
        answer(conn, OauthHTTP.completionPage(query)) { once() }
    }

    private func refuse(_ id: Int, _ status: Int) {
        guard let conn = conns.removeValue(forKey: id) else { return }
        answer(conn, OauthHTTP.refusal(status))
    }

    private func answer(_ conn: Conn, _ bytes: Data, completion: @escaping () -> Void = {}) {
        conn.io.write(bytes, completion: completion)
        conn.io.finish()
    }
}

// MARK: - Network.framework listener

#if canImport(Network)
/// The app's one capture. A newer start ends the one before it: a phone or tablet shows one sign-in page at a time.
/// Everything is on its own queue, `tell` and every completion too.
public final class OauthCapture {
    public enum Started: Equatable {
        case listening(id: String, port: UInt16)
        case portInUse
        case failed(String)
    }

    public enum Kind: String {
        case caught, timeout, cancelled, error
    }

    /// How a capture ended, told once. `query` only when caught: the browser's, undecoded, with no `?`.
    public struct Event {
        public let id: String
        public let kind: Kind
        public let query: String?
        public let detail: String?
    }

    /// The app's pages, counted. Any thread: a page that left counts at once, not when the queue gets to it.
    private final class Pages {
        private let lock = NSLock()
        private var count = 0

        var now: Int {
            lock.lock()
            defer { lock.unlock() }
            return count
        }

        func next() {
            lock.lock()
            defer { lock.unlock() }
            count += 1
        }
    }

    private final class Capture {
        let id = String(MediaProxyToken.generate().prefix(32))
        let ask: OauthCaptureAsk
        let engine: OauthCaptureEngine
        /// Wall clock: time the device or the app slept through counts.
        let deadline: Date
        var listener: OauthLoopbackListener
        var port: UInt16 = 0
        /// The app was suspended, or the system took the listener: it may look open and take nothing.
        var isStale = false
        var isRebinding = false
        var rebinds = 0

        init(_ ask: OauthCaptureAsk, queue: DispatchQueue, hasPage: @escaping () -> Bool) {
            self.ask = ask
            engine = OauthCaptureEngine(ask: ask, port: 0, queue: queue)
            engine.hasPage = hasPage
            deadline = Date().addingTimeInterval(ask.ttl)
            listener = OauthLoopbackListener(queue: queue)
        }
    }

    /// Times in a row a capture is bound again before it counts as failing, and the wait between them.
    private static let maxRebinds = 10
    private static let rebindPause: TimeInterval = 0.2
    private static let replaced = "another sign-in was started"

    private let queue = DispatchQueue(label: "dev.pill.app.oauth-capture")
    private let tell: (Event) -> Void
    /// A capture is the page's that asked for it.
    private let pages = Pages()
    /// Listening, or about to.
    private var current: Capture?
    private var inBackground = false
    /// Listeners letting their ports go: nothing is bound until they have.
    private let closing = DispatchGroup()

    public init(tell: @escaping (Event) -> Void) {
        self.tell = tell
    }

    /// Answered once the port is bound, so the sign-in page is opened only when its return can be taken.
    public func start(_ ask: OauthCaptureAsk, completion: @escaping (Started) -> Void) {
        let page = pages.now
        queue.async {
            let capture = Capture(ask, queue: self.queue, hasPage: { [pages = self.pages] in pages.now == page })
            let before = self.current
            self.current = capture
            if let before { self.close(before, .cancelled, Self.replaced) }
            self.closing.notify(queue: self.queue) { self.bind(capture, completion) }
        }
    }

    /// Ends a capture with no return; false when it ended already, or its return was taken first. Its port is free
    /// once this completes.
    public func end(_ id: String, kind: Kind = .cancelled, detail: String? = nil, completion: @escaping (Bool) -> Void = { _ in }) {
        queue.async {
            guard let capture = self.current, capture.id == id else { return completion(false) }
            self.current = nil
            self.close(capture, kind, detail) { completion(true) }
        }
    }

    /// The page that asked is gone: nobody knows the id any more, so nobody is told.
    public func pageLeft() {
        pages.next()
        queue.async {
            guard let capture = self.current else { return }
            self.current = nil
            capture.engine.stop()
            self.letGo(capture)
        }
    }

    public func enteredBackground() {
        queue.async { self.inBackground = true }
    }

    /// The time iOS gives in the back is over: the app is about to be suspended, and its listener with it.
    public func backgroundTimeEnded() {
        queue.async { self.current?.isStale = true }
    }

    /// In front again: a listener the suspension may have taken is opened anew, on the same port.
    public func enteringForeground() {
        queue.async {
            self.inBackground = false
            guard let capture = self.current, !self.endIfExpired(capture), capture.isStale else { return }
            capture.rebinds = 0
            self.rebind(capture)
        }
    }

    private func bind(_ capture: Capture, _ completion: @escaping (Started) -> Void) {
        // Replaced, or its page left, while the one before it closed.
        guard current === capture else { return completion(.failed(Self.replaced)) }
        listen(capture, on: capture.ask.port) { [weak self] result in
            guard let self else { return }
            guard self.current === capture else {
                self.letGo(capture) { completion(.failed(Self.replaced)) }
                return
            }
            switch result {
            case .success(let port):
                capture.port = port
                capture.engine.port = port
                self.queue.asyncAfter(wallDeadline: .now() + capture.ask.ttl) { [weak self, weak capture] in
                    if let self, let capture { _ = self.endIfExpired(capture) }
                }
                completion(.listening(id: capture.id, port: port))
            case .failure(let failure):
                self.current = nil
                capture.engine.stop()
                self.letGo(capture) { completion(failure == .inUse ? .portInUse : .failed("the listener could not start")) }
            }
        }
    }

    private func listen(_ capture: Capture, on port: UInt16, _ completion: @escaping (Result<UInt16, OauthLoopbackListener.Failure>) -> Void) {
        capture.engine.onTaken = { [weak self, weak capture] in
            guard let self, let capture else { return }
            // Single use: the port is let go before the browser is answered.
            if self.current === capture { self.current = nil }
            self.letGo(capture)
        }
        capture.engine.onAnswered = { [tell, id = capture.id] query in
            tell(Event(id: id, kind: .caught, query: query, detail: nil))
        }
        capture.listener.onLost = { [weak self, weak capture] in
            guard let self, let capture, self.current === capture else { return }
            capture.isStale = true
            if !self.inBackground { self.rebind(capture) }
        }
        capture.listener.open(port, host: capture.ask.host, engine: capture.engine, completion)
    }

    /// The same port for the same capture, once the old listener has let it go. Another program that took it meanwhile
    /// is never shared with: the capture ends, and the page asks for the address instead.
    private func rebind(_ capture: Capture) {
        guard !capture.isRebinding else { return }
        guard capture.rebinds < Self.maxRebinds else {
            current = nil
            close(capture, .error, "the listener was lost")
            return
        }
        capture.isRebinding = true
        capture.isStale = false
        capture.rebinds += 1
        letGo(capture) { [weak self] in
            guard let self, self.current === capture else { return }
            capture.listener = OauthLoopbackListener(queue: self.queue)
            self.listen(capture, on: capture.port) { [weak self] result in
                guard let self else { return }
                capture.isRebinding = false
                guard self.current === capture else { return self.letGo(capture) }
                guard case .failure = result else {
                    // Suspended again while it was opened.
                    if capture.isStale, !self.inBackground { self.rebind(capture) }
                    return
                }
                capture.isStale = true
                self.queue.asyncAfter(deadline: .now() + Self.rebindPause) { [weak self] in
                    guard let self, self.current === capture, !self.inBackground, capture.isStale else { return }
                    self.rebind(capture)
                }
            }
        }
    }

    /// Whether a capture's time ran out, ending it if so.
    private func endIfExpired(_ capture: Capture) -> Bool {
        guard current === capture, Date() >= capture.deadline else { return false }
        current = nil
        close(capture, .timeout, nil)
        return true
    }

    /// Closes a capture's listener; `then` once its port is free.
    private func letGo(_ capture: Capture, then: @escaping () -> Void = {}) {
        closing.enter()
        capture.listener.close { [closing] in
            then()
            closing.leave()
        }
    }

    /// Told once the port is let go.
    private func close(_ capture: Capture, _ kind: Kind, _ detail: String?, then: @escaping () -> Void = {}) {
        capture.engine.stop()
        letGo(capture) { [tell] in
            // One never answered as listening has no id anyone knows.
            if capture.port != 0, capture.engine.hasPage() { tell(Event(id: capture.id, kind: kind, query: nil, detail: detail)) }
            then()
        }
    }
}

/// One `NWListener` on 127.0.0.1, opened once and closed once.
final class OauthLoopbackListener {
    enum Failure: Error, Equatable {
        case inUse
        case other
    }

    private static let probeTimeout: TimeInterval = 0.25
    /// How long a cancelled listener may take to say it let its port go.
    private static let closeTimeout: TimeInterval = 1

    private let queue: DispatchQueue
    private var listener: NWListener?
    private var isClosed = false
    /// Who waits for the port to be bound.
    private var opening: ((Result<UInt16, Failure>) -> Void)?
    private var closers: [() -> Void] = []
    /// It stopped listening by itself after it was open.
    var onLost: (() -> Void)?

    init(queue: DispatchQueue) {
        self.queue = queue
    }

    /// iOS lets a port be bound on 127.0.0.1 while another app holds it on every address, so a fixed one is asked first
    /// whether anyone answers there; for a `localhost` redirect on `[::1]` too, where the browser may go first.
    func open(_ port: UInt16, host: OauthCaptureAsk.Host, engine: OauthCaptureEngine, _ completion: @escaping (Result<UInt16, Failure>) -> Void) {
        guard port != 0 else { return listen(port, reuse: false, engine, completion) }
        let hosts: [NWEndpoint.Host] = host == .localhost ? [.ipv4(.loopback), .ipv6(.loopback)] : [.ipv4(.loopback)]
        answers(hosts[...], port) { [self] held in
            if held { return completion(.failure(.inUse)) }
            listen(port, reuse: false, engine) { [self] result in
                guard case .failure(.inUse) = result else { return completion(result) }
                // In use though nobody answers: connections of a sign-in just done, still winding down.
                listen(port, reuse: true, engine, completion)
            }
        }
    }

    private func listen(_ port: UInt16, reuse: Bool, _ engine: OauthCaptureEngine, _ completion: @escaping (Result<UInt16, Failure>) -> Void) {
        guard !isClosed else { return completion(.failure(.other)) }
        let params = NWParameters.tcp
        // 127.0.0.1 only, never a LAN address: nothing but this device reaches it (`isLoopback` checks each peer too). Not
        // `acceptLocalOnly` as well: with it iOS 27 drops every loopback connection before the handler hears of it.
        params.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: NWEndpoint.Port(rawValue: port) ?? .any)
        params.allowLocalEndpointReuse = reuse
        let listener: NWListener
        do {
            listener = try NWListener(using: params)
        } catch {
            return completion(.failure(Self.failure(error)))
        }
        self.listener = listener
        listener.newConnectionHandler = { [queue, weak engine] connection in
            guard let engine, Self.isLoopback(connection.endpoint) else { return connection.cancel() }
            NWOauthConnection(connection, queue: queue).start(engine)
        }
        opening = completion
        listener.stateUpdateHandler = { [weak self, weak listener] state in
            guard let self, let listener, self.listener === listener else { return }
            switch state {
            case .ready:
                guard let done = self.opening else { return }
                self.opening = nil
                if let bound = listener.port?.rawValue, bound != 0 { done(.success(bound)) } else { done(.failure(.other)) }
            case .failed(let error), .waiting(let error):
                if let done = self.opening {
                    self.opening = nil
                    self.listener = nil
                    listener.cancel()
                    done(.failure(Self.failure(error)))
                } else {
                    self.onLost?()
                }
            case .cancelled:
                self.closed()
            default:
                break
            }
        }
        listener.start(queue: queue)
    }

    /// `done` once the port is free. Connections already taken are not cut.
    func close(_ done: @escaping () -> Void) {
        isClosed = true
        onLost = nil
        guard let listener else { return done() }
        closers.append(done)
        guard closers.count == 1 else { return }
        listener.cancel()
        queue.asyncAfter(deadline: .now() + Self.closeTimeout) { self.closed() }
    }

    private func closed() {
        listener = nil
        // Closed before it was open: whoever waits is told so.
        let unopened = opening
        opening = nil
        unopened?(.failure(.other))
        let waiting = closers
        closers = []
        waiting.forEach { $0() }
    }

    /// Whether something takes connections at one of these addresses now.
    private func answers(_ hosts: ArraySlice<NWEndpoint.Host>, _ port: UInt16, _ completion: @escaping (Bool) -> Void) {
        guard !isClosed, let host = hosts.first, let number = NWEndpoint.Port(rawValue: port) else { return completion(false) }
        let connection = NWConnection(host: host, port: number, using: .tcp)
        var pending = true
        let finish = { [self] (held: Bool) in
            guard pending else { return }
            pending = false
            connection.stateUpdateHandler = nil
            connection.cancel()
            if held { completion(true) } else { answers(hosts.dropFirst(), port, completion) }
        }
        connection.stateUpdateHandler = { state in
            switch state {
            case .ready: finish(true)
            // Refused: `waiting` for a listener to come up.
            case .waiting, .failed, .cancelled: finish(false)
            default: break
            }
        }
        queue.asyncAfter(deadline: .now() + Self.probeTimeout) { finish(false) }
        connection.start(queue: queue)
    }

    private static func failure(_ error: Error) -> Failure {
        if case .posix(.EADDRINUSE)? = error as? NWError { return .inUse }
        return .other
    }

    private static func isLoopback(_ endpoint: NWEndpoint) -> Bool {
        guard case .hostPort(host: .ipv4(let address), port: _) = endpoint else { return false }
        return address.isLoopback
    }
}

/// An `NWConnection` as the engine's transport; everything on the capture's queue. Keeps itself until it is cancelled.
final class NWOauthConnection: OauthCaptureConnection {
    /// After the answer, what is still being sent is read and dropped this long: closing on unread bytes may reset the
    /// connection before the answer is read.
    private static let lingerTime: TimeInterval = 0.5
    private static let finishTimeout: TimeInterval = 5

    private let connection: NWConnection
    private let queue: DispatchQueue
    private var isCancelled = false
    private var isFinishing = false

    init(_ connection: NWConnection, queue: DispatchQueue) {
        self.connection = connection
        self.queue = queue
    }

    func start(_ engine: OauthCaptureEngine) {
        guard let id = engine.accept(self) else { return connection.cancel() }
        connection.stateUpdateHandler = { [self] state in
            switch state {
            case .ready:
                receive(engine, id)
            case .failed, .cancelled:
                engine.closed(id)
                abort()
            default:
                break
            }
        }
        connection.start(queue: queue)
    }

    private func receive(_ engine: OauthCaptureEngine, _ id: Int) {
        connection.receive(minimumIncompleteLength: 1, maximumLength: 16 * 1024) { [self] data, _, isComplete, error in
            if let data, !data.isEmpty { engine.received(id, data) }
            if isComplete || error != nil {
                engine.closed(id)
                // Done sending, it may still be reading its answer: `finish` ends it.
                if error != nil || !isFinishing { abort() }
            } else if !isCancelled {
                receive(engine, id)
            }
        }
    }

    func write(_ data: Data, completion: @escaping () -> Void) {
        connection.send(content: data, completion: .contentProcessed { _ in completion() })
    }

    func finish() {
        isFinishing = true
        connection.send(content: nil, contentContext: .finalMessage, isComplete: true, completion: .contentProcessed { [self] _ in
            queue.asyncAfter(deadline: .now() + Self.lingerTime) { self.abort() }
        })
        // A peer that reads nothing does not hold it open.
        queue.asyncAfter(deadline: .now() + Self.finishTimeout) { self.abort() }
    }

    func abort() {
        guard !isCancelled else { return }
        isCancelled = true
        connection.stateUpdateHandler = nil
        connection.cancel()
    }
}
#endif
