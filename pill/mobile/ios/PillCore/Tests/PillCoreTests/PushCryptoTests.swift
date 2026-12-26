// PillCore against `pill/mobile/test-vectors/push-e2e-vectors.json`, the vectors every implementation of
// `pill.push.v1` must match byte for byte (generated with node:crypto by `scripts/gen-push-vectors.mjs`).

import Foundation
import XCTest
@testable import PillCore

// MARK: - The vectors file

struct VectorFile: Decodable {
    let scheme: String
    let vectors: [Vector]
    let invalid: [Invalid]
    let payloads: [PayloadCase]
}

struct Vector: Decodable {
    let name: String
    let device_sk: String
    let device_pk: String
    let push_key_id: String
    let eph_sk: String
    let eph_pk: String
    let nonce: String
    let hub_id: String
    let device_id: String
    let shared_hex: String
    let salt_hex: String
    let info_hex: String
    let aead_key_hex: String
    let plaintext: String
    let ct: String
    /// False for envelopes a hub never seals (an eph_pk with bit 255 set, a 3072-byte envelope): opened, not resealed.
    let reseal: Bool
}

struct Invalid: Decodable {
    let name: String
    let device_sk: String
    let hub_id: String
    let device_id: String
    let ct: String
    let reason: String
}

struct PayloadCase: Decodable {
    let name: String
    let json: String
    let expect: Expected?
}

struct Expected: Decodable {
    struct QuickApprove: Decodable {
        let ask_id: String
        let approve_label: String
        let decline_label: String
        let approve_value: String
        let decline_value: String
    }

    let v: Int
    let id: String
    let kind: String
    let title: String?
    let body: String?
    let project_id: String?
    let project_name: String?
    let deep_link: String?
    let collapse_id: String?
    let badge: Int?
    struct QuickReply: Decodable {
        let channel: String
        let reply_label: String
        let placeholder: String
    }

    let sound: String
    let quick_approve: QuickApprove?
    let quick_reply: QuickReply?
}

