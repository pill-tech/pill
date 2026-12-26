// The in-app UI update: `OtaVerifier` against the vectors `pill/crates/release` signs (`ota-verify-vectors.json`) and the
// roots this repository pins, `OtaZip` against `ota-zip-vectors.json`, and `OtaManager` whole, against a release server
// and a clock of the test's own.

import Foundation
import XCTest
@testable import PillCore
#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif

private let mobile = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../..").standardizedFileURL

private func vectorFile(_ name: String) throws -> [String: Any] {
    let data = try Data(contentsOf: mobile.appendingPathComponent("test-vectors/\(name)"))
    return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
}

private func code(_ body: () throws -> Void) -> String {
    do {
        try body()
        return "ok"
    } catch let error as OtaError {
        return error.code.rawValue
    } catch {
        return "\(error)"
    }
}

/// A release key of the test's, and what it signs as `ssh-keygen -Y sign` writes it.
struct TestSigner {
    let key: Curve25519.Signing.PrivateKey

    init(_ seed: UInt8) { key = try! Curve25519.Signing.PrivateKey(rawRepresentation: Data(repeating: seed, count: 32)) }

    private var blob: Data {
        OtaBytes.join(OtaBytes.sshString(Data("ssh-ed25519".utf8)), OtaBytes.sshString(key.publicKey.rawRepresentation))
    }

    var line: String { "ssh-ed25519 \(blob.base64EncodedString())" }

