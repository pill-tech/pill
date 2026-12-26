// The in-app UI update in the app itself: what this build says of itself (Info.plist, the root it carries, its own web
// bundle's version), where the web view loads from, and the app's comings and goings, around `PillCore.OtaManager`.
//
// The web view is pointed at an update's folder before its first page loads (`MainViewController.
// updateAppLocationIfNeeded`), so the first paint is the update's.

import Capacitor
import PillCore
import UIKit

/// The one engine, as this build is set up. From any thread.
enum PillOtaEngine {
    /// Posted with each change to what the page is told; the object is the state, as JSON.
    static let changed = Notification.Name("dev.pill.app.ota-changed")

    static let manager: OtaManager = {
        let info = Bundle.main.infoDictionary ?? [:]
        let read = { (name: String) in info[name] as? String ?? "" }
        let root = Bundle.main.url(forResource: "pill-ota-root", withExtension: "json")
            .flatMap { try? Data(contentsOf: $0) }
            .flatMap { try? OtaRoot.parse($0) }
        let stamp = Bundle.main.url(forResource: "pill-build", withExtension: "json", subdirectory: "public").flatMap { try? Data(contentsOf: $0) }
        let version = read("CFBundleShortVersionString")
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        let manager = OtaManager(
            config: OtaConfig(
                enabled: info["PillOtaEnabled"] as? Bool ?? false,
                channel: read("PillOtaChannel"),
                // A root of test keys is nobody's.
                root: root.flatMap { $0.isTest ? nil : $0 },
                releasesBase: read("PillOtaReleasesBase"),
                nativeVersion: version,
                nativeBuild: read("CFBundleVersion"),
                bundledVersion: stamp.flatMap(OtaBundle.versionText(ofStamp:)) ?? ""
            ),
            folder: support.appendingPathComponent("pill-ota", isDirectory: true),
            fetcher: OtaHTTPFetcher(userAgent: "pill-mobile/\(version)")
        )
        manager.onChange = { NotificationCenter.default.post(name: changed, object: $0.json) }
        manager.onRollback = { folder in DispatchQueue.main.async { PillOta.shared.load(folder) } }
        return manager
    }()
}

/// The web view's side of it.
@MainActor
final class PillOta: NSObject {
    static let shared = PillOta()

    private weak var controller: CAPBridgeViewController?
    /// The app's own web bundle, where the bridge starts from.
    private var ownBundle: URL?

    override private init() {
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(enteredBackground), name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.addObserver(self, selector: #selector(enteringForeground), name: UIApplication.willEnterForegroundNotification, object: nil)
    }

    /// Before the first page: points the bridge at the update in use, if there is one. Loads nothing itself.
    func attach(_ controller: CAPBridgeViewController) {
        self.controller = controller
        guard let bridge = controller.bridge else { return }
        ownBundle = bridge.config.appLocation
        if let folder = PillOtaEngine.manager.start() { bridge.setServerBasePath(folder.path) }
    }

    /// Loads the page anew from `folder`, or from the app's own bundle.
    func load(_ folder: URL?) {
        guard let path = (folder ?? ownBundle)?.path else { return }
        controller?.setServerBasePath(path: path)
    }

    @objc private func enteredBackground() { PillOtaEngine.manager.enteredBackground() }

    @objc private func enteringForeground() { PillOtaEngine.manager.enteredForeground() }
}
