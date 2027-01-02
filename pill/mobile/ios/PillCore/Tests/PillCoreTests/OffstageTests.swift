import Foundation
import PillCore
import XCTest

/// The view that is never shown: what may be asked of it, and who has it. The desktop's matrix (`offstage.rs`).
final class OffstageTests: XCTestCase {
    /// A view that runs nothing and keeps what it was given; its page's answers are the test's to say.
    private final class Raised: OffstageView {
        let id: Int
        let page: String
        var ran: [String] = []
        var ended = 0

        init(_ id: Int, _ page: String) { (self.id, self.page) = (id, page) }

        var token: String { String(page.components(separatedBy: "})(\"").last!.prefix(32)) }

        func run(_ js: String) {
            XCTAssertEqual(ended, 0, "nothing is run in a view that has ended")
            ran.append(js)
        }

        func end() { ended += 1 }

        /// The command it was last given.
        var asked: [String: Any] {
            let head = "window.pillOffstage(\"\(token)\","
            let js = ran.last ?? ""
            XCTAssertTrue(js.hasPrefix(head) && js.hasSuffix(");"), js)
            return (try? JSONSerialization.jsonObject(with: Data(js.dropFirst(head.count).dropLast(2).utf8))) as? [String: Any] ?? [:]
        }

        var n: Int { (asked["n"] as? NSNumber)?.intValue ?? -1 }
    }

    private final class Stage: OffstageStage {
        var raised: [Raised] = []
        var timers: [(at: Double, then: () -> Void)] = []
        var now = 0.0
        /// How long making a view takes, in which nothing else is done.
        var raising = 0.0

        func raise(id: Int, page: String) -> OffstageView {
            now += raising
            XCTAssertTrue(raised.allSatisfy { $0.ended == 1 }, "one at a time")
            raised.append(Raised(id, page))
            return raised.last!
        }

        func after(ms: Double, _ then: @escaping () -> Void) { timers.append((now + ms, then)) }

        func pass(_ ms: Double) {
            now += ms
            let due = timers.filter { $0.at <= now }
            timers.removeAll { $0.at <= now }
            due.forEach { $0.then() }
        }
    }

    private var stage: Stage!
    private var desk: OffstageDesk!
    private var told: [OffstageTold] = []
    private var view: Raised { stage.raised.last! }

    override func setUp() {
        stage = Stage()
        desk = OffstageDesk(stage: stage)
        told = []
    }

    private func open(_ sessionId: String? = nil, code: String = "run()", kind: String = "drawing", text: String = "<svg/>", side: Double = 640, timeoutMs: Double? = 5_000) -> OffstageOpen {
        OffstageOpen(sessionId: sessionId, code: code, kind: kind, text: text, side: side, timeoutMs: timeoutMs)
    }

    private func paint(_ sessionId: String, _ across: Double = 8, _ down: Double = 8, x: Double = 0, timeoutMs: Double? = 5_000) -> OffstagePaint {
        OffstagePaint(sessionId: sessionId, across: across, down: down, x: x, y: 0, w: 8, h: 8, timeoutMs: timeoutMs)
    }

    private func ask(_ req: OffstageOpen) { desk.ask(OffstageAsk(req)!, turn: desk.turn) { self.told.append($0) } }
    private func ask(_ req: OffstagePaint) { desk.ask(OffstageAsk(req)!, turn: desk.turn) { self.told.append($0) } }

    private func say(_ t: String, n: Int? = nil, token: String? = nil, to id: Int? = nil, _ more: [String: Any] = [:]) {
        let said: [String: Any] = ["type": "pill-offstage-native", "token": token ?? view.token, "n": n ?? view.n, "t": t]
        let text = String(decoding: try! JSONSerialization.data(withJSONObject: said.merging(more) { $1 }), as: UTF8.self)
        desk.hear(id ?? view.id, OffstageSaid.of(text)!)
    }

