// The in-app UI update's engine: checks for a newer signed web UI, unpacks and stages it, puts it in the app when the
// person says so, and goes back when it does not start. Everything the app does with UIKit and Capacitor is in
// `PillOta.swift`; this runs the same on Linux, where its tests do. `OtaManager.kt` is Android's. Wiki:
// architecture/mobile-app/signed-ui-ota.
//
// A bundle just put in must call `otaConfirmBoot` within 12 seconds. Until it does, `bootPending` is on disk: the timer
// goes back while the app lives, and the next launch does when it did not.

import Foundation
#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif

public struct OtaConfig {
    public var enabled: Bool
    /// The one channel this build takes, and that channel's root.
    public var channel: String
    public var root: OtaRoot?
    public var releasesBase: String
    public var nativeVersion: String
    public var nativeBuild: String
    /// The web UI inside the app itself: its `pill-build.json`'s `app_version`.
    public var bundledVersion: String
    /// A unit test's own server; nil in an app.
    var testBase: String?

    public init(enabled: Bool, channel: String, root: OtaRoot?, releasesBase: String, nativeVersion: String, nativeBuild: String, bundledVersion: String) {
        self.enabled = enabled && root != nil && ["stable", "redpill"].contains(channel)
        self.channel = channel
        self.root = root
        self.releasesBase = releasesBase
        self.nativeVersion = nativeVersion
        self.nativeBuild = nativeBuild
        self.bundledVersion = bundledVersion
    }
}

/// A bundle on disk. `state.json` keeps these by the same names on both platforms.
struct OtaRecord: Codable, Equatable {
    var version: String
    var commit: String
    var sha256: String
    var dirName: String
    var manifestSeq: UInt64
    var appliedAt: UInt64?
    var headline: String?
    var notes: String?
    var publishedAt: UInt64?
    /// The oldest app it runs in, asked again on every launch: an older app may be installed over this one.
    var minNativeVersion: String?

    var parsed: OtaVersion? { OtaVersion.parse(version) }

    func runs(on native: OtaVersion?) -> Bool {
        guard let minNativeVersion else { return true }
        guard let floor = OtaVersion.parseFloor(minNativeVersion), let native else { return false }
        return native.meets(floor: floor)
    }
}

struct OtaDisk: Codable, Equatable {
    /// Whose state this is: a build of another channel starts afresh, and keeps no bundle another root signed.
    var channel: String
    var nativeBuildFingerprint: String
    var seenSeq: UInt64 = 0
    var seenManifestSha256: String = ""
    var active: OtaRecord?
    var previous: OtaRecord?
    var staged: OtaRecord?
    var bootPending = false
    var quarantined: [String] = []
    var lastCheckedAt: UInt64?
    var lastError: String?
    var rolledBackFrom: String?

    init(channel: String, nativeBuildFingerprint: String) {
        self.channel = channel
        self.nativeBuildFingerprint = nativeBuildFingerprint
    }

    /// Only the channel has to be there: a field a later app adds, or a bundle that does not read, never costs the sequence
    /// already taken or what is quarantined.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        channel = try c.decode(String.self, forKey: .channel)
        nativeBuildFingerprint = try c.decodeIfPresent(String.self, forKey: .nativeBuildFingerprint) ?? ""
        seenSeq = try c.decodeIfPresent(UInt64.self, forKey: .seenSeq) ?? 0
        seenManifestSha256 = try c.decodeIfPresent(String.self, forKey: .seenManifestSha256) ?? ""
        active = try? c.decodeIfPresent(OtaRecord.self, forKey: .active)
        previous = try? c.decodeIfPresent(OtaRecord.self, forKey: .previous)
        staged = try? c.decodeIfPresent(OtaRecord.self, forKey: .staged)
        bootPending = try c.decodeIfPresent(Bool.self, forKey: .bootPending) ?? false
        quarantined = try c.decodeIfPresent([String].self, forKey: .quarantined) ?? []
        lastCheckedAt = try c.decodeIfPresent(UInt64.self, forKey: .lastCheckedAt)
        lastError = try c.decodeIfPresent(String.self, forKey: .lastError)
        rolledBackFrom = try c.decodeIfPresent(String.self, forKey: .rolledBackFrom)
    }
}

