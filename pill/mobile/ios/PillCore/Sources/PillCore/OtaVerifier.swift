// The in-app UI update's check, on the device: a release manifest is taken only when the release root this build pins
// signed its exact bytes. It is the same check, in the same order, as `pill/crates/release` (`trust.rs`, `root.rs`,
// `sshsig.rs`, `webauthn.rs`, `version.rs`), which is the reference; `OtaVerifier.kt` is Android's. Wiki:
// architecture/mobile-app/signed-ui-ota.
//
// Pure: no network, no files, no clock of its own. Text is read as bytes throughout: Swift takes "\r\n" for one
// character, and a signature's layout is checked byte for byte.

import Foundation
#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif

/// Why an update was refused, by the codes `pill_release::Error::code` gives, and the app's own few.
public struct OtaError: Error, Equatable {
    public enum Code: String {
        case malformed
        case badSignature = "bad_signature"
        case unknownKey = "unknown_key"
        case revokedKey = "revoked_key"
        case expired
        case staleSeq = "stale_seq"
        case wrongChannel = "wrong_channel"
        case needsNewerRoot = "needs_newer_root"
        case hashMismatch = "hash_mismatch"
        case sizeMismatch = "size_mismatch"
        case io
        // The app's own.
        case network
        case badURL = "bad_url"
        case badBundle = "bad_bundle"
        case bundledVersionUnknown = "bundled_version_unknown"
    }

    public let code: Code
    public let detail: String

    public init(_ code: Code, _ detail: String) {
        self.code = code
        self.detail = detail
    }
}

// MARK: - Versions

/// A version as releases name them, read and ordered as `version.rs` does.
public struct OtaVersion: Equatable, Comparable {
    public let major: UInt64
    public let minor: UInt64
    public let patch: UInt64
    public let pre: [String]

    /// `MAJOR.MINOR.PATCH`, an optional leading `v`, `-pre` and `+build` (checked, then dropped); nil for anything else.
    public static func parse(_ given: String) -> OtaVersion? {
        var text = given.trimmingCharacters(in: .whitespacesAndNewlines)[...]
        if text.hasPrefix("v") { text = text.dropFirst() }
        if let plus = text.firstIndex(of: "+") {
            guard identifiers(text[text.index(after: plus)...]) != nil else { return nil }
            text = text[..<plus]
        }
        var pre: [String] = []
        if let dash = text.firstIndex(of: "-") {
            guard let ids = identifiers(text[text.index(after: dash)...]), !ids.contains(where: leadingZero) else { return nil }
            pre = ids
            text = text[..<dash]
        }
        let parts = text.split(separator: ".", omittingEmptySubsequences: false)
        guard parts.count == 3 else { return nil }
        let numbers = parts.compactMap { digits($0) ? UInt64($0) : nil }
        guard numbers.count == 3 else { return nil }
        return OtaVersion(major: numbers[0], minor: numbers[1], patch: numbers[2], pre: pre)
    }

    /// The installed app's own version, `MAJOR.MINOR.PATCH` alone: a store version may leave out its last parts (`1.0`),
    /// and a pre-release suffix does not count.
    public static func parseNative(_ text: String) -> OtaVersion? {
        let core = text.trimmingCharacters(in: .whitespacesAndNewlines).prefix { $0 != "-" && $0 != "+" }
        var parts = core.split(separator: ".", omittingEmptySubsequences: false)
        guard (1...3).contains(parts.count) else { return nil }
        while parts.count < 3 { parts.append("0") }
        let numbers = parts.compactMap { digits($0) ? UInt64($0) : nil }
        guard numbers.count == 3 else { return nil }
        return OtaVersion(major: numbers[0], minor: numbers[1], patch: numbers[2], pre: [])
    }

    /// A release's least app version: exactly `MAJOR.MINOR.PATCH`, with nothing around it.
    static func parseFloor(_ text: String) -> OtaVersion? {
        guard text.utf8.allSatisfy({ (0x30...0x39).contains($0) || $0 == 0x2e }) else { return nil }
        return parse(text)
    }

    /// As a release's files are named by it.
    public var text: String { "\(major).\(minor).\(patch)" + (pre.isEmpty ? "" : "-" + pre.joined(separator: ".")) }

    /// Whether an app of this version runs what asks for `floor`: `MAJOR.MINOR.PATCH` alone.
    public func meets(floor: OtaVersion) -> Bool {
        (major, minor, patch) >= (floor.major, floor.minor, floor.patch)
    }