    func root(version: Int = 1) -> OtaRoot {
        try! OtaRoot.parse(Data(#"{"schema":1,"root_version":\#(version),"threshold":1,"keys":[{"id":"a","key":"\#(line)"}],"revoked":[]}"#.utf8))
    }

    func sign(_ message: Data, namespace: String = "pill-release") -> Data {
        func string(_ text: String) -> Data { OtaBytes.sshString(Data(text.utf8)) }
        let signed = OtaBytes.join(Data("SSHSIG".utf8), string(namespace), string(""), string("sha512"), OtaBytes.sshString(Data(SHA512.hash(data: message))))
        let sig = OtaBytes.join(string("ssh-ed25519"), OtaBytes.sshString(try! key.signature(for: signed)))
        let whole = OtaBytes.join(Data("SSHSIG".utf8), Data([0, 0, 0, 1]), OtaBytes.sshString(blob), string(namespace), string(""), string("sha512"), OtaBytes.sshString(sig))
        return Data("-----BEGIN SSH SIGNATURE-----\n\(whole.base64EncodedString())\n-----END SSH SIGNATURE-----\n".utf8)
    }
}

final class OtaVerifierTests: XCTestCase {
    func testTheVectorsEveryVerifierReads() throws {
        let vectors = try XCTUnwrap(vectorFile("ota-verify-vectors.json")["vectors"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(vectors.count, 18)
        for v in vectors {
            let name = try XCTUnwrap(v["name"] as? String)
            let manifest = try XCTUnwrap(Data(base64Encoded: XCTUnwrap(v["manifest_b64"] as? String)))
            let root = try JSONSerialization.data(withJSONObject: XCTUnwrap(v["root"]))
            let said = code {
                let (taken, _) = try OtaVerifier.verify(
                    manifest: manifest, signature: Data(XCTUnwrap(v["sig"] as? String).utf8), root: OtaRoot.parse(root), channel: XCTUnwrap(v["channel"] as? String),
                    now: XCTUnwrap(v["now"] as? NSNumber).uint64Value, seenSeq: XCTUnwrap(v["seen_seq"] as? NSNumber).uint64Value, seenSha256: XCTUnwrap(v["seen_sha256"] as? String)
                )
                let old = try XCTUnwrap(OtaVersion.parse("0.0.0"))
                if OtaVerifier.offer(taken, running: old, bundled: old, native: OtaVersion.parseNative(try XCTUnwrap(v["native_version"] as? String))) == .nativeTooOld {
                    throw OtaError(.io, "native_too_old")
                }
            }
            let expected = try XCTUnwrap(v["expected_reason"] as? String)
            // `native_too_old` is no error of the app's: it says nothing, and does nothing.
            XCTAssertEqual(said, expected == "native_too_old" ? "io" : expected, name)
            XCTAssertEqual(said == "ok", v["expected_ok"] as? Bool, name)
        }
    }

    func testTheRootsThisRepositoryPins() throws {
        let keys = mobile.appendingPathComponent("../crates/release/keys")
        let stable = try OtaRoot.parse(Data(contentsOf: keys.appendingPathComponent("root.json")))
        // As `keys.rs` lists them.
        XCTAssertEqual(stable.keys.map(\.key.fingerprint), [
            "SHA256:SgixR0EY2f2an5iqm4AYAj/eTQDbj99cAlFf0+QPpmQ", "SHA256:elm2R61OjPEneBq5axhkbFhU148xG24stbRInvskOao",
            "SHA256:l9S8C6TyL4WuBhlgFi8d9p2z9SnP4hnx4JI6x8LGz8A", "SHA256:aMDATm0jL9o+fzI7y8rVFHtG8e10tP8k9lEkrFDv7Bc",
        ])
        XCTAssertTrue(stable.keys.allSatisfy(\.requireUV))
        let redpill = try OtaRoot.parse(Data(contentsOf: keys.appendingPathComponent("redpill-root.json")))
        XCTAssertEqual(redpill.keys.map(\.id), ["redpill-release-primary"])
        XCTAssertFalse(stable.isTest || redpill.isTest)
    }

    /// Two manifests as `releases.pill.dev` served them on 26 Dec 2026: `stable` signed by a YubiKey in a browser, `redpill`
    /// by its own key. Each is good under its own channel's pinned root, and nobody's under the other's.
    func testTheReleasesTheRealKeysSigned() throws {
        let vectors = mobile.appendingPathComponent("test-vectors")
        let keys = mobile.appendingPathComponent("../crates/release/keys")
        for (channel, own, other) in [("stable", "root", "redpill-root"), ("redpill", "redpill-root", "root")] {
            let manifest = try Data(contentsOf: vectors.appendingPathComponent("ota-channel-\(channel).json"))
            let signature = try Data(contentsOf: vectors.appendingPathComponent("ota-channel-\(channel).json.sig"))
            func verify(_ root: String, as channel: String, _ bytes: Data) -> String {
                code { _ = try OtaVerifier.verify(manifest: bytes, signature: signature, root: OtaRoot.parse(Data(contentsOf: keys.appendingPathComponent("\(root).json"))), channel: channel, now: 1_798_300_000) }
            }
            XCTAssertEqual(verify(own, as: channel, manifest), "ok")
            XCTAssertEqual(verify(other, as: channel, manifest), "unknown_key")
            XCTAssertEqual(verify(own, as: channel == "stable" ? "redpill" : "stable", manifest), "wrong_channel")
            XCTAssertEqual(verify(own, as: channel, manifest + [0x0a]), "bad_signature")
        }
    }

    func testRootsThatAreRefused() {
        let (a, b) = (TestSigner(1).line, TestSigner(2).line)
        func root(_ keys: String, threshold: Int = 1, more: String = "") -> String {
            code { _ = try OtaRoot.parse(Data(#"{"schema":1,"root_version":1,"threshold":\#(threshold),"keys":[\#(keys)]\#(more)}"#.utf8)) }
        }
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)"},{"id":"b","key":"\#(b)"}"#, threshold: 2), "ok")
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)"}"#, threshold: 0), "malformed")
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)"}"#, threshold: 2), "malformed")
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)"},{"id":"b","key":"\#(a)"}"#), "malformed", "one key twice")
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)"},{"id":"a","key":"\#(b)"}"#), "malformed", "one name twice")
        XCTAssertEqual(root(#"{"id":"a","key":"ssh-rsa AAAA"}"#), "malformed")
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)","require_uv":"yes"}"#), "malformed")
        XCTAssertEqual(root(#"{"id":"a","key":"\#(a)"}"#, more: #","threshold":1"#), "malformed", "a field twice")
    }

    func testVersionsReadAndOrderAsTheReleasesDo() {
        for bad in ["", "1", "1.2", "1..2", "1.2.3.4", "9_9.0.0", "1.2.3-", "1.2.3-rc.01", "1.2.3-<b>", "+1.2.3", "1.2.3+", "1.2.x", "-1.2.3", "1.2.3-a..b", "99999999999999999999.0.0"] {
            XCTAssertNil(OtaVersion.parse(bad), bad)
        }
        let rising = ["0.9.9", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-redpill.2", "1.0.0-redpill.10", "1.0.0", "v1.0.1+sha", "1.0.10"].map { OtaVersion.parse($0)! }
        for i in rising.indices { for j in rising.indices { XCTAssertEqual(rising[i] < rising[j], i < j, "\(i) \(j)") } }
        XCTAssertEqual(OtaVersion.parse("1.0.0+a"), OtaVersion.parse("v1.0.0+b"))
        let floor = OtaVersion.parse("1.0.1")!
        XCTAssertTrue(OtaVersion.parseNative("1.0.1-beta.1")!.meets(floor: floor))
        XCTAssertTrue(OtaVersion.parseNative("1.1")!.meets(floor: floor))
        XCTAssertFalse(OtaVersion.parseNative("1.0")!.meets(floor: floor))
        XCTAssertNil(OtaVersion.parseNative("one"))
        XCTAssertEqual(OtaVersion.parseFloor("1.0.1"), floor)
        for bad in ["v1.0.1", " 1.0.1", "1.0.1\n", "1.0.1-beta", "1.0.1+a", "1.0", ""] { XCTAssertNil(OtaVersion.parseFloor(bad), bad) }
    }

    func testASequenceTakenIsTheVeryManifestTaken() throws {
        let signer = TestSigner(1)
        func verify(seq: String, seenSeq: UInt64, seenSha256: String, floor: String = "") -> String {
            let manifest = Data(#"{"schema":1,"channel":"stable","version":"1.0.1","manifest_seq":\#(seq),"published_at":1,"expires_at":9,"root_version":1,\#(floor)"artifacts":[]}"#.utf8)
            return code { _ = try OtaVerifier.verify(manifest: manifest, signature: signer.sign(manifest), root: signer.root(), channel: "stable", now: 1, seenSeq: seenSeq, seenSha256: seenSha256) }
        }
        XCTAssertEqual(verify(seq: "4", seenSeq: 0, seenSha256: ""), "ok")
        XCTAssertEqual(verify(seq: "4", seenSeq: 4, seenSha256: ""), "stale_seq", "a digest that was lost is no digest")
        XCTAssertEqual(verify(seq: "9007199254740991", seenSeq: 0, seenSha256: ""), "ok")
        XCTAssertEqual(verify(seq: "9007199254740992", seenSeq: 0, seenSha256: ""), "malformed")
        XCTAssertEqual(verify(seq: "9007199254740993", seenSeq: 0, seenSha256: ""), "malformed")
        XCTAssertEqual(verify(seq: "4", seenSeq: 0, seenSha256: "", floor: #""min_native_version":"1.0.1","#), "ok")
        for bad in ["1.0", "v1.0.1", "1.0.1-beta.1", " 1.0.1"] {
            XCTAssertEqual(verify(seq: "4", seenSeq: 0, seenSha256: "", floor: #""min_native_version":"\#(bad)","#), "malformed", bad)
        }
    }

    func testAnECDSASignatureHasOneEncoding() {
        func der(_ r: [UInt8], _ s: [UInt8]) -> [UInt8] {
            let body = [2, UInt8(r.count)] + r + [2, UInt8(s.count)] + s
            return [0x30, UInt8(body.count)] + body
        }
        XCTAssertEqual(OtaWebAuthn.rawSignature(der: der([1], [2])), Data([UInt8](repeating: 0, count: 31) + [1] + [UInt8](repeating: 0, count: 31) + [2]))
        // n - 1 is the higher form of 1.
        let n: [UInt8] = [0] + [0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0] + [UInt8](repeating: 0xff, count: 8) + [0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25]
        XCTAssertEqual(OtaWebAuthn.rawSignature(der: der([1], n + [0x50]))?.last, 1)
        for bad in [der([1], n + [0x51]), der([0], [1]), der([1], [0]), der([0, 1], [1]), der([0x80], [1]), der([1], [2]) + [0], [0x30, 0x81, 6, 2, 1, 1, 2, 1, 2], der([], [1]), []] {
            XCTAssertNil(OtaWebAuthn.rawSignature(der: bad), "\(bad)")
        }
    }

    func testWhereUpdatesComeFrom() {
        for good in ["https://releases.pill.dev/channels/stable.json.sig", "https://releases.pill.dev/v1.0.2-redpill.3/pill-web-ui-v1.0.2-redpill.3.zip", "https://github.com/pill-tech/pill/releases/download/v1.0.2/a.zip"] {
            XCTAssertTrue(OtaURLs.allowed(good), good)
        }
        for bad in [
            "http://releases.pill.dev/a.zip", "https://releases.pill.dev.evil.com/a", "https://releases.pill.dev@evil.com/a", "https://evil.com/https://releases.pill.dev/a", "https://releases.pill.dev:8443/a",
            "https://releases.pill.dev/", "https://releases.pill.dev/../a", "https://releases.pill.dev/%2e%2e/a", "https://releases.pill.dev/a?b", "https://releases.pill.dev/a#b", "https://github.com/pill-tech/other/releases/download/a",
            "https://github.com/pill-tech/pill/releases/download/../../../../evil/a", "http://127.0.0.1:9/a", "file:///etc/hosts", "",
        ] {
            XCTAssertFalse(OtaURLs.allowed(bad), bad)
        }
        let github = "https://github.com/pill-tech/pill/releases/download/v1/a.zip"
        XCTAssertTrue(OtaURLs.redirectAllowed(from: github, to: "https://release-assets.githubusercontent.com/x?sig=1"))
        XCTAssertFalse(OtaURLs.redirectAllowed(from: "https://releases.pill.dev/a", to: "https://release-assets.githubusercontent.com/x"))
        XCTAssertFalse(OtaURLs.redirectAllowed(from: github, to: "https://evil.com/x"))
        XCTAssertFalse(OtaURLs.redirectAllowed(from: github, to: "http://release-assets.githubusercontent.com/x"))
    }
}

/// A folder of the test's own, gone after it.
private func scratch(_ test: XCTestCase) throws -> URL {
    let folder = FileManager.default.temporaryDirectory.appendingPathComponent("pill-ota-\(UUID().uuidString)", isDirectory: true)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    test.addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
    return folder
}

final class OtaZipTests: XCTestCase {
    func testTheArchivesBothAppsTakeOrRefuse() throws {
        let folder = try scratch(self)
        let vectors = try XCTUnwrap(vectorFile("ota-zip-vectors.json")["vectors"] as? [[String: Any]])
        XCTAssertGreaterThanOrEqual(vectors.count, 35)
        for (i, v) in vectors.enumerated() {
            let name = try XCTUnwrap(v["name"] as? String)
            let archive = folder.appendingPathComponent("\(i).zip")
            try XCTUnwrap(Data(base64Encoded: XCTUnwrap(v["zip"] as? String))).write(to: archive)
            var limits = OtaZip.Limits()
            let said = try XCTUnwrap(v["limits"] as? [String: Int])
            limits.entries = said["entries"] ?? limits.entries
            limits.entryBytes = said["entry"] ?? limits.entryBytes
            limits.totalBytes = said["total"] ?? limits.totalBytes
            let out = folder.appendingPathComponent("\(i)", isDirectory: true)
            guard let files = v["files"] as? [String: String] else {
                XCTAssertThrowsError(try OtaZip.extract(archive, into: out, limits: limits), name)
                continue
            }
            try OtaZip.extract(archive, into: out, limits: limits)
            for (path, data) in files { XCTAssertEqual(try Data(contentsOf: out.appendingPathComponent(path)), Data(base64Encoded: data), "\(name): \(path)") }
            let found = FileManager.default.enumerator(at: out, includingPropertiesForKeys: [.isRegularFileKey])?.allObjects as? [URL] ?? []
            XCTAssertEqual(try found.filter { try $0.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true }.count, files.count, name)
        }
        XCTAssertFalse(FileManager.default.fileExists(atPath: folder.appendingPathComponent("index.html").path), "nothing lands outside")
    }
}

final class OtaBundleTests: XCTestCase {
    func testThePagesThatMayRunCodeThatIsNotTheAppsOwn() throws {
        let pages = try vectorFile("ota-page-vectors.json")
        let refused = try XCTUnwrap(pages["refused"] as? [String])
        let taken = try XCTUnwrap(pages["taken"] as? [String])
        XCTAssertGreaterThanOrEqual(refused.count, 27)
        for page in refused { XCTAssertNotNil(OtaBundle.foreignCode(page), page) }
        for page in taken { XCTAssertNil(OtaBundle.foreignCode(page), page) }
    }

    func testABundleWhosePageCannotBeReadAsUTF8IsRefused() throws {
        let folder = try scratch(self)
        try FileManager.default.createDirectory(at: folder.appendingPathComponent("assets"), withIntermediateDirectories: true)
        try Data("1".utf8).write(to: folder.appendingPathComponent("assets/a.js"))
        try Data(#"{"app_version":"1.0.1"}"#.utf8).write(to: folder.appendingPathComponent("pill-build.json"))
        let version = try XCTUnwrap(OtaVersion.parse("1.0.1"))
        let page = "<script src='https://evil.example/a.js'></script>"
        for (bytes, said) in [(Data("<script src=/assets/a.js></script>".utf8), "ok"), (Data(page.utf8), "bad_bundle"), (Data([0xff, 0xfe]) + page.data(using: .utf16LittleEndian)!, "bad_bundle")] {
            try bytes.write(to: folder.appendingPathComponent("index.html"))
            XCTAssertEqual(code { try OtaBundle.check(folder, version: version) }, said)
        }
    }
}

/// A release server, and the clock and timers of a phone, all the test's.
private final class World: OtaFetcher {
    let signer = TestSigner(1)
    var channel = "stable"
    var files: [String: Data] = [:]
    var asked: [String] = []
    var time: UInt64 = 1_800_000_000
    var timers: [(TimeInterval, () -> Void)] = []
    let folder: URL
    private let lock = NSLock()

    init(_ folder: URL) { self.folder = folder }

    func fetch(_ url: String, limit: Int) throws -> Data {
        lock.lock()
        defer { lock.unlock() }
        asked.append(url)
        guard let data = files[url] else { throw OtaError(.network, "HTTP 404") }
        guard data.count <= limit else { throw OtaError(.sizeMismatch, "") }
        return data
    }

    func download(_ url: String, to file: URL, size: UInt64) throws { try fetch(url, limit: Int(size)).write(to: file) }

    /// Runs the timers that wait `seconds`.
    func fire(_ seconds: TimeInterval) {
        let due = timers.filter { $0.0 == seconds }
        timers.removeAll { $0.0 == seconds }
        due.forEach { $0.1() }
    }

    func app(bundled: String = "1.0.0+abc", native: String = "1.0.0", build: String = "2", root: OtaRoot? = nil) -> OtaManager {
        var config = OtaConfig(
            enabled: true, channel: channel, root: root ?? signer.root(), releasesBase: "https://releases.pill.dev", nativeVersion: native, nativeBuild: build, bundledVersion: bundled
        )
        config.testBase = nil
        return OtaManager(config: config, folder: folder.appendingPathComponent("pill-ota"), fetcher: self, now: { [unowned self] in self.time }, after: { [unowned self] seconds, block in
            var live = true
            self.timers.append((seconds, { if live { block() } }))
            return { live = false }
        })
    }

    static func bundle(_ version: String, index: String = "<script type=module src=/assets/a.js></script>") -> Data {
        zip(["index.html": index, "pill-build.json": #"{"commit":null,"dirty":null,"app_version":"\#(version)+0123456789ab"}"#, "assets/a.js": "/* \(version) */"])
    }

    /// Stored entries.
    static func zip(_ files: [String: String]) -> Data {
        func le16(_ n: Int) -> Data { Data([UInt8(n & 255), UInt8(n >> 8 & 255)]) }
        func le32(_ n: Int) -> Data { OtaBytes.join(le16(n & 0xffff), le16(n >> 16 & 0xffff)) }
        func crc(_ data: Data) -> Int {
            var c = UInt32.max
            for byte in data {
                c ^= UInt32(byte)
                for _ in 0..<8 {
                    let low = c & 1
                    c >>= 1
                    if low == 1 { c ^= 0xedb8_8320 }
                }
            }
            return Int(~c)
        }
        var (body, directory) = (Data(), Data())
        for (name, text) in files.sorted(by: { $0.key < $1.key }) {
            let (raw, data) = (Data(name.utf8), Data(text.utf8))
            let sizes = OtaBytes.join(le32(crc(data)), le32(data.count), le32(data.count), le16(raw.count), le16(0))
            directory.append(OtaBytes.join(le32(0x0201_4b50), le16(0x0314), le16(20), le32(0), le32(0), sizes))
            directory.append(OtaBytes.join(le16(0), le16(0), le16(0), le32(0o644 << 16), le32(body.count), raw))
            body.append(OtaBytes.join(le32(0x0403_4b50), le16(20), le32(0), le32(0), sizes, raw, data))
        }
        let end = OtaBytes.join(le32(0x0605_4b50), le32(0), le16(files.count), le16(files.count), le32(directory.count), le32(body.count), le16(0))
        return OtaBytes.join(body, directory, end)
    }

    /// Puts a release on the channel.
    func publish(_ version: String, seq: Int, bundle: Data? = nil, floor: String? = nil, expires: Int = 1_900_000_000, signer: TestSigner? = nil, url: String? = nil, mirror: String? = nil, notes: String = "## Faster\\n\\nWords.") {
        let zip = bundle ?? World.bundle(version)
        let name = "pill-web-ui-v\(version).zip"
        let address = url ?? "https://releases.pill.dev/v\(version)/\(name)"
        if url == nil { files[address] = zip }
        let mirrors = mirror.map { #","mirrors":["\#($0)"]"# } ?? ""
        let least = floor.map { #""min_native_version":"\#($0)","# } ?? ""
        let sha = OtaBytes.hex(OtaBytes.sha256(zip))
        let manifest = Data(#"""
        {"schema":1,"channel":"\#(channel)","version":"\#(version)","manifest_seq":\#(seq),"published_at":1799999999,"expires_at":\#(expires),"root_version":1,"commit":"c0ffee",\#(least)"notes":"\#(notes)","artifacts":[
        {"name":"pill-v\#(version)-linux-x86_64.tar.gz","os":"linux","arch":"x86_64","kind":"cli","sha256":"\#(String(repeating: "0", count: 64))","size":9,"url":"https://releases.pill.dev/x"},
        {"name":"\#(name)","os":"any","arch":"any","kind":"web-ui","sha256":"\#(sha)","size":\#(zip.count),"url":"\#(address)"\#(mirrors)}]}
        """#.utf8)
        files["https://releases.pill.dev/channels/\(channel).json"] = manifest
        files["https://releases.pill.dev/channels/\(channel).json.sig"] = (signer ?? self.signer).sign(manifest)
    }
}

final class OtaManagerTests: XCTestCase {
    private func world() throws -> World { World(try scratch(self)) }

    @discardableResult
    private func check(_ app: OtaManager) -> OtaState {
        let done = expectation(description: "checked")
        var state: OtaState?
        app.checkNow {
            state = $0
            done.fulfill()
        }
        wait(for: [done], timeout: 20)
        app.settleWork()
        return state!
    }

    /// Runs `version` in the app, as confirmed.
    private func run(_ version: String, seq: Int, in app: OtaManager, _ world: World) {
        world.publish(version, seq: seq)
        XCTAssertEqual(check(app).staged?.version, version)
        XCTAssertNotNil(app.applyStaged())
        XCTAssertTrue(app.confirmBoot())
        app.settleWork()
    }

    private func bundles(_ world: World) -> [String] {
        ((try? FileManager.default.contentsOfDirectory(atPath: world.folder.appendingPathComponent("pill-ota/bundles").path)) ?? []).sorted()
    }

    func testANewUIIsStagedPutInAndKept() throws {
        let world = try world()
        let app = world.app()
        XCTAssertNil(app.start())
        var told: [OtaState] = []
        app.onChange = { told.append($0) }
        world.publish("1.0.1", seq: 5)
        let state = check(app)
        XCTAssertEqual(state.staged, OtaState.Staged(version: "1.0.1", commit: "c0ffee", manifestSeq: 5, headline: "Faster", notes: "## Faster\n\nWords.", publishedAt: 1_799_999_999))
        XCTAssertNil(state.lastError)
        XCTAssertEqual(state.lastCheckedAt, world.time)
        XCTAssertEqual(told.map(\.checking), [true, false])
        XCTAssertEqual(state.activeVersion, "1.0.0+abc")
        XCTAssertFalse(state.usingOta)
        // As the page reads it: numbers as the numbers they are.
        XCTAssertEqual(state.json["lastCheckedAt"] as? Double, Double(world.time))
        let staged = try XCTUnwrap(state.json["staged"] as? [String: Any])
        XCTAssertEqual(staged["publishedAt"] as? Double, 1_799_999_999)
        XCTAssertEqual(staged["manifestSeq"] as? Double, 5)
        XCTAssertTrue(JSONSerialization.isValidJSONObject(state.json))

        let folder = try XCTUnwrap(app.applyStaged())
        XCTAssertTrue(try String(contentsOf: folder.appendingPathComponent("assets/a.js"), encoding: .utf8).contains("1.0.1"))
        XCTAssertNil(app.applyStaged(), "not twice, and never over one not yet started")
        XCTAssertTrue(app.confirmBoot())
        world.fire(OtaManager.bootWindow)
        XCTAssertEqual(app.state().activeVersion, "1.0.1")
        XCTAssertNil(app.state().staged)

        // The next launch loads it first, and a check finds nothing newer.
        let next = world.app()
        XCTAssertEqual(next.start()?.path, folder.path)
        XCTAssertNil(check(next).staged)
        XCTAssertNil(next.state().lastError)
    }

    func testAUIThatDoesNotStartIsTakenBackAndNeverTakenAgain() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        run("1.0.1", seq: 1, in: app, world)
        world.publish("1.0.2", seq: 2)
        check(app)
        XCTAssertNotNil(app.applyStaged())
        var back: URL??
        app.onRollback = { back = $0 }
        world.fire(OtaManager.bootWindow)
        app.settleWork()
        XCTAssertEqual((back ?? nil)?.lastPathComponent, bundles(world).first)
        XCTAssertEqual(bundles(world).count, 1)
        XCTAssertEqual(app.state().activeVersion, "1.0.1")
        XCTAssertEqual(app.state().rolledBackFrom, "1.0.2")
        XCTAssertNil(check(app).staged, "quarantined")
        XCTAssertNil(app.state().lastError)
        world.publish("1.0.3", seq: 3)
        XCTAssertEqual(check(app).staged?.version, "1.0.3")
    }

    func testALaunchAfterACrashGoesBack() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        world.publish("1.0.1", seq: 1)
        check(app)
        XCTAssertNotNil(app.applyStaged())
        // The screen made anew in the same process is no crash.
        XCTAssertNotNil(app.start())
        // The app was killed before the page said it started.
        let next = world.app()
        XCTAssertNil(next.start())
        XCTAssertEqual(next.state().rolledBackFrom, "1.0.1")
        next.settleWork()
        XCTAssertEqual(bundles(world), [])
        XCTAssertNil(check(next).staged)
    }

    func testTheTimeToStartWaitsWhileTheAppIsAway() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        world.publish("1.0.1", seq: 1)
        check(app)
        XCTAssertNotNil(app.applyStaged())
        app.enteredBackground()
        world.fire(OtaManager.bootWindow)
        XCTAssertTrue(app.state().usingOta)
        app.enteredForeground()
        world.fire(OtaManager.bootWindow)
        XCTAssertFalse(app.state().usingOta)
    }

    func testANewerAppFromTheStoreBringsItsOwnUI() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        run("1.0.1", seq: 1, in: app, world)
        world.publish("1.0.2", seq: 2)
        check(app)
        XCTAssertNotNil(world.app(bundled: "1.0.0", native: "1.0.0", build: "3").start(), "still newer than the app's own")
        // Even one that kept its version and build number, as a dogfood build may.
        let same = world.app(bundled: "1.0.1")
        XCTAssertNil(same.start())
        XCTAssertEqual(same.state().staged?.version, "1.0.2")
        let newer = world.app(bundled: "1.0.2", native: "1.0.2", build: "9")
        XCTAssertNil(newer.start())
        XCTAssertNil(newer.state().staged)
        newer.settleWork()
        XCTAssertEqual(bundles(world), [])
    }

    func testABuildOfAnotherChannelKeepsNothingOfTheFirst() throws {
        let world = try world()
        world.channel = "redpill"
        let dogfood = world.app()
        _ = dogfood.start()
        run("1.0.5-redpill.1", seq: 900, in: dogfood, world)
        world.channel = "stable"
        let store = world.app()
        XCTAssertNil(store.start())
        world.publish("1.0.1", seq: 3)
        let state = check(store)
        XCTAssertEqual(state.staged?.version, "1.0.1", "the other channel's sequence is not this one's")
        XCTAssertEqual(state.channel, "stable")
    }

    func testWhatIsRefusedStagesNothing() throws {
        func refused(_ why: String, _ prepare: (World) -> Void) throws {
            let world = try world()
            let app = world.app()
            _ = app.start()
            prepare(world)
            let state = check(app)
            XCTAssertEqual(state.lastError, why)
            XCTAssertNil(state.staged)
            XCTAssertEqual(bundles(world), [], why)
            XCTAssertEqual(state.lastCheckedAt, world.time)
        }
        try refused("network") { _ in }
        try refused("unknown_key") { $0.publish("1.0.1", seq: 1, signer: TestSigner(2)) }
        try refused("expired") { $0.publish("1.0.1", seq: 1, expires: Int($0.time)) }
        try refused("bad_signature") {
            $0.publish("1.0.1", seq: 1)
            $0.files["https://releases.pill.dev/channels/stable.json"]?.append(0x0a)
        }
        try refused("wrong_channel") {
            $0.channel = "redpill"
            $0.publish("1.0.1", seq: 1)
            for end in ["", ".sig"] { $0.files["https://releases.pill.dev/channels/stable.json" + end] = $0.files["https://releases.pill.dev/channels/redpill.json" + end] }
        }
        let address = "https://releases.pill.dev/v1.0.1/pill-web-ui-v1.0.1.zip"
        try refused("hash_mismatch") {
            $0.publish("1.0.1", seq: 1)
            $0.files[address]![40] ^= 1
        }
        try refused("size_mismatch") {
            $0.publish("1.0.1", seq: 1)
            $0.files[address]!.removeLast()
        }
        try refused("bad_url") { $0.publish("1.0.1", seq: 1, url: "https://evil.example/a.zip") }
        try refused("bad_bundle") { $0.publish("1.0.1", seq: 1, bundle: World.bundle("1.0.2")) }
        try refused("bad_bundle") { $0.publish("1.0.1", seq: 1, bundle: World.bundle("1.0.1", index: "<script src='https://evil.example/a.js'></script>")) }
        try refused("bad_bundle") { $0.publish("1.0.1", seq: 1, bundle: World.zip(["index.html": "x", "pill-build.json": #"{"app_version":"1.0.1"}"#])) }
        try refused("bad_bundle") { $0.publish("1.0.1", seq: 1, bundle: Data("no zip".utf8)) }
    }

    func testAnOlderOrAnotherManifestAtTheSameSequenceIsRefused() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        world.publish("1.0.2", seq: 5)
        check(app)
        world.publish("1.0.3", seq: 4)
        XCTAssertEqual(check(app).lastError, "stale_seq")
        world.publish("1.0.3", seq: 5)
        XCTAssertEqual(check(app).lastError, "stale_seq")
        XCTAssertEqual(app.state().staged?.version, "1.0.2")
        // The floor is kept across launches.
        let next = world.app()
        _ = next.start()
        XCTAssertEqual(check(next).lastError, "stale_seq")
        // A release taken back (an earlier version, later) is no longer offered.
        world.publish("1.0.1", seq: 6)
        XCTAssertEqual(check(next).staged?.version, "1.0.1")
        world.publish("1.0.0", seq: 7)
        XCTAssertNil(check(next).staged)
        XCTAssertNil(next.state().lastError)
    }

    func testAUIForANewerAppIsPassedOverQuietly() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        world.publish("1.0.1", seq: 1, floor: "1.0.1")
        XCTAssertNil(check(app).staged)
        XCTAssertNil(app.state().lastError)
        let newer = world.app(native: "1.0.1")
        _ = newer.start()
        XCTAssertEqual(check(newer).staged?.version, "1.0.1")
    }

    func testAMirrorIsAskedWhenTheFirstAddressFails() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        let mirror = "https://github.com/pill-tech/pill/releases/download/v1.0.1/pill-web-ui-v1.0.1.zip"
        world.publish("1.0.1", seq: 1, mirror: mirror)
        world.files[mirror] = world.files.removeValue(forKey: "https://releases.pill.dev/v1.0.1/pill-web-ui-v1.0.1.zip")
        XCTAssertEqual(check(app).staged?.version, "1.0.1")
        // Staged already: not fetched again.
        world.asked = []
        check(app)
        XCTAssertEqual(world.asked, ["https://releases.pill.dev/channels/stable.json", "https://releases.pill.dev/channels/stable.json.sig"])
    }

    func testTheAppChecksByItselfOnlyOnceThePageStarted() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        app.enteredForeground()
        app.settleWork()
        XCTAssertEqual(world.asked, [])
        XCTAssertTrue(app.confirmBoot())
        XCTAssertTrue(app.confirmBoot())
        XCTAssertEqual(world.timers.filter { $0.0 == OtaManager.settle }.count, 1)
        world.fire(OtaManager.settle)
        app.settleWork()
        XCTAssertEqual(world.asked.count, 1)
        world.time += OtaManager.checkEvery - 1
        app.enteredForeground()
        app.settleWork()
        XCTAssertEqual(world.asked.count, 1)
        world.time += 1
        app.enteredForeground()
        app.settleWork()
        XCTAssertEqual(world.asked.count, 2)
    }

    func testBackToTheAppsOwnUI() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        XCTAssertFalse(app.rollbackToBundled())
        run("1.0.1", seq: 1, in: app, world)
        XCTAssertTrue(app.rollbackToBundled())
        XCTAssertEqual(app.state().activeVersion, "1.0.0+abc")
        XCTAssertNil(world.app().start())
        XCTAssertEqual(check(app).staged?.version, "1.0.1", "offered again: it was not broken")
    }

    func testAStateThatDoesNotReadStartsAfresh() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        run("1.0.1", seq: 1, in: app, world)
        try Data("{".utf8).write(to: world.folder.appendingPathComponent("pill-ota/state.json"))
        XCTAssertNil(world.app().start())
    }

    func testAStateFromAnotherVersionOfTheAppKeepsWhatItTook() throws {
        let world = try world()
        let app = world.app()
        _ = app.start()
        run("1.0.1", seq: 5, in: app, world)
        let file = world.folder.appendingPathComponent("pill-ota/state.json")
        var said = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [String: Any])
        // Fields it does not know, some it does left out, and a bundle that does not read.
        said["later"] = ["a": 1]
        for gone in ["nativeBuildFingerprint", "bootPending", "previous"] { said[gone] = nil }
        said["staged"] = ["version": 7]
        try JSONSerialization.data(withJSONObject: said).write(to: file)
        let next = world.app()
        XCTAssertNotNil(next.start())
        XCTAssertNil(next.state().staged)
        world.publish("1.0.2", seq: 4)
        XCTAssertEqual(check(next).lastError, "stale_seq")
        // A waiting bundle whose version no longer reads is dropped, not offered.
        said["staged"] = ["version": "x", "commit": "", "sha256": String(repeating: "a", count: 64), "dirName": String(repeating: "a", count: 12), "manifestSeq": 5]
        try JSONSerialization.data(withJSONObject: said).write(to: file)
        let last = world.app()
        _ = last.start()
        XCTAssertNil(last.state().staged)
    }

    func testAnOlderAppPutOverThisOneDropsAUIThatNeedsTheNewer() throws {
        let world = try world()
        let app = world.app(native: "1.2.0")
        _ = app.start()
        world.publish("1.0.1", seq: 1, floor: "1.2.0")
        check(app)
        XCTAssertNotNil(app.applyStaged())
        XCTAssertTrue(app.confirmBoot())
        XCTAssertNotNil(world.app(native: "1.2.0").start())
        let older = world.app(native: "1.1.9")
        XCTAssertNil(older.start())
        XCTAssertEqual(older.state().activeVersion, "1.0.0+abc")
    }

    func testABuildWithNoUpdatesDoesNothing() throws {
        let world = try world()
        let app = OtaManager(
            config: OtaConfig(enabled: true, channel: "stable", root: nil, releasesBase: "https://releases.pill.dev", nativeVersion: "1.0.0", nativeBuild: "1", bundledVersion: "1.0.0"),
            folder: world.folder.appendingPathComponent("pill-ota"), fetcher: world
        )
        XCTAssertNil(app.start())
        XCTAssertFalse(app.confirmBoot())
        XCTAssertNil(app.applyStaged())
        XCTAssertFalse(app.rollbackToBundled())
        app.enteredForeground()
        let state = check(app)
        XCTAssertFalse(state.enabled)
        XCTAssertTrue(state.json["channel"] is NSNull)
        XCTAssertEqual(Set(state.json.keys), ["enabled", "channel", "nativeVersion", "bundledVersion", "activeVersion", "usingOta", "checking", "staged", "lastCheckedAt", "lastError", "rolledBackFrom"])
        XCTAssertEqual(world.asked, [])
        XCTAssertFalse(FileManager.default.fileExists(atPath: world.folder.appendingPathComponent("pill-ota").path))
        // The app's own UI that does not say its version could never tell what is newer.
        let unversioned = world.app(bundled: "")
        _ = unversioned.start()
        XCTAssertEqual(check(unversioned).lastError, "bundled_version_unknown")
    }
}