    private func ready() { say("ready", n: 0) }

    private func png(_ across: UInt32, _ down: UInt32) -> String {
        let u32 = { (n: UInt32) in (0..<4).map { UInt8(truncatingIfNeeded: n >> (24 - 8 * UInt32($0))) } }
        let head: [UInt8] = [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] + u32(13) + u32(0x4948_4452) + u32(across) + u32(down)
        return Data(head + [UInt8](repeating: 0, count: 21)).base64EncodedString()
    }

    /// A view that is up, with a file open in it: its name.
    private func up() -> String {
        ask(open())
        ready()
        say("opened", ["drawn": true])
        guard case let .opened(id, true, "", "")? = told.popLast() else {
            XCTFail("not opened")
            return ""
        }
        return id
    }

    func testAFileIsOpenedAndPaintedAndTheNextHasTheSameView() {
        let text = "<svg a=\"\u{2028}é😀</script>\"/>"
        ask(open(text: text))
        XCTAssertEqual(view.ran, [], "nothing is run before its page is there")
        ready()
        XCTAssertEqual(view.ran.count, 1)
        XCTAssertEqual(view.asked["t"] as? String, "open")
        XCTAssertEqual(view.asked["as"] as? String, "drawing")
        XCTAssertEqual(view.asked["text"] as? String, text)
        XCTAssertEqual(view.asked["side"] as? Double, 640)
        say("opened", ["drawn": true, "title": "T", "blurb": String(repeating: "b", count: 5_000)])
        guard case let .opened(id, drawn, title, blurb)? = told.popLast() else { return XCTFail("not opened") }
        XCTAssertTrue(drawn)
        XCTAssertEqual(title, "T")
        XCTAssertEqual(blurb.count, 4_096)

        ask(OffstagePaint(sessionId: id, across: 32, down: 20, x: -4, y: 0, w: 328.5, h: 200, timeoutMs: nil))
        var asked = view.asked
        asked["n"] = nil
        XCTAssertEqual(asked.removeValue(forKey: "t") as? String, "paint")
        XCTAssertEqual(asked as? [String: Double], ["across": 32, "down": 20, "x": -4, "y": 0, "w": 328.5, "h": 200])
        say("painted", ["png": png(32, 20)])
        XCTAssertEqual(told, [.painted(png: png(32, 20))])

        ask(open(id, text: "two"))
        XCTAssertEqual(stage.raised.count, 1)
        XCTAssertEqual(view.asked["text"] as? String, "two")
    }

    func testWhatMakingTheViewTakesIsOutOfTheFilesTime() {
        stage.raising = 700
        ask(open())
        stage.pass(4_299)
        XCTAssertEqual(told, [])
        stage.pass(1)
        XCTAssertEqual(told, [.refused(.timeout)])
        XCTAssertEqual(view.ended, 1)
    }

    func testItsTimeUpTheViewIsEndedAndTheNextFileHasAnother() {
        let id = up()
        ask(paint(id))
        let n = view.n
        stage.pass(4_999)
        XCTAssertEqual(view.ended, 0)
        stage.pass(1)
        XCTAssertEqual(view.ended, 1)
        XCTAssertEqual(told, [.refused(.timeout)])
        // What it still says is nobody's, and its name no one's.
        say("painted", n: n, ["png": png(8, 8)])
        ask(paint(id))
        ask(open(id))
        XCTAssertEqual(told.dropFirst(), [.refused(.gone), .refused(.gone)])
        XCTAssertEqual(stage.raised.count, 1)
        let old = view.token
        XCTAssertNotEqual(up(), id)
        XCTAssertEqual(stage.raised.count, 2)
        XCTAssertNotEqual(view.token, old)
    }

    func testAViewWhosePageNeverComesHasItsTimeToo() {
        ask(open(timeoutMs: 8_000))
        stage.pass(7_999)
        XCTAssertEqual(told, [])
        stage.pass(1)
        XCTAssertEqual(told, [.refused(.timeout)])
        XCTAssertEqual(view.ended, 1)
    }

