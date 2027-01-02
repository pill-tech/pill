import Foundation
@testable import PillCore
import XCTest
#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif

#if canImport(Darwin)
import Darwin
#endif

private let state = "Zt3-xY_9.abcDEF0123456789~stateSTATEstate123"
private let path = "/oauth/callback"
private let good = "\(path)?code=a%2Fb&state=\(state)&scope=x+y"
private let goodQuery = String(good.dropFirst(path.count + 1))

private func ask(host: String = "127.0.0.1", port: UInt16 = 0, state: String = state, ttl: TimeInterval? = nil) -> OauthCaptureAsk {
    guard case .success(var ask) = OauthCaptureAsk.check(host: host, port: Double(port), path: path, state: state, ttlMs: nil) else {
        fatalError("a sound request")
    }
    if let ttl { ask.ttl = ttl }
    return ask
}

private func status(_ response: String) -> Int {
    Int(response.split(separator: " ").dropFirst().first ?? "") ?? 0
}

/// `response` is a refusal as its status has it: Pill's own page, titled, its address scrubbed, or a bare status; nothing
/// of what was sent is said back.
private func assertRefusal(_ response: String, file: StaticString = #filePath, line: UInt = #line) throws {
    let cut = try XCTUnwrap(response.range(of: "\r\n\r\n"), file: file, line: line)
    let head = response[..<cut.lowerBound].components(separatedBy: "\r\n")
    let body = String(response[cut.upperBound...])
    if status(response) == 405 {
        XCTAssertTrue(head.contains("Content-Type: text/plain; charset=utf-8") && head.contains("Allow: GET"), file: file, line: line)
        XCTAssertEqual(body, "Method Not Allowed", file: file, line: line)
    } else {
        XCTAssertTrue(head.contains("Content-Type: text/html; charset=utf-8"), file: file, line: line)
        XCTAssertFalse(response.contains("Allow:"), file: file, line: line)
        XCTAssertTrue(body.contains("<title>Sign-in failed</title>"), file: file, line: line)
        XCTAssertTrue(body.contains("<h1>Sign-in failed</h1><p>You can close this tab and try again in Pill.</p>"), file: file, line: line)
        XCTAssertTrue(body.hasSuffix(#"</main><script>try{history.replaceState(null,"",location.pathname.replace(/^\/+/,"/"))}catch(e){}</script></body></html>"#), file: file, line: line)
    }
    for header in [
        "Content-Security-Policy: default-src 'none'; script-src 'sha256-JVgBvf/txvxtn0ROWp9MAGvuA9VtP+9LSYJmGJ9Xkqk='; style-src 'sha256-+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc='; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        "Cache-Control: no-store", "Referrer-Policy: no-referrer", "X-Content-Type-Options: nosniff", "Permissions-Policy: camera=(), geolocation=(), microphone=()", "Content-Length: \(body.utf8.count)",
    ] {
        XCTAssertTrue(head.contains(header), header, file: file, line: line)
    }
    for sent in [state, "a%2Fb", "code=", "state=", "x+y", "unsafe-inline"] { XCTAssertFalse(response.contains(sent), sent, file: file, line: line) }
}

/// A connection held in memory: what the engine wrote, and how it was ended.
private final class FakeConnection: OauthCaptureConnection {
    var written = Data()
    var finished = false
    var aborted = false
    var holdsWrites = false
    var held: [() -> Void] = []

    func write(_ data: Data, completion: @escaping () -> Void) {
        written.append(data)
        if holdsWrites { held.append(completion) } else { completion() }
    }

    func finish() { finished = true }
    func abort() { aborted = true }

    var text: String { String(decoding: written, as: UTF8.self) }
}

final class OauthCaptureRulesTests: XCTestCase {
    func testWhatIsAskedIsChecked() {
        func refused(host: String? = "127.0.0.1", port: Double? = 1455, path: String? = "/a", state: String? = "s") -> String? {
            guard case .failure(let refusal) = OauthCaptureAsk.check(host: host, port: port, path: path, state: state, ttlMs: nil) else { return nil }
            return refusal.detail
        }
        XCTAssertNil(refused())
        XCTAssertNil(refused(host: "localhost", port: 0))
        for host in [nil, "", "0.0.0.0", "::", "::1", "[::1]", "192.168.1.5", "127.0.0.2", "LOCALHOST", "localhost.evil.example"] {
            XCTAssertEqual(refused(host: host), "not a loopback host", host ?? "none")
        }
        for port in [nil, -1, 65536, 1.5, .nan, .infinity] as [Double?] {
            XCTAssertEqual(refused(port: port), "not a port")
        }
        for path in [nil, "", "callback", "/a?b", "/a#b", "/a b\r\n", "/é", "/" + String(repeating: "a", count: 512)] {
            XCTAssertEqual(refused(path: path), "not a path")
        }
        for state in [nil, "", "a b", "é", String(repeating: "a", count: 1025)] {
            XCTAssertEqual(refused(state: state), "not a state")
        }
    }

    func testTheTimeIsBounded() throws {
        for (ms, want) in [(nil, 600), (0, 5), (-1, 5), (60_000, 60), (.infinity, 900), (.nan, 600)] as [(Double?, TimeInterval)] {
            XCTAssertEqual(try OauthCaptureAsk.check(host: "localhost", port: 0, path: "/", state: "s", ttlMs: ms).get().ttl, want)
        }
    }

    func testAStateIsReadAsAFormEncodesIt() {
        XCTAssertTrue(OauthQuery.isReturn("state=a%2B%2F%3Db&code=1", state: "a+/=b"))
        XCTAssertFalse(OauthQuery.isReturn("state=a+/=b&code=1", state: "a+/=b"), "a bare + is a space")
        XCTAssertFalse(OauthQuery.isReturn("?state=s&code=1", state: "s"), "the ? is the name's")
    }

    func testTheHostIsThisDevices() {
        XCTAssertTrue(OauthHTTP.isOwnHost("localhost", port: 80))
        XCTAssertTrue(OauthHTTP.isOwnHost("[::1]:80", port: 80))
        XCTAssertTrue(OauthHTTP.isOwnHost("LOCALHOST:5000", port: 5000))
        for host in ["localhost", "localhost:5001", "evil.example:5000", "localhost.evil.example:5000", "127.0.0.1:05000", ""] {
            XCTAssertFalse(OauthHTTP.isOwnHost(host, port: 5000), host)
        }
    }

    func testThePageIsSelfContainedAndNeverKept() throws {
        let page = String(decoding: OauthHTTP.completionPage(goodQuery), as: UTF8.self)
        let cut = try XCTUnwrap(page.range(of: "\r\n\r\n"))
        let head = page[..<cut.lowerBound].components(separatedBy: "\r\n")
        let body = String(page[cut.upperBound...])
        XCTAssertEqual(head.first, "HTTP/1.1 200 OK")
        for header in [
            "Content-Type: text/html; charset=utf-8",
            "Cache-Control: no-store",
            "Referrer-Policy: no-referrer",
            "X-Content-Type-Options: nosniff",
            "Permissions-Policy: camera=(), geolocation=(), microphone=()",
            "Connection: close",
            "Content-Length: \(body.utf8.count)",
            "Content-Security-Policy: default-src 'none'; script-src 'sha256-JVgBvf/txvxtn0ROWp9MAGvuA9VtP+9LSYJmGJ9Xkqk='; style-src 'sha256-+LmHPUNLcucfvEDrfTU8TpKRchI57qP2Zxh+abRISvc='; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ] {
            XCTAssertTrue(head.contains(header), header)
        }
        for loads in ["http", "src=", "href", "url(", "@import", state] {
            XCTAssertFalse(body.contains(loads), loads)
        }
        XCTAssertFalse(page.contains("unsafe-inline"))
        XCTAssertFalse(body.contains("style=") || body.contains("onload"))
        XCTAssertEqual(try pinned("style", in: body), OauthHTTP.pageStyleSha256)
        XCTAssertEqual(try pinned("script", in: body), OauthHTTP.scrubUrlScriptSha256)
        XCTAssertTrue(body.hasSuffix(#"</main><script>try{history.replaceState(null,"",location.pathname.replace(/^\/+/,"/"))}catch(e){}</script></body></html>"#))
    }

    /// The SHA-256 of what the page's one `tag` holds, in base64, as the policy pins it: a browser drops any that differs.
    private func pinned(_ tag: String, in body: String) throws -> String {
        let parts = body.components(separatedBy: "<\(tag)>")
        XCTAssertEqual(parts.count, 2, "one \(tag), and no attribute on it")
        XCTAssertEqual(body.components(separatedBy: "<\(tag)").count, 2, tag)
        let held = try XCTUnwrap(parts.last?.components(separatedBy: "</\(tag)>").first)
        return Data(SHA256.hash(data: Data(held.utf8))).base64EncodedString()
    }

    /// What a browser may be left on with a code in its address is a page of its own, which takes it off; a request that
    /// is no `GET` gets a bare status.
    func testARefusalIsTheFailedPageOrABareStatus() throws {
        for code in [400, 404, 414, 431] {
            let page = String(decoding: OauthHTTP.refusal(code), as: UTF8.self)
            XCTAssertEqual(status(page), code)
            try assertRefusal(page)
            let body = String(page[try XCTUnwrap(page.range(of: "\r\n\r\n")).upperBound...])
            XCTAssertEqual(try pinned("style", in: body), OauthHTTP.pageStyleSha256)
            XCTAssertEqual(try pinned("script", in: body), OauthHTTP.scrubUrlScriptSha256)
        }
        try assertRefusal(String(decoding: OauthHTTP.refusal(405), as: UTF8.self))
        // A return that failed reads the same.
        let failed = String(decoding: OauthHTTP.completionPage("error=x"), as: UTF8.self).components(separatedBy: "\r\n\r\n").last
        XCTAssertEqual(String(decoding: OauthHTTP.refusal(400), as: UTF8.self).components(separatedBy: "\r\n\r\n").last, failed)
    }

    func testTheThreeTitles() {
        func title(_ query: String) -> String {
            let page = String(decoding: OauthHTTP.completionPage(query), as: UTF8.self)
            XCTAssertFalse(page.contains("access_denied") || page.contains("<b>"), "nothing sent is said back")
            return ["Sign-in received", "Sign-in cancelled", "Sign-in failed"].filter { page.contains("<h1>\($0)</h1>") && page.contains("<title>\($0)</title>") }.joined()
        }
        for query in [goodQuery, "code=1&error="] { XCTAssertEqual(title(query), "Sign-in received", query) }
        for query in ["error=access_denied&state=<b>x</b>", "code=1&error=access_denied"] { XCTAssertEqual(title(query), "Sign-in cancelled", query) }
        for query in ["error=x&code=", "error=x&code=1", "code=1&error=x", "code=", ""] { XCTAssertEqual(title(query), "Sign-in failed", query) }
    }

    func testOnlyAProvidersHttpsPageIsOpened() throws {
        let url = try XCTUnwrap(OauthLink.authorizeURL("https://auth.example.com/authorize?client_id=x&state=a%2Bb"))
        XCTAssertEqual(OauthLink.state(of: url), "a+b")
        for text in ["http://auth.example.com/", "javascript:alert(1)", "file:///etc/passwd", "pill://oauth-callback", "https://", "https://u:p@auth.example.com/", "https://auth.example.com/ x", ""] {
            XCTAssertNil(OauthLink.authorizeURL(text), text)
        }
        for query in ["", "?state=", "?state=a&state=b", "?x=1"] {
            XCTAssertNil(OauthLink.state(of: try XCTUnwrap(OauthLink.authorizeURL("https://auth.example.com/\(query)"))), query)
        }
    }

    func testALinkBackIsThatSignInsAlone() {
        XCTAssertEqual(OauthLink.returned("pill://oauth-callback?code=1&state=s", state: "s"), "code=1&state=s")
        XCTAssertEqual(OauthLink.returned("PILL://oauth-callback/?error=access_denied&state=s#_=_", state: "s"), "error=access_denied&state=s")
        for link in ["pill://oauth-callback?code=1&state=t", "pill://oauth-callback?code=1", "pill://oauth-callback?state=s", "pill://oauth-callback?code=1&state=s&state=s",
                     "pill://oauth-callback", "pill://oauth-done?code=1&state=s", "pill://oauth-callback.evil?code=1&state=s", "https://oauth-callback?code=1&state=s"] {
            XCTAssertNil(OauthLink.returned(link, state: "s"), link)
        }
        for link in ["pill://oauth-done", "pill://oauth-done/", "Pill://OAuth-Callback?code=1"] { XCTAssertTrue(OauthLink.isReturn(link), link) }
        for link in ["pill://inbox", "pill://oauth", "pill://oauth-done2", "pill://thread/oauth-done", "pill://oauth-callbac\u{212A}"] { XCTAssertFalse(OauthLink.isReturn(link), link) }
    }

    func testTheAppsOwnPageIsAReturnAtItsExactAddress() {
        let page = OauthLink.appCallback
        XCTAssertEqual(page, "https://app.pill.link/oauth/callback")
        // As it came: nothing decoded, `iss` with it.
        let query = "code=a%2Fb&state=s&iss=https%3A%2F%2Fauth.example.com"
        XCTAssertEqual(OauthLink.returned("\(page)?\(query)", state: "s"), query)
        XCTAssertEqual(OauthLink.returned("HTTPS://App.Pill.Link/oauth/callback?error=access_denied&state=s#_=_", state: "s"), "error=access_denied&state=s")
        for link in ["\(page)?code=1&state=t", "\(page)?code=1", "\(page)?code=1&state=s&state=s", page, "\(page)/?code=1&state=s", "https://app.pill.link/OAuth/callback?code=1&state=s",
                     "https://app.pill.link:8443/oauth/callback?code=1&state=s", "https://u@app.pill.link/oauth/callback?code=1&state=s", "http://app.pill.link/oauth/callback?code=1&state=s",
                     "https://app.pill.link.evil.example/oauth/callback?code=1&state=s", "https://pill.link/oauth/callback?code=1&state=s", "https://app.pill.link/x/oauth/callback?code=1&state=s"] {
            XCTAssertNil(OauthLink.returned(link, state: "s"), link)
        }
        // That very address alone is a return, never the page's link: no other host, port or path.
        for link in [page, "\(page)?code=1&state=s", "\(page)#x", "HTTPS://APP.PILL.LINK/oauth/callback?code=1"] { XCTAssertTrue(OauthLink.isReturn(link), link) }
        for link in ["https://pill.link/pair/x", "https://app.pill.link/threads/1", "https://app.pill.link/oauth", "\(page)/?code=1", "https://app.pill.link:8443/oauth/callback?code=1",
                     "https://app.pill.link.evil.example/oauth/callback?code=1", "https://app.pill.link/x/oauth/callback?code=1", "https://app.pill.link/OAUTH/CALLBACK?code=1",
                     "http://app.pill.link/oauth/callback?code=1"] { XCTAssertFalse(OauthLink.isReturn(link), link) }
        // One begun in the browser goes back there whole; a scheme's never does.
        XCTAssertEqual(OauthLink.browsers("\(page)?\(query)"), "\(page)?\(query)")
        for link in [page, "\(page)?", "\(page)/?code=1", "pill://oauth-callback?code=1&state=s", "https://evil.example/oauth/callback?code=1"] { XCTAssertNil(OauthLink.browsers(link), link) }
    }

    func testAPageIOSNeverShowedIsNoCancel() {
        let domain = "com.apple.AuthenticationServices.WebAuthenticationSession"
        let isClosed = { (domain: String, code: Int, info: [String: Any]) in
            OauthLink.isClosed(NSError(domain: domain, code: code, userInfo: info), domain: "com.apple.AuthenticationServices.WebAuthenticationSession", cancelled: 1)
        }
        // The person closed it: the code alone.
        XCTAssertTrue(isClosed(domain, 1, [:]))
        XCTAssertTrue(isClosed(domain, 1, [NSLocalizedFailureReasonErrorKey: ""]))
        XCTAssertTrue(isClosed(domain, 1, [NSLocalizedDescriptionKey: "The operation couldn’t be completed."]))
        // The same code with a reason: the app is not the address's own, so the page never came up.
        XCTAssertFalse(isClosed(domain, 1, [NSLocalizedFailureReasonErrorKey: "Application with identifier dev.pill.app is not associated with domain app.pill.link."]))
        // Any other end is a failure too.
        XCTAssertFalse(isClosed(domain, 2, [:]))
        XCTAssertFalse(isClosed("NSURLErrorDomain", 1, [:]))
        XCTAssertFalse(OauthLink.isClosed(nil, domain: domain, cancelled: 1))
    }
}

final class OauthCaptureEngineTests: XCTestCase {
    private let queue = DispatchQueue(label: "test.oauth-capture")
    private var engine: OauthCaptureEngine!
    private var taken = 0
    private var answered: [String] = []

    override func setUp() {
        make()
    }

    private func make(headTimeout: TimeInterval = 10) {
        taken = 0
        answered = []
        engine = OauthCaptureEngine(ask: ask(), port: 5000, queue: queue, headTimeout: headTimeout)
        engine.onTaken = { [unowned self] in taken += 1 }
        engine.onAnswered = { [unowned self] in answered.append($0) }
    }

    private func send(_ raw: Data) -> FakeConnection {
        let io = FakeConnection()
        queue.sync {
            let id = engine.accept(io)!
            engine.received(id, raw)
        }
        return io
    }

    private func send(_ raw: String) -> FakeConnection { send(Data(raw.utf8)) }
    private func get(_ target: String) -> FakeConnection { send("GET \(target) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\nAccept: text/html\r\n\r\n") }

    func testAReturnIsCaughtOnce() {
        let first = get(good)
        XCTAssertEqual(status(first.text), 200)
        XCTAssertTrue(first.text.contains("<h1>Sign-in received</h1>") && first.finished)
        XCTAssertEqual(taken, 1)
        XCTAssertEqual(answered, [goodQuery], "as the browser sent it")
        XCTAssertEqual(status(get(good).text), 400, "single use")
        XCTAssertEqual(taken, 1)
        XCTAssertEqual(answered.count, 1)
    }

    func testAWrongStateIsRefusedAndTheRightOneStillTaken() throws {
        for query in ["", "?code=x", "?code=x&state=", "?code=x&state=\(state.dropLast())4", "?code=x&state=\(state)x", "?code=x&state=\(state.dropFirst())",
                      "?code=x&State=\(state)", "?code=x&state=\(state)&state=\(state)", "?code=x&state=wrong&state=\(state)", "?state=\(state)", "?state=\(state)&code=&error="] {
            let refused = get(path + query)
            XCTAssertEqual(status(refused.text), 400, query)
            XCTAssertTrue(refused.finished)
            try assertRefusal(refused.text)
        }
        XCTAssertEqual(taken, 0)
        XCTAssertEqual(status(get(good).text), 200)
        XCTAssertEqual(taken, 1)
    }

    func testOnlyAGetOfThePathOnThisDeviceIsAReturn() throws {
        let own = "Host: 127.0.0.1:5000\r\n"
        for (raw, want) in [
            ("POST \(good) HTTP/1.1\r\n\(own)Content-Length: 2\r\n\r\nhi", 405),
            ("HEAD \(good) HTTP/1.1\r\n\(own)\r\n", 405),
            ("GET /favicon.ico HTTP/1.1\r\n\(own)\r\n", 404),
            ("GET \(path)/?state=\(state) HTTP/1.1\r\n\(own)\r\n", 404),
            ("GET http://127.0.0.1:5000\(good) HTTP/1.1\r\n\(own)\r\n", 400),
            ("GET \(good) HTTP/1.1\r\n\r\n", 400),
            ("GET \(good) HTTP/1.1\r\nHost: evil.example:5000\r\n\r\n", 400),
            ("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n", 400),
            ("GET \(good) HTTP/1.1\r\n\(own)\(own)\r\n", 400),
            ("GET \(good) HTTP/1.1\r\nHost:\u{A0}127.0.0.1:5000\r\n\r\n", 400),
            ("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\u{2003}\r\n\r\n", 400),
            ("GET \(good)\r\n\(own)\r\n", 400),
            ("GET \(good) HTTP/1.9\r\n\(own)\r\n", 400),
            ("nonsense\r\n\r\n", 400),
        ] {
            let refused = send(raw).text
            XCTAssertEqual(status(refused), want, raw)
            try assertRefusal(refused)
        }
        XCTAssertTrue(send("POST \(good) HTTP/1.1\r\n\(own)\r\n").text.contains("\r\nAllow: GET\r\n"))
        XCTAssertEqual(taken, 0)
        XCTAssertEqual(status(send("GET \(good) HTTP/1.1\r\nhOsT: \t LOCALHOST:5000 \t\r\n\r\n").text), 200)
    }

    func testAnOversizedQueryOrHeadIsRefused() throws {
        func target(_ length: Int) -> String {
            let start = "state=\(state)&code="
            return "\(path)?\(start)\(String(repeating: "c", count: length - start.count))"
        }
        for (length, want) in [(OauthQuery.most + 1, 414), (OauthHTTP.maxHead + 1, 431)] {
            let refused = get(target(length)).text
            XCTAssertEqual(status(refused), want)
            try assertRefusal(refused)
        }
        XCTAssertEqual(status(send(Data(repeating: 0x61, count: OauthHTTP.maxHead + 1)).text), 431, "with no end in sight")
        XCTAssertEqual(taken, 0)
        XCTAssertEqual(status(get(target(OauthQuery.most)).text), 200)
        XCTAssertEqual(answered.first?.count, OauthQuery.most)
    }

    func testACookieOfAnyBytesDoesNotSpoilTheReturn() {
        func with(_ header: [UInt8]) -> Data {
            Data("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n".utf8) + Data(header) + Data("\r\n\r\n".utf8)
        }
        XCTAssertEqual(status(send(with(Array("HOST: ".utf8) + [0xFF])).text), 400, "a second Host, whatever it holds")
        XCTAssertEqual(status(send(with(Array("Cookie: other=".utf8) + [0xFF, 0xFE])).text), 200)
    }

    func testAHeadArrivesInPieces() {
        let io = FakeConnection()
        queue.sync {
            let id = engine.accept(io)!
            for byte in Data("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".utf8) { engine.received(id, Data([byte])) }
        }
        XCTAssertEqual(status(io.text), 200)
        XCTAssertEqual(answered, [goodQuery])
    }

    func testToldOnlyOnceTheBrowserHasItsPage() {
        let io = FakeConnection()
        io.holdsWrites = true
        queue.sync {
            let id = engine.accept(io)!
            engine.received(id, Data("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".utf8))
        }
        XCTAssertEqual(taken, 1, "listens no more at once")
        XCTAssertEqual(answered, [])
        queue.sync { io.held.forEach { $0() } }
        XCTAssertEqual(answered, [goodQuery])
        Thread.sleep(forTimeInterval: OauthCaptureEngine.answerTimeout + 0.3)
        queue.sync {}
        XCTAssertEqual(answered.count, 1, "and only once")
    }

    func testABrowserThatNeverReadsItsPageStillReturned() {
        let io = FakeConnection()
        io.holdsWrites = true
        queue.sync {
            let id = engine.accept(io)!
            engine.received(id, Data("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".utf8))
        }
        Thread.sleep(forTimeInterval: OauthCaptureEngine.answerTimeout + 0.3)
        queue.sync {}
        XCTAssertEqual(answered, [goodQuery])
    }

    func testOnceStoppedAReturnIsRefused() {
        let io = FakeConnection()
        let id = queue.sync { engine.accept(io)! }
        queue.sync {
            engine.stop()
            engine.received(id, Data("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".utf8))
        }
        XCTAssertEqual(status(io.text), 400, "never told it was received")
        XCTAssertEqual(taken, 0)
        XCTAssertEqual(answered, [])
    }

    /// The page that asked goes while its return is being taken: not answered as received, and nobody told.
    func testAReturnIsNeverReceivedWithNoPageToTell() throws {
        var isThere = true
        engine.hasPage = { isThere }
        engine.onTaken = { isThere = false }
        let refused = get(good)
        XCTAssertEqual(status(refused.text), 400)
        XCTAssertTrue(refused.finished)
        try assertRefusal(refused.text)
        Thread.sleep(forTimeInterval: OauthCaptureEngine.answerTimeout + 0.3)
        queue.sync {}
        XCTAssertEqual(answered, [])
    }

    /// It goes once the browser is being answered: too late for the browser, but a page loaded since is not told.
    func testAPageThatLeftDuringTheAnswerIsNotTold() {
        var isThere = true
        engine.hasPage = { isThere }
        let io = FakeConnection()
        io.holdsWrites = true
        queue.sync {
            let id = engine.accept(io)!
            engine.received(id, Data("GET \(good) HTTP/1.1\r\nHost: 127.0.0.1:5000\r\n\r\n".utf8))
            isThere = false
            io.held.forEach { $0() }
        }
        XCTAssertEqual(status(io.text), 200)
        XCTAssertEqual(answered, [])
    }

    func testSilentConnectionsAreCutAndCapped() {
        make(headTimeout: 0.1)
        let spare = (0..<OauthCaptureEngine.maxConnections).map { _ in FakeConnection() }
        queue.sync {
            for io in spare { XCTAssertNotNil(engine.accept(io)) }
            XCTAssertNil(engine.accept(FakeConnection()))
        }
        Thread.sleep(forTimeInterval: 0.4)
        queue.sync {}
        XCTAssertTrue(spare.allSatisfy(\.aborted))
        XCTAssertEqual(status(get(good).text), 200)
    }
}

#if canImport(Network)
/// The real listener on 127.0.0.1, with a blocking socket client (Apple platforms only).
final class OauthCaptureSocketTests: XCTestCase {
    private var capture: OauthCapture!
    private let lock = NSLock()
    private var told: [OauthCapture.Event] = []

    override func setUp() {
        told = []
        capture = OauthCapture { [weak self] event in
            guard let self else { return }
            self.lock.lock()
            self.told.append(event)
            self.lock.unlock()
        }
    }

    override func tearDown() {
        capture.pageLeft()
    }

    private var events: [OauthCapture.Event] {
        lock.lock()
        defer { lock.unlock() }
        return told
    }

    private func start(_ ask: OauthCaptureAsk) throws -> OauthCapture.Started {
        let done = expectation(description: "started")
        var started: OauthCapture.Started?
        capture.start(ask) {
            started = $0
            done.fulfill()
        }
        wait(for: [done], timeout: 5)
        return try XCTUnwrap(started)
    }

    private func listening(_ ask: OauthCaptureAsk) throws -> (id: String, port: UInt16) {
        guard case .listening(let id, let port) = try start(ask) else {
            XCTFail("not listening")
            throw CancellationError()
        }
        XCTAssertNotEqual(port, 0)
        return (id, port)
    }

    private func end(_ id: String) -> Bool {
        let done = expectation(description: "ended")
        var ended = false
        capture.end(id) {
            ended = $0
            done.fulfill()
        }
        wait(for: [done], timeout: 5)
        return ended
    }

    private func eventually(_ what: String, _ holds: () -> Bool) {
        let until = Date().addingTimeInterval(5)
        while !holds(), Date() < until { Thread.sleep(forTimeInterval: 0.02) }
        XCTAssertTrue(holds(), what)
    }

    private func address(_ port: UInt16, _ ip: String) -> sockaddr_in {
        var address = sockaddr_in()
        address.sin_len = UInt8(MemoryLayout<sockaddr_in>.size)
        address.sin_family = sa_family_t(AF_INET)
        address.sin_port = port.bigEndian
        address.sin_addr.s_addr = inet_addr(ip)
        return address
    }

    private func withAddress(_ port: UInt16, _ ip: String, _ call: (UnsafePointer<sockaddr>, socklen_t) -> Int32) -> Int32 {
        var address = address(port, ip)
        return withUnsafePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { call($0, socklen_t(MemoryLayout<sockaddr_in>.size)) }
        }
    }

    /// A connected socket, or nil when nobody listens.
    private func dial(_ port: UInt16, _ ip: String = "127.0.0.1") -> Int32? {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        var timeout = timeval(tv_sec: 3, tv_usec: 0)
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &timeout, socklen_t(MemoryLayout<timeval>.size))
        // A write to a closed one fails, rather than ending the test run.
        var noSignal: Int32 = 1
        setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &noSignal, socklen_t(MemoryLayout<Int32>.size))
        guard withAddress(port, ip, { connect(fd, $0, $1) }) == 0 else {
            close(fd)
            return nil
        }
        return fd
    }

    private func exchange(_ port: UInt16, _ raw: String) -> String {
        guard let fd = dial(port) else { return "" }
        defer { close(fd) }
        let bytes = Array(raw.utf8)
        _ = send(fd, bytes, bytes.count, 0)
        var out = Data()
        var buffer = [UInt8](repeating: 0, count: 65536)
        while true {
            let n = recv(fd, &buffer, buffer.count, 0)
            if n <= 0 { break }
            out.append(contentsOf: buffer[0..<n])
        }
        return String(decoding: out, as: UTF8.self)
    }

    private func get(_ port: UInt16, _ target: String) -> String {
        exchange(port, "GET \(target) HTTP/1.1\r\nHost: 127.0.0.1:\(port)\r\n\r\n")
    }

    private func isClosed(_ port: UInt16) -> Bool {
        guard let fd = dial(port) else { return true }
        close(fd)
        return false
    }

    /// Another program's listener, on 127.0.0.1 or on every address.
    private func holdPort(_ ip: String) throws -> (fd: Int32, port: UInt16) {
        let fd = socket(AF_INET, SOCK_STREAM, 0)
        XCTAssertEqual(withAddress(0, ip) { Darwin.bind(fd, $0, $1) }, 0)
        XCTAssertEqual(listen(fd, 4), 0)
        var address = sockaddr_in()
        var length = socklen_t(MemoryLayout<sockaddr_in>.size)
        _ = withUnsafeMutablePointer(to: &address) {
            $0.withMemoryRebound(to: sockaddr.self, capacity: 1) { getsockname(fd, $0, &length) }
        }
        return (fd, UInt16(bigEndian: address.sin_port))
    }

    func testAReturnIsCaughtOnceAndThePortLetGo() throws {
        let (id, port) = try listening(ask())
        XCTAssertEqual(status(get(port, "\(path)?code=x&state=wrong")), 400)
        XCTAssertEqual(status(exchange(port, "POST \(good) HTTP/1.1\r\nHost: 127.0.0.1:\(port)\r\nContent-Length: 2\r\n\r\nhi")), 405)
        XCTAssertEqual(events.count, 0, "it still listens")
        let page = get(port, good)
        XCTAssertEqual(status(page), 200)
        XCTAssertTrue(page.contains("<h1>Sign-in received</h1>") && page.hasSuffix("</html>"), "the whole page")
        eventually("told") { self.events.count == 1 }
        let event = try XCTUnwrap(events.first)
        XCTAssertEqual(event.id, id)
        XCTAssertEqual(event.kind, .caught)
        XCTAssertEqual(event.query, goodQuery)
        eventually("the port is let go") { self.isClosed(port) }
        XCTAssertFalse(end(id), "nothing left to cancel")
        XCTAssertEqual(events.count, 1)
    }

    /// The same fixed port, right after a return on it.
    func testAFixedPortIsFreeForTheNextSignIn() throws {
        let port = try listening(ask()).port
        XCTAssertEqual(status(get(port, good)), 200)
        for _ in 0..<3 {
            XCTAssertEqual(try listening(ask(host: "localhost", port: port)).port, port)
            XCTAssertEqual(status(get(port, good)), 200)
        }
        eventually("each told") { self.events.count == 4 }
    }

    func testItListensOnLoopbackAlone() throws {
        let port = try listening(ask()).port
        var list: UnsafeMutablePointer<ifaddrs>?
        XCTAssertEqual(getifaddrs(&list), 0)
        defer { freeifaddrs(list) }
        var next = list
        while let entry = next {
            next = entry.pointee.ifa_next
            guard let sa = entry.pointee.ifa_addr, sa.pointee.sa_family == UInt8(AF_INET), entry.pointee.ifa_flags & UInt32(IFF_LOOPBACK) == 0 else { continue }
            var name = [CChar](repeating: 0, count: Int(NI_MAXHOST))
            getnameinfo(sa, socklen_t(sa.pointee.sa_len), &name, socklen_t(name.count), nil, 0, NI_NUMERICHOST)
            let ip = String(cString: name)
            if let fd = dial(port, ip) {
                close(fd)
                XCTFail("listens on \(ip)")
            }
        }
    }

    func testAPortAnotherProgramHoldsIsSaidAtOnce() throws {
        for ip in ["127.0.0.1", "0.0.0.0"] {
            let other = try holdPort(ip)
            defer { close(other.fd) }
            XCTAssertEqual(try start(ask(port: other.port)), .portInUse, ip)
        }
        XCTAssertEqual(events.count, 0)
    }

    func testACancelFreesThePort() throws {
        let (id, port) = try listening(ask())
        XCTAssertFalse(end("not-an-id"))
        XCTAssertTrue(end(id))
        XCTAssertFalse(end(id))
        XCTAssertEqual(events.map(\.kind), [.cancelled])
        XCTAssertTrue(isClosed(port))
    }

    func testItEndsWhenItsTimeRunsOut() throws {
        let port = try listening(ask(ttl: 0.2)).port
        eventually("timed out") { self.events.map(\.kind) == [.timeout] }
        XCTAssertTrue(isClosed(port))
    }

    func testANewerSignInEndsTheOneBefore() throws {
        let old = try listening(ask())
        let new = try listening(ask(port: old.port, state: "another"))
        XCTAssertEqual(events.map(\.id), [old.id])
        XCTAssertEqual(events.map(\.kind), [.cancelled])
        XCTAssertEqual(status(get(new.port, good)), 400, "the old state is nobody's now")
        XCTAssertEqual(status(get(new.port, "\(path)?code=1&state=another")), 200)
        eventually("the new one told") { self.events.last?.id == new.id }
    }

    /// Every start answers, though each is replaced by the next before it is bound.
    func testStartsAtOnceAllAnswer() throws {
        let done = expectation(description: "answered")
        done.expectedFulfillmentCount = 5
        var listens = 0
        for _ in 0..<5 {
            capture.start(ask()) {
                if case .listening = $0 { listens += 1 }
                done.fulfill()
            }
        }
        wait(for: [done], timeout: 10)
        XCTAssertEqual(listens, 1)
    }

    func testAPageThatLeftIsNotTold() throws {
        let port = try listening(ask()).port
        capture.pageLeft()
        eventually("closed") { self.isClosed(port) }
        XCTAssertEqual(try listening(ask(port: port)).port, port, "nor is its port kept from the next page")
        XCTAssertEqual(events.count, 0)
    }

    /// Back from an authenticator app after iOS suspended Pill: the same port again, for the same sign-in.
    func testItListensAgainAfterASuspension() throws {
        let (id, port) = try listening(ask())
        for _ in 0..<3 {
            capture.enteredBackground()
            capture.backgroundTimeEnded()
            capture.enteringForeground()
        }
        eventually("listens again") { status(self.get(port, "\(path)?state=wrong")) == 400 }
        XCTAssertEqual(events.count, 0)
        XCTAssertEqual(status(get(port, good)), 200)
        eventually("told") { self.events.map(\.id) == [id] && self.events.map(\.kind) == [.caught] }
    }
}
#endif
