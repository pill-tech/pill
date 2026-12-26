// A decrypted `pill.push.v1` payload, read the one way every device reads it (`parsePushPayload` in the web client's
// `platform/pushCrypto.ts` is the reference; `payloads` in the test vectors pin it). The JSON is read by `StrictJSON`,
// exactly as `JSON.parse` reads it; every kept string has its lone surrogates as U+FFFD. Null when it is not JSON, not
// version 1, has no safe `id` or names an unknown kind; any optional field that is malformed is dropped to nil rather
// than refusing the whole notification.

import Foundation

public struct QuickApproveAction: Equatable {
    public let askId: String
    public let approveLabel: String
    public let declineLabel: String
    public let approveValue: String
    public let declineValue: String
}

/// A reply typed on the lock screen to the assistant's In-app message, sent on that In-app channel.
public struct QuickReplyAction: Equatable {
    /// The In-app channel, by its name, exactly as the hub named it.
    public let channel: String
    public let replyLabel: String
    public let placeholder: String
}

public struct PushPayloadV1: Equatable {
    public enum Kind: String, CaseIterable {
        case inboxNotice = "inbox_notice"
        case inboxAskBlocking = "inbox_ask_blocking"
        case inboxAskNonblocking = "inbox_ask_nonblocking"
        case threadDone = "thread_done"
        case discussionDone = "discussion_done"
        case agentActivity = "agent_activity"
        case taskDone = "task_done"
        case agentPing = "agent_ping"
        case inAppAssistant = "in_app_assistant"
        case updateAvailable = "update_available"
        case dismiss = "dismiss"

        var isAsk: Bool { self == .inboxAskBlocking || self == .inboxAskNonblocking }
    }

    /// `subtle` asks for a softer sound where the device has one: iOS has none, so it plays the standard one.
    public enum Sound: String {
        case standard = "default"
        case subtle = "subtle"
        case silent = "none"

        public var plays: Bool { self != .silent }
    }

    /// The most a badge says.
    public static let maxBadge = 99999
    /// APNs' limit on `apns-collapse-id`.
    public static let maxCollapseId = 64

    public let v: Int
    public let id: String
    public let kind: Kind
    public let title: String?
    public let body: String?
    public let projectId: String?
    public let projectName: String?
    /// A `pill://inbox|thread|discussion|task/<id>` link or `pill://settings/updates`, never a pairing link.
    public let deepLink: String?
    public let collapseId: String?
    public let badge: Int?
    public let sound: Sound
    /// Only on an ask (`inbox_ask_blocking`, `inbox_ask_nonblocking`).
    public let quickApprove: QuickApproveAction?
    /// Only on the assistant's In-app message (`in_app_assistant`).
    public let quickReply: QuickReplyAction?

    /// The longest lock-screen button label, and the longest answer value, in UTF-16 code units.
    public static let maxActionLabel = 64
    public static let maxActionValue = 1024
    /// The longest reply placeholder, and the longest In-app channel name a reply names, in UTF-16 code units.
    public static let maxReplyPlaceholder = 128
    public static let maxReplyChannel = 64

    public static func parse(_ json: String) -> PushPayloadV1? {
        guard case .object(let raw)? = StrictJSON.parse(json) else { return nil }
        return read(raw)
    }

    public static func parse(_ json: Data) -> PushPayloadV1? {
        guard case .object(let raw)? = StrictJSON.parse(json) else { return nil }
        return read(raw)
    }