    func testAnAnswerInTimeIsNotStoppedByTheTimeItHad() {
        let id = up()
        ask(paint(id))
        stage.pass(4_000)
        say("painted", ["png": png(8, 8)])
        ask(paint(id))
        stage.pass(2_000)
        XCTAssertEqual(view.ended, 0)
        stage.pass(3_000)
        XCTAssertEqual(told, [.painted(png: png(8, 8)), .refused(.timeout)])
    }

    func testOneThingAtATimeAndAFileByNameInThatViewAlone() {
        ask(open())
        ask(open())
        ready()
        ask(open(code: "other()"))
        XCTAssertEqual(told, [.refused(.busy), .refused(.busy)])
        told = []
        say("opened")
        guard case let .opened(id, _, _, _)? = told.popLast() else { return XCTFail("not opened") }
        ask(open("another"))
        ask(open(id, code: "other()"))
        ask(paint("another"))
        XCTAssertEqual(told, [.refused(.gone), .refused(.gone), .refused(.gone)])
        ask(paint(id))
        ask(paint(id))
        XCTAssertEqual(told.last, .refused(.busy))
        XCTAssertEqual(stage.raised.count, 1)
    }

    func testAnotherScriptHasAnotherViewTheOldOneEndedFirst() {
        _ = up()
        ask(open(code: "other()"))
        XCTAssertEqual(stage.raised.map(\.ended), [1, 0])
        XCTAssertTrue(view.page.contains("other()"))
    }

    func testAProcessThatGoesIsSaidOfTheFileItWasAt() {
        let id = up()
        ask(paint(id))
        desk.lost(view.id + 7, .died)
        XCTAssertEqual(told, [])
        desk.lost(view.id, .died)
        XCTAssertEqual(told, [.refused(.died)])
        _ = up()
        desk.lost(view.id, .died)
        XCTAssertEqual(told.count, 1)
        XCTAssertTrue(stage.raised.allSatisfy { $0.ended == 1 })
    }

    func testCloseWithKillEndsItAtAnythingWithoutOnlyAtNothing() {
        let id = up()
        ask(paint(id))
        desk.close(sessionId: id, kill: false)
        desk.close(sessionId: "another", kill: true)
        XCTAssertEqual(view.ended, 0)
        desk.close(sessionId: id, kill: true)
        XCTAssertEqual(view.ended, 1)
        XCTAssertEqual(told, [.refused(.gone)])
        _ = up()
        desk.close(sessionId: nil, kill: false)
        XCTAssertEqual(view.ended, 1)
        desk.close(sessionId: nil, kill: true)
    }

    func testThePageGoneOrTheAppPutAwaySaysNothingOfTheFile() {
        desk.left()
        let id = up()
        ask(paint(id))
        desk.left()
        XCTAssertEqual(told, [.refused(.gone)])
        XCTAssertEqual(view.ended, 1)
    }

    func testWhatWasOnItsWayAsThePageLeftBeginsNoView() {
        // Taken as it came and looked over elsewhere, it gets here only after the page has left.
        let turn = desk.turn
        desk.left()
        desk.ask(OffstageAsk(open())!, turn: turn) { self.told.append($0) }
        XCTAssertEqual(told, [.refused(.gone)])
        XCTAssertTrue(stage.raised.isEmpty)

        // With a view up, and at a file: that one is ended at once, and what was behind it finds neither it nor another.
        told = []
        let id = up()
        let behind = desk.turn
        ask(paint(id))
        desk.left()
        XCTAssertEqual(view.ended, 1)
        XCTAssertEqual(told, [.refused(.gone)])
        for late in [OffstageAsk(paint(id))!, OffstageAsk(open(id))!, OffstageAsk(open())!] { desk.ask(late, turn: behind) { self.told.append($0) } }
        XCTAssertEqual(told, Array(repeating: .refused(.gone), count: 4))
        XCTAssertEqual(stage.raised.count, 1)

        // The next page has a view of its own, which what is left of the last one's does not disturb.
        told = []
        let next = up()
        desk.ask(OffstageAsk(open(code: "other()"))!, turn: behind) { self.told.append($0) }
        XCTAssertEqual(told, [.refused(.gone)])
        XCTAssertEqual(stage.raised.count, 2)
        XCTAssertEqual(view.ended, 0)
        ask(paint(next))
        say("painted", ["png": png(8, 8)])
        XCTAssertEqual(told.last, .painted(png: png(8, 8)))
    }