    public static func < (a: OtaVersion, b: OtaVersion) -> Bool {
        if (a.major, a.minor, a.patch) != (b.major, b.minor, b.patch) {
            return (a.major, a.minor, a.patch) < (b.major, b.minor, b.patch)
        }
        // A pre-release is below its release.
        if a.pre.isEmpty || b.pre.isEmpty { return !a.pre.isEmpty && b.pre.isEmpty }
        for (x, y) in zip(a.pre, b.pre) where x != y {
            switch (UInt64(x), UInt64(y)) {
            case let (m?, n?): return m < n
            case (_?, nil): return true
            case (nil, _?): return false
            case (nil, nil): return x.utf8.lexicographicallyPrecedes(y.utf8)
            }
        }
        return a.pre.count < b.pre.count
    }

    private static func digits(_ text: Substring) -> Bool {
        !text.isEmpty && text.utf8.allSatisfy { (0x30...0x39).contains($0) }
    }

    private static func identifiers(_ text: Substring) -> [String]? {
        let ids = text.split(separator: ".", omittingEmptySubsequences: false)
        let good = ids.allSatisfy { id in
            !id.isEmpty && id.utf8.allSatisfy { (0x30...0x39).contains($0) || (0x41...0x5a).contains($0) || (0x61...0x7a).contains($0) || $0 == 0x2d }
        }
        return good ? ids.map(String.init) : nil
    }

    private static func leadingZero(_ id: String) -> Bool {
        id.utf8.count > 1 && id.hasPrefix("0") && digits(id[...])
    }
}

// MARK: - Bytes

enum OtaBytes {
    static let nul = Data([0])

    static func join(_ parts: Data...) -> Data { parts.reduce(into: Data()) { $0.append($1) } }

    static func sha256(_ data: Data) -> Data { Data(SHA256.hash(data: data)) }

    static func hex(_ data: Data) -> String {
        let digits = Array("0123456789abcdef".utf8)
        return String(decoding: data.flatMap { [digits[Int($0 >> 4)], digits[Int($0 & 15)]] }, as: UTF8.self)
    }

    static func isSha256(_ text: String) -> Bool {
        text.utf8.count == 64 && text.utf8.allSatisfy { (0x30...0x39).contains($0) || (0x61...0x66).contains($0) }
    }

    /// Standard base64 in its one encoding: padded, no stray bits, nothing else in it.
    static func base64(_ text: [UInt8]) -> Data? {
        guard let data = Data(base64Encoded: Data(text)), Array(data.base64EncodedString().utf8) == text else { return nil }
        return data
    }

    static func isSpace(_ c: UInt8) -> Bool { c == 0x20 || (0x09...0x0d).contains(c) }

    static func trimmed(_ text: [UInt8]) -> [UInt8] {
        guard let first = text.firstIndex(where: { !isSpace($0) }), let last = text.lastIndex(where: { !isSpace($0) }) else { return [] }
        return Array(text[first...last])
    }

    /// `SHA256:…`, as `ssh-keygen -l` shows a key.
    static func fingerprint(_ data: Data) -> String {
        "SHA256:" + sha256(data).base64EncodedString().replacingOccurrences(of: "=", with: "")
    }

    static func sshString(_ bytes: Data) -> Data {
        let n = UInt32(bytes.count)
        let length: [UInt8] = [UInt8(n >> 24), UInt8(n >> 16 & 255), UInt8(n >> 8 & 255), UInt8(n & 255)]
        return join(Data(length), bytes)
    }
}

/// Reads SSH's wire form.
private struct SSHReader {
    private let bytes: [UInt8]
    private var at = 0

    init(_ data: Data) { bytes = [UInt8](data) }

    var isAtEnd: Bool { at == bytes.count }

    mutating func take(_ n: Int) throws -> Data {
        guard n <= bytes.count - at else { throw OtaError(.malformed, "cut short") }
        defer { at += n }
        return Data(bytes[at..<(at + n)])
    }

    mutating func u32() throws -> UInt32 {
        try take(4).reduce(0) { $0 << 8 | UInt32($1) }
    }

    mutating func string() throws -> Data {
        try take(Int(u32()))
    }

    mutating func text() throws -> String {
        let data = try string()
        let text = String(decoding: data, as: UTF8.self)
        guard Data(text.utf8) == data else { throw OtaError(.malformed, "not text") }
        return text
    }
}

// MARK: - Keys

/// A release key a root names, of one of the three kinds releases are signed with.
public enum OtaKey: Equatable {
    case ed25519(Data)
    /// A YubiKey's, with its FIDO application.
    case skEd25519(Data, application: String)
    case webauthn(rpId: String, spki: Data)

    static let ed25519Kind = "ssh-ed25519"
    static let skKind = "sk-ssh-ed25519@openssh.com"
    static let webauthnKind = "webauthn-es256"