    private static func read(_ raw: [String: JSONValue]) -> PushPayloadV1? {
        guard case .number(let v)? = raw["v"], v == 1 else { return nil }
        guard case .string(let id)? = raw["id"], SafeId.isValid(id) else { return nil }
        // Compared byte for byte: Swift's `==` is canonical equivalence, JavaScript's is code units.
        guard case .string(let kindName)? = raw["kind"],
              let kind = Kind.allCases.first(where: { $0.rawValue.utf8.elementsEqual(kindName.utf8) }) else { return nil }

        let project = raw["project_id"]?.string
        let collapse = raw["collapse_id"]?.string
        let deep = raw["deep_link"]?.string
        var badge: Int?
        if case .number(let n)? = raw["badge"], n.isFinite, n.rounded(.towardZero) == n, n >= 0, n <= Double(maxBadge) {
            badge = Int(n)
        }
        return PushPayloadV1(
            v: 1,
            id: id,
            kind: kind,
            title: raw["title"]?.string,
            body: raw["body"]?.string,
            projectId: project.flatMap { SafeId.isValid($0) ? $0 : nil },
            projectName: raw["project_name"]?.string,
            deepLink: deep.flatMap { DeepLink.isNotificationLink($0) ? $0 : nil },
            // Lengths are counted in UTF-16 code units, as JavaScript counts them.
            collapseId: collapse.flatMap { (1...maxCollapseId).contains($0.utf16.count) ? $0 : nil },
            badge: badge,
            sound: sound(raw["sound"]?.string),
            quickApprove: quickApprove(kind: kind, raw["quick_approve"]),
            quickReply: quickReply(kind: kind, raw["quick_reply"])
        )
    }

    /// `none` and `subtle` exactly (byte for byte); anything else plays the standard sound.
    private static func sound(_ name: String?) -> Sound {
        guard let name else { return .standard }
        if name.utf8.elementsEqual("none".utf8) { return .silent }
        if name.utf8.elementsEqual("subtle".utf8) { return .subtle }
        return .standard
    }

    /// The In-app channel a reply names: 1 to 64 UTF-16 units, no control character (C0, DEL, C1) and not only spaces,
    /// kept exactly; else no reply is offered (a name cut short or cleaned up would name another channel).
    public static func isReplyChannel(_ name: String) -> Bool {
        guard (1...maxReplyChannel).contains(name.utf16.count) else { return false }
        if name.unicodeScalars.allSatisfy({ $0 == " " }) { return false }
        return !name.unicodeScalars.contains { $0.value < 0x20 || (0x7f...0x9f).contains($0.value) }
    }

    private static func quickReply(kind: Kind, _ value: JSONValue?) -> QuickReplyAction? {
        guard kind == .inAppAssistant, case .object(let o)? = value, case .string(let channel)? = o["channel"], isReplyChannel(channel) else { return nil }
        func words(_ key: String, _ most: Int, _ fallback: String) -> String {
            if let s = o[key]?.string, !s.isEmpty, s.utf16.count <= most { return s }
            return fallback
        }
        return QuickReplyAction(
            channel: channel,
            replyLabel: words("reply_label", maxActionLabel, "Reply"),
            placeholder: words("placeholder", maxReplyPlaceholder, "Message")
        )
    }

    private static func quickApprove(kind: Kind, _ value: JSONValue?) -> QuickApproveAction? {
        guard kind.isAsk, case .object(let o)? = value, case .string(let askId)? = o["ask_id"], SafeId.isValid(askId) else { return nil }
        // A label: non-empty and at most 64 units, else the default.
        func label(_ key: String, _ fallback: String) -> String {
            if let s = o[key]?.string, !s.isEmpty, s.utf16.count <= maxActionLabel { return s }
            return fallback
        }
        // A value is what the answer sends: empty or not a string takes the default, but one too long drops the
        // actions (a value cut short would be a different answer).
        func answerValue(_ key: String, _ fallback: String) -> String? {
            guard let s = o[key]?.string, !s.isEmpty else { return fallback }
            return s.utf16.count <= maxActionValue ? s : nil
        }
        guard let approve = answerValue("approve_value", "yes"), let decline = answerValue("decline_value", "no") else { return nil }
        return QuickApproveAction(
            askId: askId,
            approveLabel: label("approve_label", "Approve"),
            declineLabel: label("decline_label", "Decline"),
            approveValue: approve,
            declineValue: decline
        )
    }
}

/// An id a link or payload may carry: `^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$`. Checked byte by byte rather than with a
/// regular expression, because ICU's `$` also matches before a final newline.
public enum SafeId {
    public static func isValid(_ text: String) -> Bool {
        let bytes = Array(text.utf8)
        guard (1...128).contains(bytes.count), isAlnum(bytes[0]) else { return false }
        return bytes.dropFirst().allSatisfy { isAlnum($0) || $0 == 0x5f || $0 == 0x2d }
    }

    static func isAlnum(_ c: UInt8) -> Bool {
        (0x30...0x39).contains(c) || (0x41...0x5a).contains(c) || (0x61...0x7a).contains(c)
    }
}