/// What the page is told (`OtaState` in the web client).
public struct OtaState: Equatable {
    public struct Staged: Equatable {
        public let version: String
        public let commit: String
        public let manifestSeq: UInt64
        public let headline: String?
        public let notes: String?
        public let publishedAt: UInt64
    }

    public let enabled: Bool
    public let channel: String?
    public let nativeVersion: String
    public let bundledVersion: String
    public let activeVersion: String
    public let usingOta: Bool
    public let checking: Bool
    public let staged: Staged?
    public let lastCheckedAt: UInt64?
    public let lastError: String?
    public let rolledBackFrom: String?

    /// As JSON says it: every field there, null where there is nothing.
    public var json: [String: Any] {
        func orNull(_ value: Any?) -> Any { value ?? NSNull() }
        let next: [String: Any]? = staged.map {
            [
                "version": $0.version, "commit": $0.commit, "manifestSeq": Double($0.manifestSeq),
                "headline": orNull($0.headline), "notes": orNull($0.notes), "publishedAt": Double($0.publishedAt),
            ]
        }
        return [
            "enabled": enabled, "channel": orNull(channel), "nativeVersion": nativeVersion, "bundledVersion": bundledVersion,
            "activeVersion": activeVersion, "usingOta": usingOta, "checking": checking, "staged": orNull(next),
            "lastCheckedAt": orNull(lastCheckedAt.map { Double($0) }), "lastError": orNull(lastError), "rolledBackFrom": orNull(rolledBackFrom),
        ]
    }
}

/// How the engine reaches the network. Both calls block, and throw `OtaError`.
public protocol OtaFetcher {
    /// A small file whole, refused past `limit` bytes.
    func fetch(_ url: String, limit: Int) throws -> Data
    /// A file to disk, stopped as soon as it is past `size` bytes.
    func download(_ url: String, to file: URL, size: UInt64) throws
}

public final class OtaManager {
    public static let bootWindow: TimeInterval = 12
    static let settle: TimeInterval = 2
    static let checkEvery: UInt64 = 5 * 60
    static let maxBundle: UInt64 = 150 << 20
    private static let maxQuarantined = 32

    /// Told of each change to `checking`, `staged` or `lastError`, on no particular thread.
    public var onChange: ((OtaState) -> Void)?
    /// The watchdog went back: load this folder, or the app's own bundle when nil. On no particular thread.
    public var onRollback: ((URL?) -> Void)?

    private let config: OtaConfig
    private let folder: URL
    private let fetcher: OtaFetcher
    private let now: () -> UInt64
    /// Runs its work after a while, unless what it answers is called first.
    private let after: (TimeInterval, @escaping () -> Void) -> () -> Void
    private let work = DispatchQueue(label: "dev.pill.app.ota", qos: .utility)
    private let bundled: OtaVersion?
    private let native: OtaVersion?

    private let lock = NSLock()
    // Under `lock`.
    private var disk: OtaDisk
    private var started = false
    private var checking = false
    private var waiting: [(OtaState) -> Void] = []
    /// The page said it started, in this process: only then does the app check by itself.
    private var confirmed = false
    private var stopWatchdog: (() -> Void)?
    private var told: (Bool, OtaState.Staged?, String?) = (false, nil, nil)

    public init(
        config: OtaConfig, folder: URL, fetcher: OtaFetcher,
        now: @escaping () -> UInt64 = { UInt64(max(0, Date().timeIntervalSince1970)) },
        after: @escaping (TimeInterval, @escaping () -> Void) -> () -> Void = OtaManager.timer
    ) {
        self.config = config
        self.folder = folder
        self.fetcher = fetcher
        self.now = now
        self.after = after
        bundled = OtaVersion.parse(config.bundledVersion)
        native = OtaVersion.parseNative(config.nativeVersion)
        disk = OtaDisk(channel: config.channel, nativeBuildFingerprint: "\(config.nativeVersion)+\(config.nativeBuild)")
    }