    /// A root's line.
    static func parse(line: String) throws -> OtaKey {
        let bytes = Array(line.utf8)
        let words = bytes.split(whereSeparator: OtaBytes.isSpace).map(Array.init)
        guard let kind = words.first else { throw OtaError(.malformed, "an empty key") }
        if kind == Array(webauthnKind.utf8) {
            // One way of writing it alone: single spaces, nothing around.
            let exact = bytes.split(separator: 0x20, omittingEmptySubsequences: false).map(Array.init)
            guard exact.count == 3 || exact.count == 4, exact[0] == kind else { throw OtaError(.malformed, "not a WebAuthn key's line") }
            let rpId = String(decoding: exact[1], as: UTF8.self)
            guard OtaWebAuthn.validRpId(rpId) else { throw OtaError(.malformed, "a WebAuthn key's rp_id is not a lowercase host name") }
            guard let spki = OtaBytes.base64(exact[2]) else { throw OtaError(.malformed, "a WebAuthn key's base64") }
            _ = try OtaWebAuthn.publicKey(spki)
            if exact.count == 4 {
                guard let id = try? Base64URL.decode(String(decoding: exact[3], as: UTF8.self)), (1...1024).contains(id.count) else {
                    throw OtaError(.malformed, "a WebAuthn key's credential id")
                }
            }
            return .webauthn(rpId: rpId, spki: spki)
        }
        guard words.count >= 2, let blob = OtaBytes.base64(words[1]) else { throw OtaError(.malformed, "a public key's base64") }
        let key = try parse(blob: blob)
        guard Array(key.kind.utf8) == kind else { throw OtaError(.malformed, "a key said to be another kind") }
        return key
    }

    static func parse(blob: Data) throws -> OtaKey {
        var r = SSHReader(blob)
        let kind = try r.string()
        let key: OtaKey
        if kind == Data(ed25519Kind.utf8) {
            key = .ed25519(try r.string())
        } else if kind == Data(skKind.utf8) {
            key = .skEd25519(try r.string(), application: try r.text())
        } else {
            throw OtaError(.malformed, "a kind of key that is not taken")
        }
        guard key.raw.count == 32 else { throw OtaError(.malformed, "an Ed25519 key that is not 32 bytes") }
        guard r.isAtEnd else { throw OtaError(.malformed, "bytes after a public key") }
        return key
    }

    var kind: String {
        switch self {
        case .ed25519: return Self.ed25519Kind
        case .skEd25519: return Self.skKind
        case .webauthn: return Self.webauthnKind
        }
    }

    /// The key itself: 32 bytes of Ed25519, or a P-256 key's SubjectPublicKeyInfo.
    var raw: Data {
        switch self {
        case .ed25519(let key), .skEd25519(let key, _), .webauthn(_, let key): return key
        }
    }

    /// What a root revokes.
    public var fingerprint: String {
        switch self {
        case .ed25519(let key):
            return OtaBytes.fingerprint(OtaBytes.join(OtaBytes.sshString(Data(kind.utf8)), OtaBytes.sshString(key)))
        case .skEd25519(let key, let application):
            return OtaBytes.fingerprint(OtaBytes.join(OtaBytes.sshString(Data(kind.utf8)), OtaBytes.sshString(key), OtaBytes.sshString(Data(application.utf8))))
        case .webauthn(let rpId, let spki):
            return OtaBytes.fingerprint(OtaBytes.join(Data(kind.utf8), OtaBytes.nul, Data(rpId.utf8), OtaBytes.nul, spki))
        }
    }
}

// MARK: - The root

/// `root.json`: the keys a channel's releases are signed with. Baked into the build, one channel's alone.
public struct OtaRoot {
    public struct Key {
        public let id: String
        public let key: OtaKey
        public let requireUV: Bool
    }

    public let version: UInt64
    public let threshold: Int
    public let keys: [Key]
    public let revoked: Set<String>
    /// Test keys': never what an app trusts.
    public let isTest: Bool

    public static func parse(_ data: Data) throws -> OtaRoot {
        guard case .object(let root)? = StrictJSON.parse(data, uniqueKeys: true) else { throw OtaError(.malformed, "root.json is not JSON") }
        guard root["schema"]?.whole == 1 else { throw OtaError(.malformed, "a root of another shape") }
        guard let version = root["root_version"]?.whole, let threshold = root["threshold"]?.whole, case .array(let lines)? = root["keys"] else {
            throw OtaError(.malformed, "root.json lacks a field")
        }
        let keys = try lines.map { line -> Key in
            guard case .object(let said) = line, let id = said["id"]?.string, let key = said["key"]?.string else { throw OtaError(.malformed, "a root's key lacks a field") }
            return Key(id: id, key: try OtaKey.parse(line: key), requireUV: try said["require_uv"].flag(or: false))
        }
        guard threshold >= 1, threshold <= UInt64(keys.count) else { throw OtaError(.malformed, "a threshold no signatures could meet") }
        // One key named twice would count twice towards the threshold.
        guard Set(keys.map(\.id)).count == keys.count, Set(keys.map(\.key.fingerprint)).count == keys.count else { throw OtaError(.malformed, "a key named twice") }
        var revoked: Set<String> = []
        if let said = root["revoked"] {
            guard case .array(let prints) = said else { throw OtaError(.malformed, "a root's revoked list") }
            for print in prints {
                guard let text = print.string else { throw OtaError(.malformed, "a root's revoked list") }
                revoked.insert(text)
            }
        }
        return OtaRoot(version: version, threshold: Int(threshold), keys: keys, revoked: revoked, isTest: try root["test"].flag(or: false))
    }

