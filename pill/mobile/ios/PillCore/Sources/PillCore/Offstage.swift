import Foundation

// A file drawn in a web view that is never shown, so that nothing in it can hold up the app: what may be asked of that
// view, and who has it. The view itself, with a web process that is not the app page's, is the app's (`PillOffstage.swift`).
// Nothing here is WebKit's, so all of it is tested as plain Swift. The desktop's twin is `pill/desktop/src/offstage.rs`,
// Android's `OffstageDesk.kt`, and what asks is the page's (`client/app/src/deliverables/library/nativeStage.ts`).

/// Why a command was not carried out: the page reads the word, and knows no other (`faultOf` in `nativeStage.ts`).
public enum OffstageFault: String, Equatable {
    /// The view is at another command.
    case busy
    /// Stopped: its time was up.
    case timeout
    /// The view's process went by itself.
    case died
    /// There is no such view any more, which says nothing of the file.
    case gone
    /// Past what may be asked.
    case refused
    /// The file does not draw; the view is as it was.
    case failed
    /// There is no such view to be had here.
    case unavailable
}

/// What a command came to.
public enum OffstageTold: Equatable {
    case opened(sessionId: String, drawn: Bool, title: String, blurb: String)
    /// Base64, as the view's page gave it, its head read and found to be a PNG of the size that was asked for.
    case painted(png: String)
    case refused(OffstageFault)
}

/// `offstageOpen`'s words. `timeoutMs` nil: left out.
public struct OffstageOpen {
    public var sessionId: String?
    public var code: String
    public var kind: String
    public var text: String
    public var side: Double
    public var timeoutMs: Double?

    public init(sessionId: String?, code: String, kind: String, text: String, side: Double, timeoutMs: Double?) {
        (self.sessionId, self.code, self.kind, self.text, self.side, self.timeoutMs) = (sessionId, code, kind, text, side, timeoutMs)
    }
}

/// `offstagePaint`'s words.
public struct OffstagePaint {
    public var sessionId: String
    public var across: Double
    public var down: Double
    public var x: Double
    public var y: Double
    public var w: Double
    public var h: Double
    public var timeoutMs: Double?

    public init(sessionId: String, across: Double, down: Double, x: Double, y: Double, w: Double, h: Double, timeoutMs: Double?) {
        (self.sessionId, self.across, self.down) = (sessionId, across, down)
        (self.x, self.y, self.w, self.h, self.timeoutMs) = (x, y, w, h, timeoutMs)
    }
}

/// What may be asked, the page the view runs, and what is made of its answers.
public enum OffstageRules {
    /// The most bytes of the app's own script, and of a file's text.
    public static let codeMost = 2 << 20
    public static let textMost = 32 << 20
    /// Every side of a picture is under this, and its points are no more than `canvasMost` (`bounds.ts`).
    public static let sideMost = 16_384.0
    public static let canvasMost = 4_000_000.0
    /// The largest PNG of so many points, as base64: each as it is, and the little a PNG adds.
    public static let pngMost = (4_000_000 * 4 + (1 << 20) + 2) / 3 * 4
    /// The most the view's page may say at once: that PNG, and the words around it.
    public static let saidMost = pngMost + (64 << 10)
    /// The most characters of a title or a blurb.
    public static let wordsMost = 4_096
    /// No place in a drawing is further out.
    public static let far = 1e7
    /// How long a view is kept past its last command, in milliseconds.
    public static let restMs = 10_000.0
    /// The one way out its page has: a `WKScriptMessageHandler` of this name.
    public static let handler = "pillOffstage"

    /// How long a command may take: what it asks, held between a tenth of a second and ten, and five where it does not say.
    public static func within(_ ms: Double?) -> Double {
        guard let ms, !ms.isNaN else { return 5_000 }
        return min(max(ms, 100), 10_000)
    }

    public static func allows(_ req: OffstageOpen) -> Bool {
        !req.code.isEmpty && req.code.utf8.count <= codeMost && req.text.utf8.count <= textMost
            && ["drawing", "slide", "site"].contains(req.kind) && req.side >= 0 && req.side < sideMost && staysAScript(req.code)
    }

    public static func allows(_ req: OffstagePaint) -> Bool {
        let side = { (n: Double) in n >= 1 && n < sideMost && n.rounded() == n }
        return side(req.across) && side(req.down) && req.across * req.down <= canvasMost
            && [req.x, req.y, req.w, req.h].allSatisfy { $0.isFinite && abs($0) <= far }
    }