    public static func timer(_ seconds: TimeInterval, _ block: @escaping () -> Void) -> () -> Void {
        let item = DispatchWorkItem(block: block)
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + seconds, execute: item)
        return { item.cancel() }
    }

    private var bundles: URL { folder.appendingPathComponent("bundles", isDirectory: true) }
    private var downloads: URL { folder.appendingPathComponent("downloads", isDirectory: true) }
    private var stateFile: URL { folder.appendingPathComponent("state.json") }

    private func locked<T>(_ body: () throws -> T) rethrows -> T {
        lock.lock()
        defer { lock.unlock() }
        return try body()
    }

    // MARK: Launch

    /// The folder the web view loads first, or nil for the app's own bundle. Before the page loads, on every launch.
    public func start() -> URL? {
        guard config.enabled else { return nil }
        let path: URL? = locked {
            if started {
                // The screen made anew in the same process: nothing crashed, and what waits to start gets its time again.
                if disk.bootPending { armWatchdog() }
                return disk.active.map(place)
            }
            let fresh = disk
            let read: OtaDisk?
            do {
                read = try readState()
            } catch {
                // There, and not to be read yet: the phone was restarted and not unlocked since. The app's own bundle for
                // now, and nothing written over what is there.
                return nil
            }
            started = true
            if let read, read.channel == fresh.channel { disk = read }
            disk.nativeBuildFingerprint = fresh.nativeBuildFingerprint
            // What the app itself carries now is as new, or newer (an update from the store): its own bundle it is. Asked
            // on every launch, not only when the fingerprint changed: a dogfood build may keep its version and number.
            // Nor is one kept that needs a newer app than this.
            func outdone(_ record: OtaRecord?) -> Bool {
                guard let record else { return false }
                guard let bundled, let version = record.parsed, record.runs(on: native) else { return true }
                return version <= bundled
            }
            if outdone(disk.staged) { disk.staged = nil }
            if outdone(disk.previous) { disk.previous = nil }
            if outdone(disk.active) { (disk.active, disk.previous, disk.bootPending) = (nil, nil, false) }
            if disk.active == nil { disk.bootPending = false }
            if disk.bootPending { goBack() }
            if let active = disk.active, !isWhole(active) { (disk.active, disk.previous) = (nil, nil) }
            if disk != read { try? persist() }
            told = (false, snapshot().staged, disk.lastError)
            return disk.active.map(place)
        }
        work.async { [weak self] in
            guard let self, self.locked({ self.started }) else { return }
            try? FileManager.default.removeItem(at: self.downloads)
            self.sweep()
        }
        return path
    }

    // MARK: What the page asks

    public func state() -> OtaState { locked { snapshot() } }

    /// Checks now, whatever the last check's time. One at a time: a second ask waits for the first's answer.
    public func checkNow(_ done: @escaping (OtaState) -> Void = { _ in }) {
        guard config.enabled else { return done(state()) }
        let starts: Bool? = locked {
            guard started else { return nil }
            waiting.append(done)
            defer { checking = true }
            return !checking
        }
        guard let starts else { return done(state()) }
        guard starts else { return }
        tell()
        work.async { self.runCheck() }
    }

    /// Puts the staged bundle in: the folder to load now, or nil when there is none to put in.
    public func applyStaged() -> URL? {
        let path: URL? = locked {
            guard config.enabled, started, !disk.bootPending, let staged = disk.staged else { return nil }
            let before = disk
            disk.staged = nil
            guard isWhole(staged), let bundled, let version = staged.parsed, version > bundled else {
                try? persist()
                return nil
            }
            disk.previous = disk.active
            disk.active = staged
            disk.active?.appliedAt = now()
            disk.bootPending = true
            disk.rolledBackFrom = nil
            do {
                // Never loaded unless a launch after a crash would know to go back.
                try persist()
            } catch {
                disk = before
                return nil
            }
            armWatchdog()
            return place(staged)
        }
        tell()
        if path != nil { work.async { self.sweep() } }
        return path
    }

    /// The page runs. False only where there are no updates at all.
    public func confirmBoot() -> Bool {
        guard config.enabled else { return false }
        let first: Bool = locked {
            stopWatchdog?()
            stopWatchdog = nil
            if disk.bootPending {
                disk.bootPending = false
                try? persist()
            }
            defer { confirmed = true }
            return !confirmed
        }
        if first { _ = after(Self.settle) { [weak self] in self?.checkNow() } }
        return true
    }

    /// Back to the app's own bundle: true when another was in use, and the app's own is to be loaded now.
    public func rollbackToBundled() -> Bool {
        let was: Bool = locked {
            guard config.enabled, disk.active != nil else { return false }
            stopWatchdog?()
            stopWatchdog = nil
            (disk.active, disk.previous, disk.bootPending) = (nil, nil, false)
            try? persist()
            return true
        }
        if was { work.async { self.sweep() } }
        return was
    }

    // MARK: The app's comings and goings

    /// Put away: iOS stops the page's clock with the app's, so the time it has to start waits too.
    public func enteredBackground() {
        locked {
            stopWatchdog?()
            stopWatchdog = nil
        }
    }

    public func enteredForeground() {
        let due: Bool = locked {
            guard config.enabled, started else { return false }
            if disk.bootPending { armWatchdog() }
            guard confirmed else { return false }
            guard let last = disk.lastCheckedAt else { return true }
            let time = now()
            // A clock set back since makes it due, never put off.
            return time < last || time - last >= Self.checkEvery
        }
        if due { checkNow() }
    }

    // MARK: Going back

    /// Under `lock`.
    private func armWatchdog() {
        stopWatchdog?()
        stopWatchdog = after(Self.bootWindow) { [weak self] in self?.bootTimedOut() }
    }

    private func bootTimedOut() {
        let wentBack: Bool = locked {
            // Put away or confirmed since, just as the time ran out.
            guard stopWatchdog != nil, disk.bootPending else { return false }
            stopWatchdog = nil
            goBack()
            try? persist()
            return true
        }
        guard wentBack else { return }
        onRollback?(locked { disk.active.map(place) })
        tell()
        work.async { self.sweep() }
    }

    /// The bundle in use never started: it is never taken again, and the one before it is back. Under `lock`.
    private func goBack() {
        guard let broken = disk.active else { return }
        disk.quarantined.removeAll { $0 == broken.sha256 }
        disk.quarantined = Array((disk.quarantined + [broken.sha256]).suffix(Self.maxQuarantined))
        disk.rolledBackFrom = broken.version
        disk.active = disk.previous.flatMap { isWhole($0) ? $0 : nil }
        disk.previous = nil
        disk.bootPending = false
        if disk.staged?.sha256 == broken.sha256 { disk.staged = nil }
    }

    // MARK: A check

    private func runCheck() {
        var failed: OtaError?
        do {
            try check()
        } catch let error as OtaError {
            failed = error
        } catch {
            failed = OtaError(.io, "\(error)")
        }
        let (state, calls): (OtaState, [(OtaState) -> Void]) = locked {
            disk.lastCheckedAt = now()
            disk.lastError = failed?.code.rawValue
            try? persist()
            checking = false
            defer { waiting = [] }
            return (snapshot(), waiting)
        }
        tell()
        calls.forEach { $0(state) }
    }

    private func check() throws {
        guard let root = config.root else { return }
        guard let bundled else { throw OtaError(.bundledVersionUnknown, "the app's own bundle does not say its version") }
        let address = "\(config.releasesBase)/channels/\(config.channel).json"
        guard OtaURLs.allowed(address, testBase: config.testBase) else { throw OtaError(.badURL, "updates come from releases.pill.dev") }
        let bytes = try fetcher.fetch(address, limit: 1 << 20)
        let signature = try fetcher.fetch(address + ".sig", limit: 64 << 10)

        let (manifest, running): (OtaManifest, OtaVersion) = try locked {
            let (manifest, digest) = try OtaVerifier.verify(
                manifest: bytes, signature: signature, root: root, channel: config.channel, now: now(), seenSeq: disk.seenSeq, seenSha256: disk.seenManifestSha256
            )
            disk.seenSeq = manifest.seq
            disk.seenManifestSha256 = digest
            // The channel went back to an earlier release: what waits is no longer offered.
            if let staged = disk.staged, staged.parsed.map({ $0 > manifest.version }) ?? true { disk.staged = nil }
            try persist()
            return (manifest, runningVersion(bundled))
        }
        guard case .bundle(let artifact) = OtaVerifier.offer(manifest, running: running, bundled: bundled, native: native) else { return }
        let ready: Bool = locked {
            disk.quarantined.contains(artifact.sha256) || disk.staged.map { $0.sha256 == artifact.sha256 && isWhole($0) } ?? false
        }
        if ready { return }
        try stage(artifact, of: manifest, over: bundled)
    }

    /// Fetches, checks and unpacks a release's bundle, and only then says it is there. On `work`.
    private func stage(_ artifact: OtaManifest.Artifact, of manifest: OtaManifest, over bundled: OtaVersion) throws {
        guard artifact.size > 0, artifact.size <= Self.maxBundle else { throw OtaError(.sizeMismatch, "a bundle of \(artifact.size) bytes") }
        let files = FileManager.default
        try makeFolders()
        let name = String(artifact.sha256.prefix(12))
        let archive = downloads.appendingPathComponent("\(name).zip.tmp")
        let unpacked = bundles.appendingPathComponent("\(name).tmp", isDirectory: true)
        defer {
            try? files.removeItem(at: archive)
            try? files.removeItem(at: unpacked)
        }
        try fetchArtifact(artifact, to: archive)
        try? files.removeItem(at: unpacked)
        do {
            try OtaZip.extract(archive, into: unpacked)
            try OtaBundle.check(unpacked, version: manifest.version)
        } catch let error as OtaError {
            throw error
        } catch {
            throw OtaError(.io, "\(error)")
        }
        try locked {
            // Another may have been put in while this one came.
            guard manifest.version > runningVersion(bundled), !disk.quarantined.contains(artifact.sha256) else { return }
            let place = bundles.appendingPathComponent(name, isDirectory: true)
            guard disk.active?.dirName != name, disk.previous?.dirName != name else { throw OtaError(.io, "a bundle in use has its name") }
            if files.fileExists(atPath: place.path) { try files.removeItem(at: place) }
            try files.moveItem(at: unpacked, to: place)
            disk.staged = OtaRecord(
                version: manifest.versionText, commit: manifest.commit, sha256: artifact.sha256, dirName: name, manifestSeq: manifest.seq,
                headline: manifest.headline, notes: manifest.notes.isEmpty ? nil : manifest.notes, publishedAt: manifest.publishedAt,
                minNativeVersion: manifest.minNativeVersion?.text
            )
            try persist()
        }
        sweep()
    }

    /// From the first of its addresses that gives the very file the manifest names.
    private func fetchArtifact(_ artifact: OtaManifest.Artifact, to archive: URL) throws {
        let addresses = ([artifact.url] + artifact.mirrors).filter { OtaURLs.allowed($0, testBase: config.testBase) }
        var failed = OtaError(.badURL, "none of the bundle's addresses is one updates come from")
        for address in addresses {
            do {
                try? FileManager.default.removeItem(at: archive)
                try fetcher.download(address, to: archive, size: artifact.size)
                let (size, digest) = try Self.measure(archive)
                guard size == artifact.size else { throw OtaError(.sizeMismatch, "\(size) bytes, the manifest says \(artifact.size)") }
                guard digest == artifact.sha256 else { throw OtaError(.hashMismatch, "its SHA-256 is \(digest)") }
                return
            } catch let error as OtaError {
                failed = error
            }
        }
        throw failed
    }

    private static func measure(_ file: URL) throws -> (UInt64, String) {
        let handle = try FileHandle(forReadingFrom: file)
        defer { try? handle.close() }
        var hash = SHA256()
        var size: UInt64 = 0
        while let piece = try handle.read(upToCount: 1 << 20), !piece.isEmpty {
            hash.update(data: piece)
            size += UInt64(piece.count)
        }
        return (size, OtaBytes.hex(Data(hash.finalize())))
    }

    // MARK: What is known. Under `lock`.

    private func runningVersion(_ bundled: OtaVersion) -> OtaVersion { disk.active?.parsed ?? bundled }

    private func snapshot() -> OtaState {
        guard config.enabled else {
            return OtaState(
                enabled: false, channel: nil, nativeVersion: config.nativeVersion, bundledVersion: config.bundledVersion, activeVersion: config.bundledVersion,
                usingOta: false, checking: false, staged: nil, lastCheckedAt: nil, lastError: nil, rolledBackFrom: nil
            )
        }
        return OtaState(
            enabled: true, channel: config.channel, nativeVersion: config.nativeVersion, bundledVersion: config.bundledVersion,
            activeVersion: disk.active?.version ?? config.bundledVersion, usingOta: disk.active != nil, checking: checking,
            staged: disk.staged.map {
                OtaState.Staged(version: $0.version, commit: $0.commit, manifestSeq: $0.manifestSeq, headline: $0.headline, notes: $0.notes, publishedAt: $0.publishedAt ?? 0)
            },
            lastCheckedAt: disk.lastCheckedAt, lastError: disk.lastError, rolledBackFrom: disk.rolledBackFrom
        )
    }

    private func place(_ record: OtaRecord) -> URL { bundles.appendingPathComponent(record.dirName, isDirectory: true) }

    private func isWhole(_ record: OtaRecord) -> Bool {
        record.dirName.utf8.count == 12 && record.sha256.hasPrefix(record.dirName) && OtaBytes.isSha256(record.sha256)
            && FileManager.default.fileExists(atPath: place(record).appendingPathComponent("index.html").path)
    }

    /// Nil when there is none, or it does not decode; throws when it is there and cannot be read.
    private func readState() throws -> OtaDisk? {
        guard FileManager.default.fileExists(atPath: stateFile.path) else { return nil }
        let data = try Data(contentsOf: stateFile)
        return try? JSONDecoder().decode(OtaDisk.self, from: data)
    }

    /// Whole or not at all, and on the disk before it counts.
    private func persist() throws {
        try makeFolders()
        let data = try JSONEncoder().encode(disk)
        let fresh = folder.appendingPathComponent("state.json.tmp")
        guard FileManager.default.createFile(atPath: fresh.path, contents: nil) else { throw OtaError(.io, "state.json could not be written") }
        let handle = try FileHandle(forWritingTo: fresh)
        do {
            try handle.write(contentsOf: data)
            try handle.synchronize()
            try handle.close()
        } catch {
            try? handle.close()
            throw error
        }
        guard rename(fresh.path, stateFile.path) == 0 else { throw OtaError(.io, "state.json could not be replaced") }
        // The folder too, or a power cut could bring the old one back.
        let place = open(folder.path, O_RDONLY)
        if place >= 0 {
            fsync(place)
            close(place)
        }
    }

    private func makeFolders() throws {
        for place in [bundles, downloads] { try FileManager.default.createDirectory(at: place, withIntermediateDirectories: true) }
        #if !os(Linux)
        // Downloaded again at need: never in the person's backup.
        var kept = folder
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        try? kept.setResourceValues(values)
        #endif
    }

    // MARK: Off the lock

    /// Deletes every bundle nothing names. On `work`, as every unpacking is, so never one still being written.
    private func sweep() {
        let kept: Set<String> = locked { Set([disk.active, disk.previous, disk.staged].compactMap { $0?.dirName }) }
        let files = FileManager.default
        for name in (try? files.contentsOfDirectory(atPath: bundles.path)) ?? [] where !kept.contains(name) {
            try? files.removeItem(at: bundles.appendingPathComponent(name))
        }
    }

    private func tell() {
        let state: OtaState? = locked {
            let state = snapshot()
            let next = (state.checking, state.staged, state.lastError)
            guard next != told else { return nil }
            told = next
            return state
        }
        if let state { onChange?(state) }
    }

    /// Waits for the work asked for so far (tests).
    func settleWork() { work.sync {} }
}