    func testWhoseTurnItIsMayBeAskedOnAnyThreadAsThePageLeaves() {
        let desk = self.desk!
        let before = desk.turn
        let stop = DispatchGroup()
        for _ in 0..<4 {
            DispatchQueue.global().async(group: stop) {
                var last = before
                for _ in 0..<2_000 {
                    let now = desk.turn
                    XCTAssertGreaterThanOrEqual(now, last)
                    last = now
                }
            }
        }
        for _ in 0..<500 { desk.left() }
        stop.wait()
        XCTAssertEqual(desk.turn, before + 500)
    }

    func testItIsLetGoOfOnceNothingIsAskedForAWhile() {
        let id = up()
        stage.pass(6_000)
        ask(paint(id))
        say("painted", ["png": png(8, 8)])
        stage.pass(6_000)
        XCTAssertEqual(view.ended, 0)
        stage.pass(4_000)
        XCTAssertEqual(view.ended, 1)
    }

    func testWhatIsOutOfTurnOrHasNotItsWordIsNothing() {
        ask(open())
        ready()
        say("opened", token: String(repeating: "0", count: 32))
        say("opened", n: view.n + 1)
        say("opened", to: view.id + 1)
        ready()
        XCTAssertEqual(told, [])
        XCTAssertEqual(view.ran.count, 1, "ready once is ready")
        say("failed")
        XCTAssertEqual(told, [.refused(.failed)])
        XCTAssertEqual(view.ended, 0, "the view is as it was")
        let ours = #"{"type":"pill-offstage-native","token":"t","n":1,"t":"opened"}"#
        XCTAssertNotNil(OffstageSaid.of(ours))
        for bad in ["", "{", "[]", "null", "{}", ours.replacingOccurrences(of: "native", with: "x"), ours.replacingOccurrences(of: "1", with: "\"1\""), ours.replacingOccurrences(of: "1", with: "1.5"), String(repeating: "x", count: OffstageRules.saidMost + 1)] {
            XCTAssertNil(OffstageSaid.of(bad), String(bad.prefix(80)))
        }
    }

    func testAPictureIsAPNGOfTheSizeAskedForOrNone() {
        let id = up()
        for bad in ["", "AAAA", png(8, 9), png(9, 8), String(repeating: "!", count: 60), "AAAA" + png(8, 8), String(png(8, 8).prefix(40))] {
            ask(paint(id))
            say("painted", ["png": bad])
            XCTAssertEqual(told.last, .refused(.failed), bad)
        }
        ask(paint(id))
        say("opened")
        XCTAssertEqual(told.last, .refused(.failed))
    }