    /// Whether `code` is all of it script where it stands in `page`. The app writes it so (`inlineScript`).
    public static func staysAScript(_ code: String) -> Bool {
        let has = { (word: String) in code.range(of: word, options: [.caseInsensitive, .literal]) != nil }
        return !has("</script") && !(has("<!--") && has("<script"))
    }

    /// The view's page, about the app's script. It loads nothing and may run that one script, which is the one thing in it: a
    /// file's text comes later, as words. Each thing said bears the view's own word (`token`), which only that script was given.
    private static let head = """
        <!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'nonce-__NONCE__'; style-src 'unsafe-inline'; img-src data:; font-src data:; base-uri 'none'; form-action 'none'"></head><body><script nonce="__NONCE__">((offstageToken, offstageNative) => {document.currentScript.remove();
        """
    private static let tail = """

        })("__TOKEN__", ((secret) => {
          const to = window.webkit.messageHandlers.pillOffstage;
          const post = to.postMessage.bind(to);
          let on = null;
          const hear = (token, asked) => { if (token === secret && on) on(asked); };
          Object.defineProperty(window, "pillOffstage", { value: hear, configurable: false, writable: false, enumerable: false });
          return Object.freeze({ say: (said) => post(String(said)), hear: (f) => { on ??= f; } });
        })("__TOKEN__"));</script></body></html>
        """

    /// That page with the script and the words of this one view in it: the script is never looked in for them.
    public static func page(code: String, token: String, nonce: String) -> String {
        let words = { (part: String) in part.replacingOccurrences(of: "__NONCE__", with: nonce).replacingOccurrences(of: "__TOKEN__", with: token) }
        return words(head) + code + words(tail)
    }

    /// A command as the page is given it: JSON, which is script as it stands, and never the file's text by itself.
    static func command(_ token: String, _ asked: String) -> String { "window.pillOffstage(\"\(token)\",\(asked));" }

    /// A file to open, but for its number: written out once, and not on the thread the view is on.
    static func asked(_ req: OffstageOpen) -> String? {
        struct Asked: Encodable {
            let t = "open"
            let `as`: String
            let text: String
            let side: Double
        }
        return json(Asked(as: req.kind, text: req.text, side: req.side))
    }

    static func asked(_ req: OffstagePaint) -> String? {
        struct Asked: Encodable {
            let t = "paint"
            let across: Int
            let down: Int
            let x: Double
            let y: Double
            let w: Double
            let h: Double
        }
        return json(Asked(across: Int(req.across), down: Int(req.down), x: req.x, y: req.y, w: req.w, h: req.h))
    }

    private static func json(_ asked: some Encodable) -> String? {
        (try? JSONEncoder().encode(asked)).map { String(decoding: $0, as: UTF8.self) }
    }

    /// Whether `png` (base64) begins as a PNG that says it is `across` by `down`. The page reads the rest of it.
    public static func isPng(_ png: String, across: Double, down: Double) -> Bool {
        guard png.utf8.count >= 44, png.utf8.count <= pngMost, let start = Data(base64Encoded: String(png.prefix(32))), start.count == 24 else { return false }
        let head = [UInt8](start)
        let u32 = { (at: Int) -> UInt32 in head[at..<at + 4].reduce(0) { $0 << 8 | UInt32($1) } }
        return head.starts(with: [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]) && u32(12) == 0x4948_4452 && Double(u32(16)) == across && Double(u32(20)) == down
    }

    /// A word nobody can guess.
    public static func secret() -> String {
        var random = SystemRandomNumberGenerator()
        return (0..<16).map { _ in String(format: "%02x", UInt8.random(in: .min ... .max, using: &random)) }.joined()
    }
}

/// A command looked over and written out, before the view's thread has it. Nil: past what may be asked.
public struct OffstageAsk {
    enum What {
        case open(sessionId: String?, code: String)
        case paint(sessionId: String, across: Double, down: Double)
    }

    let what: What
    let timeoutMs: Double
    /// Its JSON, less the brace it begins with: the number goes before.
    private let rest: Substring

    public init?(_ req: OffstageOpen) {
        guard OffstageRules.allows(req), let asked = OffstageRules.asked(req) else { return nil }
        (what, timeoutMs, rest) = (.open(sessionId: req.sessionId, code: req.code), OffstageRules.within(req.timeoutMs), asked.dropFirst())
    }

    public init?(_ req: OffstagePaint) {
        guard OffstageRules.allows(req), let asked = OffstageRules.asked(req) else { return nil }
        (what, timeoutMs, rest) = (.paint(sessionId: req.sessionId, across: req.across, down: req.down), OffstageRules.within(req.timeoutMs), asked.dropFirst())
    }