    /// Stops unless at least `threshold` of this root's keys signed `message` under `namespace`, none of them revoked.
    public func check(_ message: Data, namespace: String, signatures: [[UInt8]]) throws {
        var signed: Set<String> = []
        var last: OtaError?
        for armored in signatures {
            do {
                let signature = try OtaSignature.parse(armored)
                let print = signature.key.fingerprint
                guard !revoked.contains(print) else { throw OtaError(.revokedKey, print) }
                guard let key = keys.first(where: { $0.key == signature.key }) else { throw OtaError(.unknownKey, print) }
                try signature.verify(message, namespace: namespace, requireUV: key.requireUV)
                signed.insert(key.id)
            } catch let error as OtaError {
                last = error
            }
        }
        guard signed.count >= threshold else {
            throw last ?? OtaError(.badSignature, "\(signed.count) of \(threshold) signatures needed")
        }
    }
}

private extension JSONValue {
    /// A whole number, 0 to 2^53 - 1: past that a double no longer tells two apart.
    var whole: UInt64? {
        guard case .number(let n) = self, n >= 0, n <= 9_007_199_254_740_991, n == n.rounded(.towardZero) else { return nil }
        return UInt64(n)
    }
}

private extension Optional where Wrapped == JSONValue {
    func flag(or missing: Bool) throws -> Bool {
        switch self {
        case nil: return missing
        case .bool(let value)?: return value
        default: throw OtaError(.malformed, "a flag that is not true or false")
        }
    }

    /// Text, or nil when it is left out (or null).
    func text() throws -> String? {
        switch self {
        case nil, .null?: return nil
        case .string(let value)?: return value
        default: throw OtaError(.malformed, "a field that is not text")
        }
    }
}

// MARK: - Signatures

/// An armored signature of either kind, told by its first line.
enum OtaSignature {
    case ssh(SSHSignature)
    case webauthn(OtaWebAuthn)

    static func parse(_ armored: [UInt8]) throws -> OtaSignature {
        armored.starts(with: OtaWebAuthn.begin) ? .webauthn(try OtaWebAuthn(armored: armored)) : .ssh(try SSHSignature(armored: armored))
    }

    var key: OtaKey {
        switch self {
        case .ssh(let sig): return sig.key
        case .webauthn(let sig): return .webauthn(rpId: sig.rpId, spki: sig.spki)
        }
    }

    func verify(_ message: Data, namespace: String, requireUV: Bool) throws {
        switch self {
        case .ssh(let sig): try sig.verify(message, namespace: namespace, requireUV: requireUV)
        case .webauthn(let sig): try sig.verify(message, namespace: namespace, requireUV: requireUV)
        }
    }

    /// The armored signatures in a `.sig` file, each exactly as its bytes are there; what is around them, and one not
    /// closed, is left out.
    static func split(_ file: Data) -> [[UInt8]] {
        let bytes = [UInt8](file)
        let kinds = [(SSHSignature.begin, SSHSignature.end), (OtaWebAuthn.begin, OtaWebAuthn.end)]
        var out: [[UInt8]] = []
        var open: (from: Int, end: [UInt8])?
        var at = 0
        while at < bytes.count {
            let next = (bytes[at...].firstIndex(of: 0x0a) ?? bytes.count - 1) + 1
            let line = bytes[at..<next]
            if let kind = kinds.first(where: { line.starts(with: $0.0) }) { open = (at, kind.1) }
            if let started = open, line.starts(with: started.end) {
                out.append(Array(bytes[started.from..<next]))
                open = nil
            }
            at = next
        }
        return out
    }
}

/// The FIDO flags: a touch, and a PIN (or a fingerprint).
private let userPresent: UInt8 = 0x01
private let userVerified: UInt8 = 0x04

private func checkFlags(_ flags: UInt8, requireUV: Bool) throws {
    guard flags & userPresent != 0 else { throw OtaError(.badSignature, "the YubiKey was not touched for this signature") }
    guard !requireUV || flags & userVerified != 0 else { throw OtaError(.badSignature, "the YubiKey's PIN was not given for this signature") }
}

/// An SSH signature (OpenSSH's `PROTOCOL.sshsig`), by a plain Ed25519 key or a YubiKey's.
struct SSHSignature {
    static let begin = Array("-----BEGIN SSH SIGNATURE-----".utf8)
    static let end = Array("-----END SSH SIGNATURE-----".utf8)
    private static let magic = Data("SSHSIG".utf8)