// MARK: - The network

/// Plain HTTPS GETs with nothing kept: no cookies, no cache, and nothing said but which app UI asks.
public final class OtaHTTPFetcher: OtaFetcher {
    private let agent: String

    public init(userAgent: String) { agent = userAgent }

    public func fetch(_ url: String, limit: Int) throws -> Data {
        var out = Data()
        try OtaTransfer(url, agent: agent, limit: UInt64(limit)) { out.append($0) }.run()
        return out
    }

    public func download(_ url: String, to file: URL, size: UInt64) throws {
        guard FileManager.default.createFile(atPath: file.path, contents: nil) else { throw OtaError(.io, "the download could not be written") }
        let handle = try FileHandle(forWritingTo: file)
        defer { try? handle.close() }
        try OtaTransfer(url, agent: agent, limit: size) { try handle.write(contentsOf: $0) }.run()
    }
}

/// One GET, its body handed on as it comes and stopped past `limit`. What changes is touched on the session's own serial
/// queue alone, until `done` is signalled.
private final class OtaTransfer: NSObject, URLSessionDataDelegate, @unchecked Sendable {
    private let url: String
    private let agent: String
    private let limit: UInt64
    private let sink: (Data) throws -> Void
    private let done = DispatchSemaphore(value: 0)
    private var received: UInt64 = 0
    private var failed: OtaError?