/// Tests/PillCoreTests -> Tests -> PillCore -> ios -> mobile, then test-vectors/.
let vectorsURL = URL(fileURLWithPath: #filePath)
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .deletingLastPathComponent()
    .appendingPathComponent("test-vectors/push-e2e-vectors.json")

func loadVectors() throws -> VectorFile {
    try JSONDecoder().decode(VectorFile.self, from: Data(contentsOf: vectorsURL))
}

func b64(_ text: String) throws -> Data {
    try Base64URL.decode(text)
}

// MARK: - Envelopes

final class PushCryptoTests: XCTestCase {
    func testVectorFileLoads() throws {
        let file = try loadVectors()
        XCTAssertEqual(file.scheme, "pill.push.v1")
        XCTAssertFalse(file.vectors.isEmpty)
        XCTAssertFalse(file.invalid.isEmpty)
        XCTAssertFalse(file.payloads.isEmpty)
    }

    func testVectorsOpenToTheirPlaintext() throws {
        for v in try loadVectors().vectors {
            let sk = try b64(v.device_sk)
            let opened = try PushCrypto.open(deviceSk: sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct)
            XCTAssertEqual(opened, v.plaintext, v.name)
        }
    }

    func testVectorKeysAndKeyIds() throws {
        for v in try loadVectors().vectors {
            let sk = try b64(v.device_sk)
            let pk = try PushCrypto.publicKey(of: sk)
            XCTAssertEqual(Base64URL.encode(pk), v.device_pk, v.name)
            XCTAssertEqual(try PushCrypto.pushKeyId(devicePk: pk), v.push_key_id, v.name)
            if v.reseal {
                XCTAssertEqual(Base64URL.encode(try PushCrypto.publicKey(of: try b64(v.eph_sk))), v.eph_pk, v.name)
            }
        }
    }

    func testVectorIntermediateValues() throws {
        for v in try loadVectors().vectors {
            let sk = try b64(v.device_sk)
            let devicePk = try b64(v.device_pk)
            let ephPk = try b64(v.eph_pk)
            let info = try PushCrypto.info(hubId: v.hub_id, deviceId: v.device_id)
            XCTAssertEqual(PushCrypto.hex(info), v.info_hex, v.name)
            let shared = try PushCrypto.agree(try PushCrypto.importPrivate(sk), ephPk)
            XCTAssertEqual(PushCrypto.hex(shared), v.shared_hex, v.name)
            // X25519 is symmetric: the ephemeral side gets the same secret.
            if v.reseal {
                let sharedFromEph = try PushCrypto.agree(try PushCrypto.importPrivate(try b64(v.eph_sk)), devicePk)
                XCTAssertEqual(sharedFromEph, shared, v.name)
            }
            XCTAssertEqual(PushCrypto.hex(PushCrypto.salt(ephPk: ephPk, devicePk: devicePk)), v.salt_hex, v.name)
            let key = PushCrypto.aeadKeyBytes(shared: shared, ephPk: ephPk, devicePk: devicePk, info: info)
            XCTAssertEqual(PushCrypto.hex(key), v.aead_key_hex, v.name)
        }
    }

    func testVectorCounts() throws {
        let file = try loadVectors()
        XCTAssertEqual(file.vectors.count, 6)
        XCTAssertEqual(file.invalid.count, 22)
        XCTAssertEqual(file.payloads.count, 57)
        XCTAssertEqual(file.vectors.filter { !$0.reseal }.map(\.name), ["eph_pk_msb_set", "max_envelope_3072"])
    }

    func testResealWithFixedEphemeralKeyAndNonceMatchesCt() throws {
        for v in try loadVectors().vectors where v.reseal {
            let ct = try PushCrypto.seal(
                devicePk: try b64(v.device_pk), hubId: v.hub_id, deviceId: v.device_id, plaintext: v.plaintext,
                ephSk: try b64(v.eph_sk), nonce: try b64(v.nonce)
            )
            XCTAssertEqual(ct, v.ct, v.name)
        }
    }

    func testEveryInvalidEnvelopeIsRefusedForItsReason() throws {
        for v in try loadVectors().invalid {
            let sk = try b64(v.device_sk)
            XCTAssertThrowsError(try PushCrypto.open(deviceSk: sk, hubId: v.hub_id, deviceId: v.device_id, ct: v.ct), v.name) { error in
                XCTAssertEqual((error as? PushCryptoError)?.reason, v.reason, v.name)
            }
        }
    }

    func testRandomRoundTrip() throws {
        let sk = PushCrypto.generatePrivateKey()
        XCTAssertEqual(sk.count, 32)
        let pk = try PushCrypto.publicKey(of: sk)
        let text = "{\"v\":1,\"id\":\"ntf_x\",\"kind\":\"agent_ping\",\"title\":\"Hello ✓\"}"
        let ct = try PushCrypto.seal(devicePk: pk, hubId: "hub", deviceId: "dev", plaintext: text)
        XCTAssertEqual(try PushCrypto.open(deviceSk: sk, hubId: "hub", deviceId: "dev", ct: ct), text)
        // Two seals of one text differ: fresh ephemeral key and nonce each time.
        XCTAssertNotEqual(ct, try PushCrypto.seal(devicePk: pk, hubId: "hub", deviceId: "dev", plaintext: text))
        // Another device's key does not open it.
        let other = PushCrypto.generatePrivateKey()
        XCTAssertThrowsError(try PushCrypto.open(deviceSk: other, hubId: "hub", deviceId: "dev", ct: ct)) {
            XCTAssertEqual($0 as? PushCryptoError, .aead)
        }
    }

    func testAllZeroAndLowOrderPeersAreRefused() throws {
        let device = try PushCrypto.importPrivate(PushCrypto.generatePrivateKey())
        var one = Data(count: 32)
        one[0] = 1
        for peer in [Data(count: 32), one] {
            XCTAssertThrowsError(try PushCrypto.agree(device, peer)) {
                XCTAssertEqual($0 as? PushCryptoError, .zeroShared)
            }
        }
        // Sealing to a low-order "device key" is refused the same way.
        XCTAssertThrowsError(try PushCrypto.seal(devicePk: Data(count: 32), hubId: "h", deviceId: "d", plaintext: "{}")) {
            XCTAssertEqual($0 as? PushCryptoError, .zeroShared)
        }
    }

    func testContextIds() throws {
        let sk = PushCrypto.generatePrivateKey()
        let pk = try PushCrypto.publicKey(of: sk)
        let ct = try PushCrypto.seal(devicePk: pk, hubId: "h", deviceId: "d", plaintext: "{}")
        for (hub, device) in [("", "d"), ("h", ""), ("h b", "d"), ("h", "d\u{0}"), ("hé", "d"), (String(repeating: "a", count: 129), "d")] {
            XCTAssertThrowsError(try PushCrypto.open(deviceSk: sk, hubId: hub, deviceId: device, ct: ct)) {
                XCTAssertEqual($0 as? PushCryptoError, .context)
            }
        }
        XCTAssertTrue(PushCrypto.isContextId(String(repeating: "~", count: 128)))
        XCTAssertTrue(PushCrypto.isContextId("!"))
    }

    func testKeyLengths() {
        XCTAssertThrowsError(try PushCrypto.publicKey(of: Data(count: 31))) { XCTAssertEqual($0 as? PushCryptoError, .key) }
        XCTAssertThrowsError(try PushCrypto.pushKeyId(devicePk: Data(count: 33))) { XCTAssertEqual($0 as? PushCryptoError, .key) }
    }

    func testUtf8IsStrict() throws {
        XCTAssertThrowsError(try PushCrypto.utf8(Data([0x7b, 0xff, 0x7d]))) { XCTAssertEqual($0 as? PushCryptoError, .utf8) }
        XCTAssertThrowsError(try PushCrypto.utf8(Data([0xed, 0xa0, 0x80]))) { XCTAssertEqual($0 as? PushCryptoError, .utf8) }
        XCTAssertEqual(try PushCrypto.utf8(Data([0xef, 0xbb, 0xbf, 0x7b, 0x7d])), "{}")
        XCTAssertEqual(try PushCrypto.utf8(Data("Résumé 🚀".utf8)), "Résumé 🚀")
    }
}

// MARK: - Base64url

final class Base64URLTests: XCTestCase {
    func testCanonicalTexts() throws {
        XCTAssertEqual(try Base64URL.decode(""), Data())
        XCTAssertEqual(try Base64URL.decode("AA"), Data([0]))
        XCTAssertEqual(try Base64URL.decode("AAA"), Data([0, 0]))
        XCTAssertEqual(try Base64URL.decode("AAAA"), Data([0, 0, 0]))
        XCTAssertEqual(try Base64URL.decode("-w"), Data([0xfb]))
        XCTAssertEqual(try Base64URL.decode("__8"), Data([0xff, 0xff]))
    }

    func testRefusals() {
        for text in ["A", "AAAAA", "AA==", "AA=", "+w", "/w", "AB", "AAB", "-_", "A A", "AA\n", "é", "AA.", "Zm9v\u{0}"] {
            XCTAssertThrowsError(try Base64URL.decode(text), text) { XCTAssertEqual($0 as? PushCryptoError, .encoding, text) }
        }
    }

    func testRoundTrip() throws {
        var bytes = [UInt8]()
        for n in 0..<70 {
            let data = Data(bytes)
            let text = Base64URL.encode(data)
            XCTAssertFalse(text.contains("="))
            XCTAssertFalse(text.contains("+"))
            XCTAssertFalse(text.contains("/"))
            XCTAssertEqual(try Base64URL.decode(text), data, "length \(n)")
            bytes.append(UInt8(truncatingIfNeeded: n &* 37 &+ 250))
        }
    }

    func testMatchesFoundationBase64() throws {
        let data = Data((0..<256).map { UInt8($0) })
        let std = data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        XCTAssertEqual(Base64URL.encode(data), std)
    }
}

// MARK: - Payloads

final class PushPayloadTests: XCTestCase {
    /// Every kind the hub sends (`NotificationCategory::kind`, and `dismiss`) is one the parser keeps: a kind it
    /// refused would show as the contentless "New Pill notification".
    func testEveryKindTheHubSendsIsKept() throws {
        XCTAssertEqual(
            Set(PushPayloadV1.Kind.allCases.map(\.rawValue)),
            ["inbox_notice", "inbox_ask_blocking", "inbox_ask_nonblocking", "thread_done", "discussion_done", "agent_activity", "task_done", "agent_ping", "in_app_assistant", "update_available", "dismiss"]
        )
        let quiet = try XCTUnwrap(PushPayloadV1.parse(#"{"v":1,"id":"ntf_g","kind":"agent_activity","collapse_id":"thread:thr_g","sound":"none"}"#))
        XCTAssertEqual(quiet.kind, .agentActivity)
        XCTAssertEqual(quiet.sound, .silent)
        XCTAssertEqual(quiet.collapseId, "thread:thr_g")
        XCTAssertFalse(quiet.kind.isAsk)
    }

    func testEveryPayloadCaseParsesToItsExpectation() throws {
        for c in try loadVectors().payloads {
            let got = PushPayloadV1.parse(c.json)
            guard let want = c.expect else {
                XCTAssertNil(got, c.name)
                continue
            }
            guard let got else {
                XCTFail("\(c.name): refused, expected a payload")
                continue
            }
            XCTAssertEqual(got.v, want.v, c.name)
            XCTAssertEqual(got.id, want.id, c.name)
            XCTAssertEqual(got.kind.rawValue, want.kind, c.name)
            XCTAssertEqual(got.title, want.title, c.name)
            XCTAssertEqual(got.body, want.body, c.name)
            XCTAssertEqual(got.projectId, want.project_id, c.name)
            XCTAssertEqual(got.projectName, want.project_name, c.name)
            XCTAssertEqual(got.deepLink, want.deep_link, c.name)
            XCTAssertEqual(got.collapseId, want.collapse_id, c.name)
            XCTAssertEqual(got.badge, want.badge, c.name)
            XCTAssertEqual(got.sound.rawValue, want.sound, c.name)
            XCTAssertEqual(got.quickApprove?.askId, want.quick_approve?.ask_id, c.name)
            XCTAssertEqual(got.quickApprove?.approveLabel, want.quick_approve?.approve_label, c.name)
            XCTAssertEqual(got.quickApprove?.declineLabel, want.quick_approve?.decline_label, c.name)
            XCTAssertEqual(got.quickApprove?.approveValue, want.quick_approve?.approve_value, c.name)
            XCTAssertEqual(got.quickApprove?.declineValue, want.quick_approve?.decline_value, c.name)
            XCTAssertEqual(got.quickReply == nil, want.quick_reply == nil, c.name)
            XCTAssertEqual(got.quickReply?.channel, want.quick_reply?.channel, c.name)
            XCTAssertEqual(got.quickReply?.replyLabel, want.quick_reply?.reply_label, c.name)
            XCTAssertEqual(got.quickReply?.placeholder, want.quick_reply?.placeholder, c.name)
        }
    }

    func testVectorPlaintextsParse() throws {
        for v in try loadVectors().vectors {
            XCTAssertNotNil(PushPayloadV1.parse(v.plaintext), v.name)
        }
        let ask = try XCTUnwrap(PushPayloadV1.parse(try loadVectors().vectors[0].plaintext))
        XCTAssertEqual(ask.kind, .inboxAskBlocking)
        XCTAssertEqual(ask.badge, 3)
        XCTAssertEqual(ask.quickApprove?.askId, "ask_01M9V5TESTASK00000000000001")
    }

    func testBooleansAreNotNumbers() {
        XCTAssertNil(PushPayloadV1.parse("{\"v\":true,\"id\":\"ntf_a\",\"kind\":\"agent_ping\"}"))
        XCTAssertNil(PushPayloadV1.parse("{\"v\":\"1\",\"id\":\"ntf_a\",\"kind\":\"agent_ping\"}"))
        let p = PushPayloadV1.parse("{\"v\":1,\"id\":\"ntf_a\",\"kind\":\"agent_ping\",\"badge\":true}")
        XCTAssertNotNil(p)
        XCTAssertNil(p?.badge)
        // 1.0 is the number 1, as in JavaScript.
        XCTAssertNotNil(PushPayloadV1.parse("{\"v\":1.0,\"id\":\"ntf_a\",\"kind\":\"agent_ping\"}"))
    }

    func testBadges() {
        func badge(_ raw: String) -> Int? {
            PushPayloadV1.parse("{\"v\":1,\"id\":\"n\",\"kind\":\"agent_ping\",\"badge\":\(raw)}")?.badge
        }
        XCTAssertEqual(badge("0"), 0)
        XCTAssertEqual(badge("99999"), 99999)
        XCTAssertEqual(badge("7.0"), 7)
        XCTAssertNil(badge("100000"))
        XCTAssertNil(badge("1.5"))
        XCTAssertNil(badge("-1"))
        XCTAssertNil(badge("\"3\""))
        XCTAssertNil(badge("null"))
    }

    func testCollapseIdLength() {
        func collapse(_ id: String) -> String? {
            PushPayloadV1.parse("{\"v\":1,\"id\":\"n\",\"kind\":\"dismiss\",\"collapse_id\":\"\(id)\"}")?.collapseId
        }
        XCTAssertEqual(collapse(String(repeating: "c", count: 64)), String(repeating: "c", count: 64))
        XCTAssertNil(collapse(String(repeating: "c", count: 65)))
        XCTAssertNil(collapse(""))
    }

    func testSafeIds() {
        XCTAssertTrue(SafeId.isValid("a"))
        XCTAssertTrue(SafeId.isValid("ask_01M9-x"))
        XCTAssertTrue(SafeId.isValid(String(repeating: "a", count: 128)))
        XCTAssertFalse(SafeId.isValid(String(repeating: "a", count: 129)))
        XCTAssertFalse(SafeId.isValid(""))
        XCTAssertFalse(SafeId.isValid("_a"))
        XCTAssertFalse(SafeId.isValid("-a"))
        XCTAssertFalse(SafeId.isValid("a\n"))
        XCTAssertFalse(SafeId.isValid("a.b"))
        XCTAssertFalse(SafeId.isValid("ä"))
    }

    func testPresentation() throws {
        let ask = try XCTUnwrap(PushPayloadV1.parse(try loadVectors().vectors[0].plaintext))
        let shown = PushPresentation.make(ask)
        XCTAssertEqual(shown.title, "Approve the release?")
        XCTAssertEqual(shown.threadIdentifier, "prj_01M9V5TESTPROJECT000000000")
        XCTAssertEqual(shown.categoryIdentifier, "PILL_ASK_APPROVAL")
        XCTAssertEqual(shown.badge, 3)
        XCTAssertTrue(shown.playsSound)
        // The ask and its values never go in userInfo: only a handle, added when the extension records them.
        XCTAssertNil(shown.userInfo["ask_id"])
        XCTAssertNil(shown.userInfo["approve_value"])
        XCTAssertNil(shown.userInfo["decline_value"])
        XCTAssertNil(shown.userInfo["pill_qa_handle"])
        XCTAssertEqual(shown.quickApprove?.askId, "ask_01M9V5TESTASK00000000000001")
        XCTAssertEqual(shown.userInfo["deep_link"], "pill://inbox/ask_01M9V5TESTASK00000000000001")
        XCTAssertEqual(shown.userInfo["collapse_id"], "ask:ask_01M9V5TESTASK00000000000001")

        let minimal = try XCTUnwrap(PushPayloadV1.parse("{\"v\":1,\"id\":\"n\",\"kind\":\"agent_ping\",\"sound\":\"none\"}"))
        let plain = PushPresentation.make(minimal)
        XCTAssertEqual(plain.title, "Pill")
        XCTAssertNil(plain.categoryIdentifier)
        XCTAssertFalse(plain.playsSound)
        let named = try XCTUnwrap(PushPayloadV1.parse("{\"v\":1,\"id\":\"n\",\"kind\":\"task_done\",\"project_name\":\"Example\"}"))
        XCTAssertEqual(PushPresentation.make(named).title, "Example")
        // A title of spaces alone is no title, as on Android: the project's name, else "Pill".
        let blank = try XCTUnwrap(PushPayloadV1.parse("{\"v\":1,\"id\":\"n\",\"kind\":\"task_done\",\"title\":\" \\n \",\"project_name\":\"Example\"}"))
        XCTAssertEqual(PushPresentation.make(blank).title, "Example")
        let blankBoth = try XCTUnwrap(PushPayloadV1.parse("{\"v\":1,\"id\":\"n\",\"kind\":\"task_done\",\"title\":\"   \",\"project_name\":\" \"}"))
        XCTAssertEqual(PushPresentation.make(blankBoth).title, "Pill")
        XCTAssertEqual(PushPresentation.fallback.title, "New Pill notification")
        XCTAssertEqual(PushPresentation.fallback.body, "")
    }
}

// MARK: - The pre-decrypt hub check

final class PushDecisionTests: XCTestCase {
    final class Counter {
        var calls = 0
    }

    /// Decrypts and reads a vector the way the notification service does, counting how often it is asked to.
    private func opener(_ v: Vector, ct: String? = nil, counter: Counter) -> () -> PushPayloadV1? {
        {
            counter.calls += 1
            guard let sk = try? b64(v.device_sk),
                  let json = try? PushCrypto.open(deviceSk: sk, hubId: v.hub_id, deviceId: v.device_id, ct: ct ?? v.ct) else { return nil }
            return PushPayloadV1.parse(json)
        }
    }

    func testThePairedHubOpens() throws {
        let v = try loadVectors().vectors[0]
        let counter = Counter()
        let decision = PushPresentation.decide(h: v.hub_id, pairedHub: v.hub_id, open: opener(v, counter: counter))
        let payload = try XCTUnwrap(PushPayloadV1.parse(v.plaintext))
        XCTAssertEqual(decision, .show(PushPresentation.make(payload)))
        XCTAssertEqual(counter.calls, 1)
        guard case .show(let shown) = decision else { return XCTFail("not shown") }
        XCTAssertEqual(shown.title, "Approve the release?")
        XCTAssertEqual(shown.categoryIdentifier, "PILL_ASK_APPROVAL")
        XCTAssertFalse(shown.passive)
    }

    func testAnotherOrMissingHubIsNeverDecrypted() throws {
        let v = try loadVectors().vectors[0]
        for (h, paired) in [("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", v.hub_id), (nil, v.hub_id), (v.hub_id, nil), (v.hub_id, ""),
                            ("", ""), (v.hub_id.uppercased(), v.hub_id)] as [(String?, String?)] {
            let counter = Counter()
            XCTAssertEqual(PushPresentation.decide(h: h, pairedHub: paired, open: opener(v, counter: counter)), .fallback, "\(String(describing: h))")
            XCTAssertEqual(counter.calls, 0, "decrypted for hub \(String(describing: h))")
        }
    }

    func testAnEnvelopeThatDoesNotOpenFallsBack() throws {
        let file = try loadVectors()
        let v = file.vectors[0]
        let tampered = try XCTUnwrap(file.invalid.first { $0.name == "tag_flipped" })
        let counter = Counter()
        XCTAssertEqual(PushPresentation.decide(h: v.hub_id, pairedHub: v.hub_id, open: opener(v, ct: tampered.ct, counter: counter)), .fallback)
        XCTAssertEqual(counter.calls, 1)
    }

    func testDismissFromThePairedHub() throws {
        let v = try XCTUnwrap(try loadVectors().vectors.first { $0.name == "dismiss" })
        let counter = Counter()
        XCTAssertEqual(
            PushPresentation.decide(h: v.hub_id, pairedHub: v.hub_id, open: opener(v, counter: counter)),
            .dismiss(collapseId: "ask:ask_01M9V5TESTASK00000000000001", badge: 0)
        )
    }

    func testTheFallbackRevealsNothing() {
        let f = PushPresentation.fallback
        XCTAssertEqual(f.title, "New Pill notification")
        XCTAssertEqual(f.body, "")
        XCTAssertFalse(f.playsSound)
        XCTAssertTrue(f.passive)
        XCTAssertNil(f.categoryIdentifier)
        XCTAssertEqual(f.threadIdentifier, "")
        XCTAssertNil(f.badge)
        XCTAssertEqual(f.userInfo, [:])
    }

    func testADismissArrivingAsAnAlertShowsOnlyTheFallback() {
        // Never empty content (which iOS does not suppress without the filtering entitlement): the fallback, with the
        // dismissal's badge and nothing else.
        let shown = PushPresentation.dismissArrivedAsAlert(badge: 3)
        var expected = PushPresentation.fallback
        expected.badge = 3
        XCTAssertEqual(shown, expected)
        XCTAssertEqual(shown.title, PushPresentation.fallbackTitle)
        XCTAssertEqual(shown.body, "")
        XCTAssertFalse(shown.playsSound)
        XCTAssertTrue(shown.passive)
        XCTAssertNil(shown.categoryIdentifier)
        XCTAssertEqual(shown.userInfo, [:])
        XCTAssertEqual(PushPresentation.dismissArrivedAsAlert(badge: nil), .fallback)
    }

    func testEnvelopeCeiling() throws {
        // A hub seals at most 2800 bytes; the device opens up to 3072 and refuses anything larger.
        let sk = PushCrypto.generatePrivateKey()
        let pk = try PushCrypto.publicKey(of: sk)
        let roomy = String(repeating: "a", count: PushCrypto.maxSealedEnvelope - PushCrypto.minEnvelope)
        let ct = try PushCrypto.seal(devicePk: pk, hubId: "h", deviceId: "d", plaintext: roomy)
        XCTAssertEqual(try Base64URL.decode(ct).count, 2800)
        XCTAssertEqual(try PushCrypto.open(deviceSk: sk, hubId: "h", deviceId: "d", ct: ct), roomy)
        XCTAssertThrowsError(try PushCrypto.seal(devicePk: pk, hubId: "h", deviceId: "d", plaintext: roomy + "a")) {
            XCTAssertEqual($0 as? PushCryptoError, .length)
        }
        let max = try XCTUnwrap(try loadVectors().vectors.first { $0.name == "max_envelope_3072" })
        XCTAssertEqual(try Base64URL.decode(max.ct).count, 3072)
        XCTAssertEqual(try PushCrypto.open(deviceSk: try b64(max.device_sk), hubId: max.hub_id, deviceId: max.device_id, ct: max.ct), max.plaintext)
    }
}

// MARK: - Notification links

final class DeepLinkTests: XCTestCase {
    func testAccepted() {
        for link in [
            "pill://inbox/ask_1",
            "pill://thread/thr_1",
            "pill://discussion/thr_1",
            "pill://task/itm_1",
            "pill://inbox/ask_1/",
            "PILL://Inbox/ask_1",
            "pill://inbox/ask_1?project=prj_1",
            "pill://task/itm_1?outcome=out_1&project=prj_1",
            "pill://inbox/ask_1?",
            "pill://inbox/ask_1??project=prj_1",
            "pill://inbox/ask_1?&project=prj_1&",
            "pill://inbox/ask_1?pro%6Aect=prj_1",
            "pill://settings/updates",
            "PILL://Settings/Updates/",
        ] {
            XCTAssertTrue(DeepLink.isNotificationLink(link), link)
        }
    }

    func testRefused() {
        for link in [
            "",
            " pill://inbox/ask_1",
            "pill://inbox/ask_1 ",
            "pill://inbox/ask_1\n",
            "pill://inbox/ask\u{00A0}1",
            "pill://inbox/ask_1#x",
            "pill://inbox/ask_1#",
            "pill://inbox/",
            "pill://inbox",
            "pill://inbox/ask_1//",
            "pill://inbox/a/b",
            "pill://inbox/../x",
            "pill://inbox/ask_1?outcome=o",
            "pill://inbox/ask_1?project=",
            "pill://inbox/ask_1?project",
            "pill://inbox/ask_1?project=a&project=b",
            "pill://inbox/ask_1?project=a%2Fb",
            "pill://inbox/ask_1?x=1",
            "pill://share",
            "pill://settings",
            "pill://settings/vault",
            "pill://settings/updates/whats-new",
            "pill://settings/updates?project=prj_1",
            "pill://settings/updates#",
            "pill://pair?relay=https%3A%2F%2Fevil.example&hub=abc#k=x&t=y",
            "pill:inbox/ask_1",
            "pills://inbox/ask_1",
            "https://pill.link/inbox/ask_1",
            "javascript:alert(1)",
            "pill://unknown/x",
            "pill://inbox/" + String(repeating: "a", count: 129),
            "p\u{131}ll://inbox/x",
            "p\u{130}ll://inbox/x",
            "pill://tas\u{212A}/x",
            "pill://\u{212A}inbox/x",
            "pill://INBO\u{58}\u{301}/x",
        ] {
            XCTAssertFalse(DeepLink.isNotificationLink(link), link)
        }
    }
}

// MARK: - Lock-screen answer queue and vault keys

final class QuickAnswerQueueTests: XCTestCase {
    func testLaterAnswerReplacesEarlier() throws {
        let queue = QuickAnswerQueue(store: MemoryStore())
        try queue.append(askId: "ask_a", value: "yes", at: Date(timeIntervalSince1970: 1))
        try queue.append(askId: "ask_b", value: "no", at: Date(timeIntervalSince1970: 2))
        try queue.append(askId: "ask_a", value: "no", at: Date(timeIntervalSince1970: 3))
        XCTAssertEqual(queue.all(), [
            QuickAnswer(askId: "ask_b", value: "no", at: 2000),
            QuickAnswer(askId: "ask_a", value: "no", at: 3000),
        ])
    }

    func testKeepsTheLatestFifty() throws {
        let queue = QuickAnswerQueue(store: MemoryStore())
        for i in 0..<60 { try queue.append(askId: "ask_\(i)", value: "yes") }
        let all = queue.all()
        XCTAssertEqual(all.count, 50)
        XCTAssertEqual(all.first?.askId, "ask_10")
        XCTAssertEqual(all.last?.askId, "ask_59")
    }

    func testTakeEmptiesAndRemoveDropsOne() throws {
        let store = MemoryStore()
        let queue = QuickAnswerQueue(store: store)
        try queue.append(askId: "ask_a", value: "yes")
        try queue.append(askId: "ask_b", value: "yes")
        try queue.remove(askId: "ask_a")
        XCTAssertEqual(queue.all().map(\.askId), ["ask_b"])
        XCTAssertEqual(try queue.take().map(\.askId), ["ask_b"])
        XCTAssertEqual(queue.all(), [])
        XCTAssertNil(try store.data(for: PillKeys.quickAnswers))
    }

    func testRefusesUnsafeAnswers() {
        let queue = QuickAnswerQueue(store: MemoryStore())
        XCTAssertThrowsError(try queue.append(askId: "../x", value: "yes"))
        XCTAssertThrowsError(try queue.append(askId: "ask_a", value: ""))
    }

    func testVaultKeys() {
        XCTAssertTrue(PillKeys.isValid("relay.session-1_x"))
        XCTAssertFalse(PillKeys.isValid("Upper"))
        XCTAssertFalse(PillKeys.isValid(""))
        XCTAssertFalse(PillKeys.isValid(String(repeating: "a", count: 65)))
        XCTAssertTrue(PillKeys.isWebKey("relay.session"))
        for key in [PillKeys.pushSk, PillKeys.pushHubId, PillKeys.pushDeviceId, PillKeys.quickAnswers, PillKeys.pendingShare] {
            XCTAssertTrue(PillKeys.isValid(key), key)
            XCTAssertFalse(PillKeys.isWebKey(key), key)
        }
    }

    func testPendingShareIsTakenOnce() throws {
        let store = MemoryStore()
        try PendingShare(title: "", text: "Hi", url: "https://example.com").save(to: store)
        let share = try PendingShare.take(from: store)
        XCTAssertEqual(share, PendingShare(text: "Hi", url: "https://example.com"))
        XCTAssertNil(share?.title)
        XCTAssertNil(try PendingShare.take(from: store))
    }
}

// MARK: - JSON exactly as JSON.parse reads it

final class StrictJSONTests: XCTestCase {
    func testGrammar() {
        XCTAssertEqual(StrictJSON.parse(" \n\t{\"a\":[1,true,false,null,\"x\"]}\r\n "),
                       .object(["a": .array([.number(1), .bool(true), .bool(false), .null, .string("x")])]))
        XCTAssertEqual(StrictJSON.parse("-0.5e-1"), .number(-0.05))
        XCTAssertEqual(StrictJSON.parse("\"\""), .string(""))
        for bad in ["", "{", "{\"a\":1,}", "[1,]", "03", "-", "1.", ".5", "1e", "+1", "{\"a\":1} x", "'a'", "\"\\x\"",
                    "\"\\u12\"", "\"a\nb\"", "tru", "nul", "{a:1}", "NaN", "Infinity", "\u{FEFF}{}", "[1 2]"] {
            XCTAssertNil(StrictJSON.parse(bad), bad)
        }
    }

    func testNumbersAreDoubles() {
        XCTAssertEqual(StrictJSON.parse("1.0"), .number(1))
        XCTAssertEqual(StrictJSON.parse("1e0"), .number(1))
        XCTAssertEqual(StrictJSON.parse("1e400"), .number(.infinity))
        XCTAssertEqual(StrictJSON.parse("-1e400"), .number(-.infinity))
        XCTAssertEqual(StrictJSON.parse("1e-400"), .number(0))
    }

    func testDuplicateKeysLaterWins() {
        XCTAssertEqual(StrictJSON.parse("{\"a\":1,\"a\":2}"), .object(["a": .number(2)]))
        XCTAssertEqual(StrictJSON.parse("{\"\\u0061\":1,\"a\":3}"), .object(["a": .number(3)]))
    }

    func testSurrogates() {
        XCTAssertEqual(StrictJSON.parse("\"\\ud800x\""), .string("\u{FFFD}x"))
        XCTAssertEqual(StrictJSON.parse("\"\\udc00\\ud800\""), .string("\u{FFFD}\u{FFFD}"))
        XCTAssertEqual(StrictJSON.parse("\"\\ud83d\\ude80\""), .string("🚀"))
        XCTAssertEqual(StrictJSON.parse("\"\\uD83D\\uDE80\""), .string("🚀"))
        XCTAssertEqual(StrictJSON.parse("\"🚀\\/\\b\\f\\n\\r\\t\\\"\\\\\""), .string("🚀/\u{8}\u{C}\n\r\t\"\\"))
    }

    func testDeepNestingIsRefusedNotCrashed() {
        XCTAssertNil(StrictJSON.parse(String(repeating: "[", count: 100_000)))
        XCTAssertNotNil(StrictJSON.parse(String(repeating: "[", count: 100) + String(repeating: "]", count: 100)))
    }
}

// MARK: - Lock-screen answers only through recorded handles

final class QuickApprovePendingTests: XCTestCase {
    private let action = QuickApproveAction(askId: "ask_a", approveLabel: "Approve", declineLabel: "Decline", approveValue: "yes", declineValue: "no")

    func testForgedUserInfoQueuesNothing() throws {
        let store = MemoryStore()
        let pending = QuickApprovePending(store: store)
        let queue = QuickAnswerQueue(store: store)
        try pending.put(action)
        let forged: [[AnyHashable: Any]] = [
            [:],
            ["pill_qa_handle": "0123456789abcdef0123456789abcdef"],
            ["pill_qa_handle": "not-a-handle"],
            ["ask_id": "ask_a", "approve_value": "yes", "decline_value": "no"],
            ["ask_id": "ask_a", "approve_value": "yes", "deep_link": "pill://inbox/ask_a"],
        ]
        for info in forged {
            let outcome = QuickApproveAnswer.answer(userInfo: info, approve: true, pending: pending, queue: queue)
            guard case .open = outcome else { return XCTFail("forged userInfo answered: \(info)") }
        }
        XCTAssertEqual(queue.all(), [])
        XCTAssertEqual(pending.all().count, 1, "a forged notification must not use up a real handle")
        // The deep link of a forged notification is only where the app opens, never an answer.
        let opened = QuickApproveAnswer.answer(userInfo: ["deep_link": "pill://inbox/ask_a"], approve: true, pending: pending, queue: queue)
        XCTAssertEqual(opened, .open("pill://inbox/ask_a"))
    }

    func testAValidHandleQueuesExactlyOnce() throws {
        let store = MemoryStore()
        let pending = QuickApprovePending(store: store)
        let queue = QuickAnswerQueue(store: store)
        let handle = try pending.put(action)
        XCTAssertTrue(QuickApprovePending.isHandle(handle))
        let info: [AnyHashable: Any] = ["pill_qa_handle": handle, "ask_id": "ask_forged", "approve_value": "rm -rf"]
        XCTAssertEqual(QuickApproveAnswer.answer(userInfo: info, approve: false, pending: pending, queue: queue),
                       .queued(askId: "ask_a", value: "no"))
        XCTAssertEqual(queue.all().map(\.askId), ["ask_a"])
        XCTAssertEqual(queue.all().map(\.value), ["no"])
        // A second use of the same handle answers nothing.
        guard case .open = QuickApproveAnswer.answer(userInfo: info, approve: true, pending: pending, queue: queue) else {
            return XCTFail("a handle answered twice")
        }
        XCTAssertEqual(queue.all().map(\.value), ["no"])
    }

    func testEvictionAtFiftyAndAgeLimit() throws {
        var clock = Date(timeIntervalSince1970: 1_000_000)
        let store = MemoryStore()
        let pending = QuickApprovePending(store: store, now: { clock })
        var handles: [String] = []
        for i in 0..<55 {
            handles.append(try pending.put(QuickApproveAction(askId: "ask_\(i)", approveLabel: "A", declineLabel: "D", approveValue: "y", declineValue: "n")))
        }
        XCTAssertEqual(pending.all().count, 50)
        XCTAssertEqual(pending.all().first?.askId, "ask_5")
        XCTAssertNil(pending.take(handle: handles[0]), "the oldest are evicted")
        XCTAssertEqual(pending.take(handle: handles[54])?.askId, "ask_54")
        clock = clock.addingTimeInterval(QuickApprovePending.maxAge + 1)
        XCTAssertNil(pending.take(handle: handles[53]), "older than seven days")
        XCTAssertEqual(pending.all(), [])
    }

    func testRecordingPutsOnlyTheHandleInUserInfo() throws {
        let store = MemoryStore()
        let pending = QuickApprovePending(store: store)
        let ask = try XCTUnwrap(PushPayloadV1.parse(try loadVectors().vectors[0].plaintext))
        let shown = PushPresentation.make(ask).recordingQuickApprove(in: pending)
        XCTAssertNil(shown.quickApprove)
        XCTAssertEqual(shown.categoryIdentifier, "PILL_ASK_APPROVAL")
        let handle = try XCTUnwrap(shown.userInfo["pill_qa_handle"])
        XCTAssertEqual(Set(shown.userInfo.keys), ["id", "kind", "deep_link", "collapse_id", "pill_qa_handle"])
        XCTAssertEqual(pending.take(handle: handle)?.askId, "ask_01M9V5TESTASK00000000000001")
    }

    func testAFailedQueueWriteClaimsNothing() throws {
        let pending = QuickApprovePending(store: MemoryStore())
        let handle = try pending.put(action)
        let outcome = QuickApproveAnswer.answer(userInfo: ["pill_qa_handle": handle], approve: true, pending: pending, queue: QuickAnswerQueue(store: FailingStore()))
        XCTAssertEqual(outcome, .open("pill://inbox/ask_a"))
    }
}

/// A store whose writes all fail.
final class FailingStore: SecureStore {
    func data(for key: String) throws -> Data? { nil }
    func set(_ data: Data, for key: String) throws { throw SecureStoreError.status(-1) }
    func delete(_ key: String) throws { throw SecureStoreError.status(-1) }
}

// MARK: - Pushes as they arrive: the paired-hub check, alert and silent

final class PushInboxTests: XCTestCase {
    private func paired(_ v: Vector) throws -> MemoryStore {
        let store = MemoryStore()
        try store.set(try b64(v.device_sk), for: PillKeys.pushSk)
        try store.set(v.hub_id, for: PillKeys.pushHubId)
        try store.set(v.device_id, for: PillKeys.pushDeviceId)
        return store
    }

    private func userInfo(_ v: Vector, h: String?, silent: Bool = false) -> [AnyHashable: Any] {
        var pill: [String: Any] = ["v": 1, "ct": v.ct]
        if let h { pill["h"] = h }
        let aps: [String: Any] = silent
            ? ["content-available": 1]
            : ["mutable-content": 1, "alert": ["title": "Pill", "body": "New notification"], "sound": "default"]
        return ["aps": aps, "pill": pill]
    }

    func testAlertFromThePairedHubOpens() throws {
        let v = try loadVectors().vectors[0]
        let decision = PushInbox.decision(for: userInfo(v, h: v.hub_id), store: try paired(v))
        XCTAssertEqual(decision, .show(PushPresentation.make(try XCTUnwrap(PushPayloadV1.parse(v.plaintext)))))
    }

    func testUnknownOrMissingHubIsTheFallback() throws {
        let v = try loadVectors().vectors[0]
        let store = try paired(v)
        XCTAssertEqual(PushInbox.decision(for: userInfo(v, h: "zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz"), store: store), .fallback)
        XCTAssertEqual(PushInbox.decision(for: userInfo(v, h: nil), store: store), .fallback)
        XCTAssertEqual(PushInbox.decision(for: ["ct": v.ct], store: store), .fallback)
        XCTAssertEqual(PushInbox.decision(for: userInfo(v, h: v.hub_id), store: MemoryStore()), .fallback, "not paired")
    }

    func testSilentDismissFromThePairedHub() throws {
        let v = try XCTUnwrap(try loadVectors().vectors.first { $0.name == "dismiss" })
        let store = try paired(v)
        let dismiss = try XCTUnwrap(PushInbox.silentDismiss(for: userInfo(v, h: v.hub_id, silent: true), store: store))
        XCTAssertEqual(dismiss.collapseId, "ask:ask_01M9V5TESTASK00000000000001")
        XCTAssertEqual(dismiss.badge, 0)
    }

    func testSilentPushFromAnUnknownHubIsIgnored() throws {
        let v = try XCTUnwrap(try loadVectors().vectors.first { $0.name == "dismiss" })
        let store = try paired(v)
        XCTAssertNil(PushInbox.silentDismiss(for: userInfo(v, h: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", silent: true), store: store))
        XCTAssertNil(PushInbox.silentDismiss(for: userInfo(v, h: nil, silent: true), store: store))
        // A silent push that is not a dismiss does nothing either.
        let ask = try loadVectors().vectors[0]
        XCTAssertNil(PushInbox.silentDismiss(for: userInfo(ask, h: ask.hub_id, silent: true), store: try paired(ask)))
    }

    func testOnlyThePairedHubsPushWakesThePage() throws {
        let v = try loadVectors().vectors[0]
        let store = try paired(v)
        XCTAssertTrue(PushInbox.isFromPairedHub(userInfo(v, h: v.hub_id, silent: true), store: store))
        XCTAssertTrue(PushInbox.isFromPairedHub(userInfo(v, h: v.hub_id), store: store))
        XCTAssertFalse(PushInbox.isFromPairedHub(userInfo(v, h: "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", silent: true), store: store))
        XCTAssertFalse(PushInbox.isFromPairedHub(userInfo(v, h: nil, silent: true), store: store))
        XCTAssertFalse(PushInbox.isFromPairedHub(["aps": ["content-available": 1]], store: store))
        XCTAssertFalse(PushInbox.isFromPairedHub(userInfo(v, h: v.hub_id, silent: true), store: MemoryStore()), "not paired")
        let unpaired = MemoryStore()
        try unpaired.set("", for: PillKeys.pushHubId)
        XCTAssertFalse(PushInbox.isFromPairedHub(userInfo(v, h: "", silent: true), store: unpaired))
    }
}

// MARK: - Two writers in one process

final class ConcurrencyTests: XCTestCase {
    func testTwoQueuesAppendingConcurrentlyLoseNothing() {
        let store = MemoryStore()
        let queues = [QuickAnswerQueue(store: store), QuickAnswerQueue(store: store)]
        DispatchQueue.concurrentPerform(iterations: 40) { i in
            _ = try? queues[i % 2].append(askId: "ask_\(i)", value: "yes")
        }
        XCTAssertEqual(Set(queues[0].all().map(\.askId)), Set((0..<40).map { "ask_\($0)" }))
    }

    func testAppendingWhileTakingLosesNothing() {
        let store = MemoryStore()
        let queues = [QuickAnswerQueue(store: store), QuickAnswerQueue(store: store)]
        let taken = NSLock()
        var got: [String] = []
        DispatchQueue.concurrentPerform(iterations: 64) { i in
            if i % 4 == 3 {
                let answers = (try? queues[1].take()) ?? []
                taken.lock()
                got += answers.map(\.askId)
                taken.unlock()
            } else {
                _ = try? queues[0].append(askId: "ask_\(i)", value: "yes")
            }
        }
        got += ((try? queues[0].take()) ?? []).map(\.askId)
        let appended = (0..<64).filter { $0 % 4 != 3 }.map { "ask_\($0)" }
        XCTAssertEqual(got.sorted(), appended.sorted())
    }

    func testTwoPendingStoresLoseNothing() throws {
        let store = MemoryStore()
        let stores = [QuickApprovePending(store: store), QuickApprovePending(store: store)]
        let lock = NSLock()
        var handles: [String] = []
        DispatchQueue.concurrentPerform(iterations: 40) { i in
            let action = QuickApproveAction(askId: "ask_\(i)", approveLabel: "A", declineLabel: "D", approveValue: "y", declineValue: "n")
            if let handle = try? stores[i % 2].put(action) {
                lock.lock()
                handles.append(handle)
                lock.unlock()
            }
        }
        XCTAssertEqual(handles.count, 40)
        XCTAssertEqual(stores[0].all().count, 40)
        XCTAssertEqual(Set(handles.compactMap { stores[1].take(handle: $0)?.askId }).count, 40)
    }
}

// MARK: - Share caps

final class PendingShareCapTests: XCTestCase {
    func testTextIsCutAndALongLinkDropped() {
        let long = String(repeating: "a", count: 100_001)
        let share = PendingShare(title: "t", text: long, url: "https://example.com/" + long).capped()
        XCTAssertEqual(share.text?.utf16.count, 100_000)
        XCTAssertNil(share.url)
        XCTAssertEqual(share.title, "t")
        let fits = PendingShare(text: "hi", url: "https://example.com").capped()
        XCTAssertEqual(fits, PendingShare(text: "hi", url: "https://example.com"))
    }

    func testACutNeverSplitsASurrogatePair() {
        let text = String(repeating: "a", count: 99_999) + "🚀🚀"
        let cut = PendingShare(text: text).capped().text
        XCTAssertEqual(cut?.utf16.count, 99_999)
        XCTAssertEqual(cut, String(repeating: "a", count: 99_999))
    }
}