    let key: OtaKey
    let namespace: String
    private let hash: String
    private let signature: Data
    /// A YubiKey's flags, and its counter as it is signed over.
    private let sk: (flags: UInt8, counter: Data)?

    init(armored: [UInt8]) throws {
        let text = OtaBytes.trimmed(armored)
        guard text.count >= Self.begin.count + Self.end.count, text.starts(with: Self.begin), text.suffix(Self.end.count).elementsEqual(Self.end) else {
            throw OtaError(.malformed, "not an SSH signature")
        }
        let body = text[Self.begin.count..<(text.count - Self.end.count)].filter { !OtaBytes.isSpace($0) }
        guard let blob = OtaBytes.base64(Array(body)) else { throw OtaError(.malformed, "a signature's base64") }
        var r = SSHReader(blob)
        guard try r.take(6) == Self.magic else { throw OtaError(.malformed, "an SSH signature without its SSHSIG mark") }
        guard try r.u32() == 1 else { throw OtaError(.malformed, "an SSH signature of a version other than 1") }
        key = try OtaKey.parse(blob: try r.string())
        namespace = try r.text()
        // Signed over as empty: anything here is outside the signature.
        guard try r.string().isEmpty else { throw OtaError(.malformed, "an SSH signature with its reserved field filled") }
        hash = try r.text()
        guard hash == "sha256" || hash == "sha512" else { throw OtaError(.malformed, "a hash that is not taken") }
        var s = SSHReader(try r.string())
        guard try s.string() == Data(key.kind.utf8) else { throw OtaError(.malformed, "a signature whose kind is not its key's") }
        signature = try s.string()
        if case .skEd25519 = key {
            sk = (try s.take(1)[0], try s.take(4))
        } else {
            sk = nil
        }
        guard r.isAtEnd, s.isAtEnd else { throw OtaError(.malformed, "bytes after a signature") }
    }

    /// Whether its own key made it, over `message` under `namespace`. Whether that key is trusted is `OtaRoot.check`'s.
    func verify(_ message: Data, namespace: String, requireUV: Bool) throws {
        guard self.namespace == namespace else { throw OtaError(.badSignature, "signed for another use") }
        let digest = hash == "sha256" ? OtaBytes.sha256(message) : Data(SHA512.hash(data: message))
        let signed = OtaBytes.join(
            Self.magic, OtaBytes.sshString(Data(namespace.utf8)), OtaBytes.sshString(Data()), OtaBytes.sshString(Data(hash.utf8)), OtaBytes.sshString(digest)
        )
        var over = signed
        if case .skEd25519(_, let application) = key, let sk {
            try checkFlags(sk.flags, requireUV: requireUV)
            over = OtaBytes.join(OtaBytes.sha256(Data(application.utf8)), Data([sk.flags]), sk.counter, OtaBytes.sha256(signed))
        }
        // The reference also refuses small-order points (`verify_strict`); no key a root names is one.
        guard signature.count == 64, let ed = try? Curve25519.Signing.PublicKey(rawRepresentation: key.raw), ed.isValidSignature(signature, for: over) else {
            throw OtaError(.badSignature, "the signature does not match")
        }
    }
}

/// A YubiKey's ES256 signature made in a browser (`webauthn.rs`). What it signs is `authenticatorData ||
/// SHA256(clientDataJSON)`; the message is bound to it by the challenge in `clientDataJSON`.
struct OtaWebAuthn {
    static let begin = Array("-----BEGIN PILL WEBAUTHN SIGNATURE-----".utf8)
    static let end = Array("-----END PILL WEBAUTHN SIGNATURE-----".utf8)
    private static let challengeDomain = Data("pill-webauthn-v1\0".utf8)
    /// A P-256 key's SubjectPublicKeyInfo, all but its point (`04 || X || Y`).
    private static let spkiPrefix = Data([
        0x30, 0x59, 0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07, 0x03, 0x42, 0x00,
    ])
    private static let partMax = 4096

    let namespace: String
    let rpId: String
    let spki: Data
    private let authenticatorData: Data
    private let clientData: Data
    private let signature: Data