    func command(_ token: String, _ n: Int) -> String { OffstageRules.command(token, "{\"n\":\(n),\(rest)") }
}

/// What the view's page says, read: nil for anything that is not of its making.
public struct OffstageSaid: Decodable {
    let token: String
    let n: Int
    let t: String
    let drawn: Bool
    let title: String
    let blurb: String
    let png: String

    private enum Key: String, CodingKey { case type, token, n, t, drawn, title, blurb, png }
    private struct NotOurs: Error {}

    public init(from decoder: Decoder) throws {
        let said = try decoder.container(keyedBy: Key.self)
        guard try said.decode(String.self, forKey: .type) == "pill-offstage-native" else { throw NotOurs() }
        token = try said.decode(String.self, forKey: .token)
        n = try said.decode(Int.self, forKey: .n)
        t = try said.decode(String.self, forKey: .t)
        drawn = try said.decodeIfPresent(Bool.self, forKey: .drawn) ?? false
        title = String(try said.decodeIfPresent(String.self, forKey: .title)?.prefix(OffstageRules.wordsMost) ?? "")
        blurb = String(try said.decodeIfPresent(String.self, forKey: .blurb)?.prefix(OffstageRules.wordsMost) ?? "")
        png = try said.decodeIfPresent(String.self, forKey: .png) ?? ""
    }

    public static func of(_ text: String) -> OffstageSaid? {
        guard text.utf8.count <= OffstageRules.saidMost else { return nil }
        return try? JSONDecoder().decode(OffstageSaid.self, from: Data(text.utf8))
    }
}

/// A view that is there, its web process its own.
public protocol OffstageView: AnyObject {
    /// Runs a script in its page.
    func run(_ js: String)
    /// Lets go of it and of its process, whatever that is doing.
    func end()
}

public protocol OffstageStage: AnyObject {
    /// A new view, about to load `page`. What it says goes to `hear` with `id`, its end to `lost`.
    func raise(id: Int, page: String) -> OffstageView
    func after(ms: Double, _ then: @escaping () -> Void)
}

/// The one view and who has it: one file at a time, its answer waited for so long and no longer. All of it on one thread, the
/// main one, as a web view is, but for `turn`.
public final class OffstageDesk {
    public typealias Tell = (OffstageTold) -> Void

    private final class Session {
        let id = OffstageRules.secret()
        let token: String
        let viewId: Int
        let code: String
        let view: OffstageView
        /// Run once its page has said it is there.
        var pending: String?
        var up = false
        var waiting: (n: Int, ask: OffstageAsk, tell: Tell)?
        /// The last command it was given.
        var touched = 0

        init(token: String, viewId: Int, code: String, view: OffstageView, pending: String) {
            (self.token, self.viewId, self.code, self.view, self.pending) = (token, viewId, code, view, pending)
        }
    }

    private unowned let stage: OffstageStage
    private var session: Session?
    /// Numbers the commands and the views, never the same twice.
    private var last = 0
    private let lock = NSLock()
    /// How many times the page has left: under `lock`.
    private var leaves = 0

    /// Whose turn it is: another once the page has left. Taken, on any thread, as a command comes, and shown with it (`ask`).
    public var turn: Int {
        lock.lock()
        defer { lock.unlock() }
        return leaves
    }

    public init(stage: OffstageStage) { self.stage = stage }

    private func next() -> Int {
        last += 1
        return last
    }

    /// `turn`: what it was as the command came. Looked over on a thread of its own, one may get here after the page that sent it
    /// has left: no view is begun for it, nor one that is there asked.
    public func ask(_ ask: OffstageAsk, turn: Int, _ tell: @escaping Tell) {
        guard turn == self.turn else { return tell(.refused(.gone)) }
        switch ask.what {
        case let .open(sessionId, code): open(ask, sessionId, code, tell)
        case let .paint(sessionId, _, _):
            guard let at = session, at.id == sessionId, at.up else { return tell(.refused(.gone)) }
            guard at.waiting == nil else { return tell(.refused(.busy)) }
            give(at, ask, tell)
        }
    }

