// The links a widget opens (wiki `ux/widgets` §7): a port of the widget half of `parseDeepLink` in the web client's
// `platform/deepLink.ts`, read just as strictly, and the builders the widgets use, which never build a link with an id
// that is not safe. `isNotificationLink` (DeepLink.swift) is untouched: a notification still carries only an ask or
// notice, a thread, a discussion, a task or Settings' Updates.
//
//   pill://inbox                 pill://home                  pill://project/<prj>
//   pill://new[?project=<prj>]
//   and every notification link (pill://inbox/<ask>, thread, discussion, task, settings/updates)
//
// There is no `pill://dictate`: a widget's Dictate is a trusted native handoff (`PillWidgetDictateIntent` keeps an
// `IntentHandoff` under `share.intent` and opens `pill://intent/dictate`), so no link alone ever starts the mic.

import Foundation

extension DeepLink {
    /// Whether a widget (or its Open intent) may open this link: a notification link, or one of the four above. Never
    /// `pill://intent/…` (a Shortcut's, or a widget's Dictate handoff: `IntentHandoff.isDictateLink`).
    public static func isWidgetLink(_ raw: String) -> Bool {
        if isNotificationLink(raw) { return true }
        let scalars = Array(raw.unicodeScalars)
        guard !scalars.isEmpty, raw.utf16.count <= maxLength, !scalars.contains(where: isSpaceOrControl) else { return false }
        let prefix = Array("pill://".unicodeScalars)
        guard scalars.count >= prefix.count else { return false }
        for (got, want) in zip(scalars, prefix) where asciiLower(String(got)) != String(want) { return false }
        let rest = scalars[prefix.count...]
        guard !rest.contains("#") else { return false }
        let path: ArraySlice<Unicode.Scalar>
        var query: ArraySlice<Unicode.Scalar> = []
        var hasQuery = false
        if let q = rest.firstIndex(of: "?") {
            path = rest[rest.startIndex..<q]
            query = rest[rest.index(after: q)...]
            hasQuery = true
        } else {
            path = rest
        }
        let queryText = String(String.UnicodeScalarView(query))
        var parts = path.split(separator: "/", omittingEmptySubsequences: false).map { String(String.UnicodeScalarView($0)) }
        let head = asciiLower(parts.first ?? "")
        guard head.utf8.allSatisfy({ $0 < 0x80 }) else { return false }
        switch head {
        case "inbox", "home":
            return parts.count == 1 && (!hasQuery || queryText.isEmpty)
        case "project":
            if parts.count == 3, parts[2].isEmpty { parts.removeLast() }
            return parts.count == 2 && SafeId.isValid(parts[1]) && (!hasQuery || queryText.isEmpty)
        case "new":
            guard parts.count == 1 else { return false }
            var seen = 0
            for (key, value) in formParams(queryText) {
                guard key == "project", SafeId.isValid(value) else { return false }
                seen += 1
            }
            return seen <= 1
        default:
            return false
        }
    }
}

/// The links the widgets build: nil whenever an id is not safe (never a link the app would refuse).
public enum WidgetLink {
    public static let inboxList = "pill://inbox"
    public static let home = "pill://home"

    public static func project(_ id: String) -> String? {
        SafeId.isValid(id) ? "pill://project/\(id)" : nil
    }

    public static func ask(_ id: String, project: String? = nil) -> String? {
        path("inbox", id, project: project)
    }

    public static func thread(_ id: String, project: String? = nil, discussion: Bool = false) -> String? {
        path(discussion ? "discussion" : "thread", id, project: project)
    }

    /// The new thread composer: in a project, or at Home for the Assistant.
    public static func newThread(project: String? = nil) -> String? {
        start("new", project: project)
    }

    /// A project lane's link: the project, or Home for its own lane (`""`).
    public static func lane(_ projectId: String) -> String? {
        projectId.isEmpty ? home : project(projectId)
    }

    private static func path(_ kind: String, _ id: String, project: String?) -> String? {
        guard SafeId.isValid(id) else { return nil }
        guard let project, !project.isEmpty else { return "pill://\(kind)/\(id)" }
        guard SafeId.isValid(project) else { return nil }
        return "pill://\(kind)/\(id)?project=\(project)"
    }

    private static func start(_ kind: String, project: String?) -> String? {
        guard let project, !project.isEmpty else { return "pill://\(kind)" }
        guard SafeId.isValid(project) else { return nil }
        return "pill://\(kind)?project=\(project)"
    }
}