    /// Only the one layout is taken: every line, in order, once, and nothing before or after.
    init(armored: [UInt8]) throws {
        let not = OtaError(.malformed, "not a WebAuthn signature in its one layout")
        guard armored.count <= 3 * Self.partMax * 4 / 3 + 1024 else { throw OtaError(.malformed, "a WebAuthn signature too long to be one") }
        let lines = armored.split(separator: 0x0a, omittingEmptySubsequences: false).map(Array.init)
        guard lines.count == 11, lines[0] == Self.begin, lines[1] == Array("v=1".utf8), lines[2] == Array("alg=ES256".utf8), lines[9] == Self.end, lines[10].isEmpty else { throw not }
        func value(_ line: [UInt8], _ name: String) throws -> [UInt8] {
            guard line.starts(with: Array(name.utf8)) else { throw not }
            return Array(line.dropFirst(name.utf8.count))
        }
        func part(_ line: [UInt8], _ name: String) throws -> Data {
            guard let data = try? Base64URL.decode(String(decoding: try value(line, name), as: UTF8.self)), (1...Self.partMax).contains(data.count) else {
                throw OtaError(.malformed, "a WebAuthn signature's `\(name)`")
            }
            return data
        }
        let (ns, rp) = (try value(lines[3], "ns="), try value(lines[4], "rp="))
        namespace = String(decoding: ns, as: UTF8.self)
        rpId = String(decoding: rp, as: UTF8.self)
        guard !ns.isEmpty, ns.allSatisfy({ (0x21...0x7e).contains($0) }), Self.validRpId(rpId) else { throw not }
        guard let key = OtaBytes.base64(try value(lines[5], "pub=")) else { throw OtaError(.malformed, "a WebAuthn signature's key") }
        _ = try Self.publicKey(key)
        spki = key
        authenticatorData = try part(lines[6], "auth=")
        clientData = try part(lines[7], "client=")
        signature = try part(lines[8], "sig=")
    }

    /// Lowercase ASCII letters, digits, `.` and `-`, neither first nor last a mark.
    static func validRpId(_ text: String) -> Bool {
        func word(_ c: UInt8) -> Bool { (0x61...0x7a).contains(c) || (0x30...0x39).contains(c) }
        let bytes = Array(text.utf8)
        guard let first = bytes.first, let last = bytes.last, word(first), word(last), bytes.count <= 253 else { return false }
        return bytes.allSatisfy { word($0) || $0 == 0x2e || $0 == 0x2d }
    }

    /// The key, when the SPKI is exactly an uncompressed P-256 one with its point on the curve.
    static func publicKey(_ spki: Data) throws -> P256.Signing.PublicKey {
        let bytes = Data(spki)
        guard bytes.count == 91, bytes.prefix(26) == spkiPrefix, bytes[26] == 0x04, let key = try? P256.Signing.PublicKey(x963Representation: Data(bytes[26...])) else {
            throw OtaError(.malformed, "a WebAuthn key that is not an uncompressed P-256 key")
        }
        return key
    }

    static func challenge(namespace: String, message: Data) -> String {
        Base64URL.encode(OtaBytes.sha256(OtaBytes.join(challengeDomain, Data(namespace.utf8), OtaBytes.nul, OtaBytes.sha256(message))))
    }

    func verify(_ message: Data, namespace: String, requireUV: Bool) throws {
        guard self.namespace == namespace else { throw OtaError(.badSignature, "signed for another use") }
        guard authenticatorData.count >= 37 else { throw OtaError(.badSignature, "authenticatorData is cut short") }
        guard Data(authenticatorData.prefix(32)) == OtaBytes.sha256(Data(rpId.utf8)) else { throw OtaError(.badSignature, "authenticatorData is another site's") }
        try checkFlags([UInt8](authenticatorData)[32], requireUV: requireUV)
        try checkClientData(challenge: Self.challenge(namespace: namespace, message: message))
        guard let raw = Self.rawSignature(der: [UInt8](signature)), let ecdsa = try? P256.Signing.ECDSASignature(rawRepresentation: raw) else {
            throw OtaError(.badSignature, "not a DER ECDSA signature in its one encoding")
        }
        guard try Self.publicKey(spki).isValidSignature(ecdsa, for: OtaBytes.join(authenticatorData, OtaBytes.sha256(clientData))) else {
            throw OtaError(.badSignature, "the signature does not match")
        }
    }

    private func checkClientData(challenge: String) throws {
        guard case .object(let said)? = StrictJSON.parse(clientData, uniqueKeys: true) else { throw OtaError(.badSignature, "clientDataJSON does not read") }
        guard said["type"]?.string == "webauthn.get" else { throw OtaError(.badSignature, "clientDataJSON is not a `webauthn.get`") }
        guard said["origin"]?.string == "https://\(rpId)" else { throw OtaError(.badSignature, "it was not made on https://\(rpId)") }
        guard said["challenge"]?.string == challenge else { throw OtaError(.badSignature, "it was made for something else (another challenge)") }
        switch said["crossOrigin"] {
        case nil, .bool(false)?: break
        default: throw OtaError(.badSignature, "it was made in a page framed by another site")
        }
    }