    func testWhatMayBeAskedIsBounded() {
        let long = { (s: String, n: Int) in String(repeating: s, count: n) }
        let fine = [open(), open(kind: "slide"), open(kind: "site", side: 0), open(text: ""), open(code: long("x", OffstageRules.codeMost)), open(text: long("é", OffstageRules.textMost / 2)), open(code: "'<!--'"), open(code: "'<script'")]
        for (i, req) in fine.enumerated() { XCTAssertTrue(OffstageRules.allows(req), "\(i)") }
        let not = [
            open(code: ""), open(code: long("x", OffstageRules.codeMost + 1)), open(text: long("é", OffstageRules.textMost / 2) + "x"),
            open(kind: "page"), open(kind: ""), open(side: -1), open(side: 16_384), open(side: .nan), open(side: .infinity),
            open(code: "'</SCRIPT'"), open(code: "'<!--<Script'"),
        ]
        for (i, req) in not.enumerated() {
            XCTAssertFalse(OffstageRules.allows(req), "\(i)")
            XCTAssertNil(OffstageAsk(req), "\(i)")
        }
        for (across, down) in [(1.0, 1.0), (2_000, 2_000), (16_383, 244)] { XCTAssertTrue(OffstageRules.allows(paint("s", across, down)), "\(across) \(down)") }
        for (across, down) in [(0.0, 1.0), (1, 0), (1.5, 1), (2_000, 2_001), (16_384, 1), (.nan, 1), (.infinity, 1)] { XCTAssertNil(OffstageAsk(paint("s", across, down)), "\(across) \(down)") }
        XCTAssertTrue(OffstageRules.allows(paint("s", x: -1e7)))
        for x in [1e7 + 1, .nan, -.infinity] { XCTAssertFalse(OffstageRules.allows(paint("s", x: x)), "\(x)") }
    }

    func testTimeIsHeldBetweenATenthOfASecondAndTen() {
        for (asked, had) in [(nil, 5_000), (.nan, 5_000), (0, 100), (99, 100), (4_000, 4_000), (10_001, 10_000), (.infinity, 10_000), (-5, 100)] as [(Double?, Double)] { XCTAssertEqual(OffstageRules.within(asked), had) }
    }

    func testThePageIsTheAppsScriptAndNothingElseOfAnyones() {
        let code = "a('__TOKEN__ __NONCE__ __CODE__ $& $1')"
        let page = OffstageRules.page(code: code, token: "tok", nonce: "non")
        XCTAssertTrue(page.contains("document.currentScript.remove();\(code)\n})(\"tok\", "))
        let rest = page.replacingOccurrences(of: code, with: "")
        XCTAssertFalse(rest.contains("__"))
        XCTAssertEqual(rest.components(separatedBy: "tok\"").count - 1, 2)
        XCTAssertTrue(rest.contains("default-src 'none'; script-src 'nonce-non'") && rest.contains("<script nonce=\"non\">"))
        for word in ["connect-src", "frame-src", "http:", "https:", "blob:", "unsafe-eval", "Capacitor"] { XCTAssertFalse(rest.contains(word), word) }
        XCTAssertEqual(OffstageRules.secret().count, 32)
        XCTAssertNotEqual(OffstageRules.secret(), OffstageRules.secret())
    }

    func testItGoesToItsOnePageOnceAndLoadsWhatItHasInHand() throws {
        XCTAssertTrue(OffstageShut.lets("about:blank", mainFrame: true, before: false))
        XCTAssertFalse(OffstageShut.lets("about:blank", mainFrame: true, before: true))
        XCTAssertFalse(OffstageShut.lets("about:blank", mainFrame: false, before: false))
        for url in ["https://example.com/", "data:text/html,x", "about:srcdoc", "file:///etc/hosts", "", nil] { XCTAssertFalse(OffstageShut.lets(url, mainFrame: true, before: false), url ?? "nil") }
        XCTAssertTrue(OffstageShut.noCalls.contains("if (/RTC|WebTransport/.test(name)) delete window[name];"))
        let rules = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(OffstageShut.rules.utf8)) as? [[String: [String: Any]]])
        XCTAssertEqual(rules.map { $0["trigger"]?["url-filter"] as? String }, [".*", "^data:", "^about:blank$"])
        XCTAssertEqual(rules.map { $0["action"]?["type"] as? String }, ["block", "ignore-previous-rules", "ignore-previous-rules"])
    }
}