    private func open(_ ask: OffstageAsk, _ sessionId: String?, _ code: String, _ tell: @escaping Tell) {
        let at = session
        // Named, it is that view or none: a file is never given the time a new one takes to start.
        if let sessionId, at?.id != sessionId || at?.code != code { return tell(.refused(.gone)) }
        if at?.waiting != nil { return tell(.refused(.busy)) }
        if let at, at.up, at.code == code { return give(at, ask, tell) }
        session = nil
        at?.view.end()
        let (n, viewId, token) = (next(), next(), OffstageRules.secret())
        // Before the view is made, as making one takes a part of a second: that is out of the time asked for, and not on top of it.
        time(n, ask)
        let view = stage.raise(id: viewId, page: OffstageRules.page(code: code, token: token, nonce: OffstageRules.secret()))
        let made = Session(token: token, viewId: viewId, code: code, view: view, pending: ask.command(token, n))
        session = made
        start(made, n, ask, tell)
    }

    private func give(_ at: Session, _ ask: OffstageAsk, _ tell: @escaping Tell) {
        let n = next()
        time(n, ask)
        start(at, n, ask, tell)
        at.view.run(ask.command(at.token, n))
    }

    private func start(_ at: Session, _ n: Int, _ ask: OffstageAsk, _ tell: @escaping Tell) {
        at.touched = n
        at.waiting = (n, ask, tell)
    }

    private func time(_ n: Int, _ ask: OffstageAsk) {
        stage.after(ms: ask.timeoutMs) { [weak self] in
            guard let self, self.session?.waiting?.n == n else { return }
            self.end(.timeout)
        }
    }

    /// Ends the view: with `kill` whatever it is at, without only if that is nothing. One that is not `sessionId`'s stays.
    public func close(sessionId: String?, kill: Bool) {
        guard let at = session, sessionId == nil || sessionId == at.id, kill || at.waiting == nil else { return }
        end(.gone)
    }

    /// The page that asked has left, or the app was put away, where a command's time runs on and the view is stopped: that is
    /// no word of the file. What is still on its way from that page comes to nothing.
    public func left() {
        lock.lock()
        leaves += 1
        lock.unlock()
        end(.gone)
    }

    /// What view `id`'s page said. Anything out of turn is nothing.
    public func hear(_ id: Int, _ said: OffstageSaid) {
        guard let at = session, at.viewId == id, said.token == at.token else { return }
        if said.n == 0 {
            guard said.t == "ready", !at.up else { return }
            at.up = true
            if let pending = at.pending { at.view.run(pending) }
            at.pending = nil
            return
        }
        guard let waiting = at.waiting, waiting.n == said.n else { return }
        at.waiting = nil
        rest(at)
        switch (waiting.ask.what, said.t) {
        case (.open, "opened"): waiting.tell(.opened(sessionId: at.id, drawn: said.drawn, title: said.title, blurb: said.blurb))
        case let (.paint(_, across, down), "painted") where OffstageRules.isPng(said.png, across: across, down: down): waiting.tell(.painted(png: said.png))
        default: waiting.tell(.refused(.failed))
        }
    }

    /// View `id` is no good any more: its process went, or it never started.
    public func lost(_ id: Int, _ why: OffstageFault) {
        if session?.viewId == id { end(why) }
    }

    private func rest(_ at: Session) {
        let n = at.touched
        stage.after(ms: OffstageRules.restMs) { [weak self, weak at] in
            guard let self, let at, self.session === at, at.touched == n, at.waiting == nil else { return }
            self.end(.gone)
        }
    }

    private func end(_ why: OffstageFault) {
        guard let at = session else { return }
        session = nil
        at.view.end()
        let waiting = at.waiting
        at.waiting = nil
        waiting?.tell(.refused(why))
    }
}

/// What the view may load: the page it is given, once, which has no address; and for that page, what it has in hand.
public enum OffstageShut {
    /// Compiled by WebKit and held to by its network process. Blocks everything, and then lets through what has no address.
    public static let rulesName = "pill-offstage-1"
    public static let rules = """
        [{"trigger":{"url-filter":".*"},"action":{"type":"block"}},
         {"trigger":{"url-filter":"^data:","url-filter-is-case-sensitive":true},"action":{"type":"ignore-previous-rules"}},
         {"trigger":{"url-filter":"^about:blank$","url-filter-is-case-sensitive":true},"action":{"type":"ignore-previous-rules"}}]
        """

    /// Run in every frame before its page is: takes away the calls between browsers, whose packets are no load and go by no rule.
    public static let noCalls = "for (const name of Object.getOwnPropertyNames(window)) if (/RTC|WebTransport/.test(name)) delete window[name];"

    /// Whether the view may go to `url`: in its main frame, and only where it has been nowhere.
    public static func lets(_ url: String?, mainFrame: Bool, before: Bool) -> Bool { mainFrame && !before && url == "about:blank" }
}