    /// n, the order of P-256, and half of it (rounded down), big-endian.
    private static let order: [UInt8] = [
        0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xbc, 0xe6, 0xfa, 0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
    ]
    private static let halfOrder: [UInt8] = [
        0x7f, 0xff, 0xff, 0xff, 0x80, 0x00, 0x00, 0x00, 0x7f, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff,
        0xde, 0x73, 0x7d, 0x56, 0xd3, 0x8b, 0xcf, 0x42, 0x79, 0xdc, 0xe5, 0x61, 0x7e, 0x31, 0x92, 0xa8,
    ]

    /// `r || s` of a DER signature in its one encoding, `s` made the lower of its two forms; nil for anything else.
    static func rawSignature(der: [UInt8]) -> Data? {
        // Two integers of at most 33 bytes: every length is one byte.
        guard der.count >= 8, der.count <= 72, der[0] == 0x30, Int(der[1]) == der.count - 2 else { return nil }
        var at = 2
        func integer() -> [UInt8]? {
            guard at + 2 <= der.count, der[at] == 0x02 else { return nil }
            let n = Int(der[at + 1])
            guard (1...33).contains(n), at + 2 + n <= der.count else { return nil }
            var value = Array(der[(at + 2)..<(at + 2 + n)])
            at += 2 + n
            // Never negative, and a leading zero only where the next bit would make it so.
            guard value[0] & 0x80 == 0 else { return nil }
            if value[0] == 0 {
                guard n > 1, value[1] & 0x80 != 0 else { return nil }
                value.removeFirst()
            }
            guard value.count <= 32 else { return nil }
            let padded = [UInt8](repeating: 0, count: 32 - value.count) + value
            return padded.lexicographicallyPrecedes(order) ? padded : nil
        }
        guard let r = integer(), var s = integer(), at == der.count else { return nil }
        if halfOrder.lexicographicallyPrecedes(s) {
            var borrow = 0
            for i in stride(from: 31, through: 0, by: -1) {
                let d = Int(order[i]) - Int(s[i]) - borrow
                s[i] = UInt8(d & 255)
                borrow = d < 0 ? 1 : 0
            }
        }
        return Data(r + s)
    }
}

// MARK: - The manifest

/// What the app reads of a release manifest (`manifest.rs`), once its signature is checked.
public struct OtaManifest {
    public struct Artifact: Equatable {
        public let name: String
        public let os: String
        public let arch: String
        public let kind: String
        public let sha256: String
        public let size: UInt64
        public let url: String
        public let mirrors: [String]
    }

    public let channel: String
    public let versionText: String
    public let version: OtaVersion
    public let seq: UInt64
    public let publishedAt: UInt64
    public let expiresAt: UInt64
    public let rootVersion: UInt64
    public let commit: String
    public let minNativeVersion: OtaVersion?
    public let notes: String
    public let artifacts: [Artifact]

    static func parse(_ data: Data) throws -> OtaManifest {
        guard case .object(let m)? = StrictJSON.parse(data, uniqueKeys: true) else { throw OtaError(.malformed, "the manifest is not JSON") }
        guard m["schema"]?.whole == 1 else { throw OtaError(.malformed, "a manifest of another shape") }
        guard let channel = m["channel"]?.string, let text = m["version"]?.string, let seq = m["manifest_seq"]?.whole,
              let published = m["published_at"]?.whole, let expires = m["expires_at"]?.whole, let root = m["root_version"]?.whole,
              case .array(let list)? = m["artifacts"] else { throw OtaError(.malformed, "the manifest lacks a field") }
        guard let version = OtaVersion.parse(text) else { throw OtaError(.malformed, "the manifest's version is not one") }
        var floor: OtaVersion?
        if let said = try m["min_native_version"].text() {
            guard let parsed = OtaVersion.parseFloor(said) else { throw OtaError(.malformed, "min_native_version is not a version") }
            floor = parsed
        }
        let artifacts = try list.map { item -> Artifact in
            guard case .object(let a) = item, let name = a["name"]?.string, let os = a["os"]?.string, let arch = a["arch"]?.string, let kind = a["kind"]?.string,
                  let sha = a["sha256"]?.string, let size = a["size"]?.whole, let url = a["url"]?.string else { throw OtaError(.malformed, "an artifact lacks a field") }
            guard OtaBytes.isSha256(sha) else { throw OtaError(.malformed, "an artifact's SHA-256 is not 64 lowercase hex digits") }
            guard !name.isEmpty, !name.hasPrefix("."), !name.utf8.contains(where: { $0 == 0x2f || $0 == 0x5c || $0 == 0x22 }) else { throw OtaError(.malformed, "an artifact's name is not a file's") }
            var mirrors: [String] = []
            if let said = a["mirrors"] {
                guard case .array(let all) = said else { throw OtaError(.malformed, "an artifact's mirrors") }
                mirrors = try all.map { one in
                    guard let mirror = one.string else { throw OtaError(.malformed, "an artifact's mirrors") }
                    return mirror
                }
            }
            return Artifact(name: name, os: os, arch: arch, kind: kind, sha256: sha, size: size, url: url, mirrors: mirrors)
        }
        return OtaManifest(
            channel: channel, versionText: text, version: version, seq: seq, publishedAt: published, expiresAt: expires, rootVersion: root,
            commit: try m["commit"].text() ?? "", minNativeVersion: floor, notes: try m["notes"].text() ?? "", artifacts: artifacts
        )
    }