    init(_ url: String, agent: String, limit: UInt64, sink: @escaping (Data) throws -> Void) {
        self.url = url
        self.agent = agent
        self.limit = limit
        self.sink = sink
    }

    func run() throws {
        guard let address = URL(string: url) else { throw OtaError(.badURL, "not an address") }
        let config = URLSessionConfiguration.ephemeral
        config.urlCache = nil
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.requestCachePolicy = .reloadIgnoringLocalCacheData
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 15 * 60
        let session = URLSession(configuration: config, delegate: self, delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        var request = URLRequest(url: address)
        request.setValue(agent, forHTTPHeaderField: "User-Agent")
        // URLSession says the phone's languages by itself.
        request.setValue("*", forHTTPHeaderField: "Accept-Language")
        // The very bytes that were signed, never a packed form of them.
        request.setValue("identity", forHTTPHeaderField: "Accept-Encoding")
        session.dataTask(with: request).resume()
        done.wait()
        if let failed { throw failed }
    }

    private func stop(_ task: URLSessionTask, _ error: OtaError) {
        if failed == nil { failed = error }
        task.cancel()
    }

    func urlSession(
        _ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        guard let to = request.url?.absoluteString, OtaURLs.redirectAllowed(from: url, to: to) else {
            stop(task, OtaError(.badURL, "sent on to somewhere updates do not come from"))
            return completionHandler(nil)
        }
        completionHandler(request)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive response: URLResponse, completionHandler: @escaping (URLSession.ResponseDisposition) -> Void) {
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        if status != 200 {
            stop(dataTask, OtaError(.network, "HTTP \(status)"))
        } else if response.expectedContentLength > 0, UInt64(response.expectedContentLength) > limit {
            stop(dataTask, OtaError(.sizeMismatch, "more bytes than there should be"))
        }
        completionHandler(failed == nil ? .allow : .cancel)
    }

    func urlSession(_ session: URLSession, dataTask: URLSessionDataTask, didReceive data: Data) {
        guard failed == nil else { return }
        received += UInt64(data.count)
        guard received <= limit else { return stop(dataTask, OtaError(.sizeMismatch, "more bytes than there should be")) }
        do { try sink(data) } catch { stop(dataTask, OtaError(.io, "\(error)")) }
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, didCompleteWithError error: Error?) {
        if failed == nil, let error { failed = OtaError(.network, "\((error as NSError).code)") }
        done.signal()
    }
}