    /// This release's web UI, for any device.
    public var webUI: Artifact? {
        artifacts.first { $0.kind == "web-ui" && $0.os == "any" && $0.arch == "any" && $0.name == "pill-web-ui-v\(version.text).zip" }
    }

    /// The notes' first heading: a release's title (`whats_new.rs`, `render_release_markdown`).
    public var headline: String? {
        let first = notes.split(whereSeparator: \.isNewline).first.map(String.init) ?? ""
        guard first.hasPrefix("## ") else { return nil }
        let title = first.dropFirst(3).trimmingCharacters(in: .whitespaces)
        return title.isEmpty ? nil : title
    }
}

public enum OtaVerifier {
    /// What a release manifest is signed under: a signature made for anything else never passes for one.
    public static let namespace = "pill-release"

    /// The manifest, and its bytes' SHA-256, when it may be taken: signed by `root`, of `channel`, of a root this build
    /// holds, not past its expiry, and neither older than the newest one taken nor another at the same sequence.
    public static func verify(
        manifest bytes: Data, signature: Data, root: OtaRoot, channel: String, now: UInt64, seenSeq: UInt64 = 0, seenSha256: String = ""
    ) throws -> (manifest: OtaManifest, sha256: String) {
        try root.check(bytes, namespace: namespace, signatures: OtaSignature.split(signature))
        let manifest = try OtaManifest.parse(bytes)
        guard manifest.channel == channel else { throw OtaError(.wrongChannel, "the manifest is for another channel") }
        guard manifest.rootVersion <= root.version else { throw OtaError(.needsNewerRoot, "the manifest needs root \(manifest.rootVersion)") }
        guard now < manifest.expiresAt else { throw OtaError(.expired, "the manifest expired at \(manifest.expiresAt)") }
        let digest = OtaBytes.hex(OtaBytes.sha256(bytes))
        guard manifest.seq >= seenSeq, manifest.seq != seenSeq || seenSeq == 0 || digest == seenSha256 else {
            throw OtaError(.staleSeq, "sequence \(manifest.seq), and \(seenSeq) was already taken")
        }
        return (manifest, digest)
    }

    public enum Offer: Equatable {
        case upToDate
        /// This release's UI needs a newer app from the store: nothing to say, nothing to do.
        case nativeTooOld
        case noBundle
        case bundle(OtaManifest.Artifact)
    }

    /// What a verified manifest offers this app: a newer UI than the one running and the one it shipped with.
    public static func offer(_ manifest: OtaManifest, running: OtaVersion, bundled: OtaVersion, native: OtaVersion?) -> Offer {
        guard manifest.version > running, manifest.version > bundled else { return .upToDate }
        if let floor = manifest.minNativeVersion {
            guard let native, native.meets(floor: floor) else { return .nativeTooOld }
        }
        return manifest.webUI.map(Offer.bundle) ?? .noBundle
    }
}

/// Where an update may come from, as plain text: what does not match is never asked for.
public enum OtaURLs {
    /// Letters, digits and a few marks, with no dot segment: nothing encoded, no query, no port, no sign-in.
    private static func plainPath(_ path: Substring) -> Bool {
        !path.isEmpty && path.utf8.allSatisfy { c in
            (0x30...0x39).contains(c) || (0x41...0x5a).contains(c) || (0x61...0x7a).contains(c) || [0x2d, 0x2e, 0x5f, 0x2f, 0x2b, 0x7e].contains(c)
        } && !path.split(separator: "/").contains { $0 == ".." || $0 == "." }
    }

    /// `testBase` is a unit test's own server; an app never passes one.
    public static func allowed(_ url: String, testBase: String? = nil) -> Bool {
        for prefix in ["https://releases.pill.dev/", "https://github.com/pill-tech/pill/releases/download/"] + (testBase.map { [$0 + "/"] } ?? []) where url.hasPrefix(prefix) {
            return plainPath(url.dropFirst(prefix.count))
        }
        return false
    }

    /// A redirect stays among the same places, but GitHub hands a release's file to its own file host. What comes from
    /// there is still held to the size and SHA-256 the signed manifest gives.
    public static func redirectAllowed(from: String, to: String, testBase: String? = nil) -> Bool {
        if allowed(to, testBase: testBase) { return true }
        guard from.hasPrefix("https://github.com/") else { return false }
        return to.hasPrefix("https://release-assets.githubusercontent.com/") || to.hasPrefix("https://objects.githubusercontent.com/")
    }
}
