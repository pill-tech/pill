// `PillNative`: the one Capacitor plugin the web app calls for what a browser cannot do (`platform/native.ts` on the
// web side; the method table is in `pill/mobile/README.md`). Every method resolves with an object, never a bare value;
// errors reject, and the web side reads a rejection as a plain "no".

import AuthenticationServices
import AVFoundation
import Capacitor
import LocalAuthentication
import PillCore
import SafariServices
import StoreKit
import UIKit
import UniformTypeIdentifiers
import UserNotifications
import WebKit
#if canImport(WidgetKit)
import WidgetKit
#endif

@objc(PillNativePlugin)
public class PillNativePlugin: CAPPlugin, CAPBridgedPlugin {
    public let identifier = "PillNativePlugin"
    public let jsName = "PillNative"
    public let pluginMethods: [CAPPluginMethod] = [
        CAPPluginMethod(name: "vaultGet", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "vaultSet", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "vaultDelete", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "pushPermission", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "pushRegister", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "pushUnregister", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "quickAnswersTake", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "quickRepliesRead", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "quickRepliesDone", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "notifyLocal", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "biometricsAvailable", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "biometricsAuthenticate", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "qrScan", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "hapticsImpact", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "hapticsNotify", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "hapticsSelection", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "shareOut", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "getPendingShare", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "shareFileReadChunk", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "shareFileRelease", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "syncShareTargets", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "getPendingIntent", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "keyboardInset", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "voiceRequestPermission", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "appUrlOpen", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "setAppearance", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "setSelectionActions", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "clipboardWrite", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "clipboardRead", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "fileSaveFromUrl", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "fileSaveBegin", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "fileSaveChunk", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "fileSaveFinish", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "fileSaveAbort", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "mediaProxyInfo", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "oauthCaptureStart", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "oauthCaptureCancel", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "oauthAuthSessionStart", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "oauthLinkReady", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "widgetsSync", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "widgetsClear", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "otaGetState", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "otaCheckNow", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "otaApplyStaged", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "otaConfirmBoot", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "otaRollbackToBundled", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "requestReview", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "offstageOpen", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "offstagePaint", returnType: CAPPluginReturnPromise),
        CAPPluginMethod(name: "offstageClose", returnType: CAPPluginReturnPromise),
    ]

    private let store = AppGroupKeychain.shared
    private lazy var answers = QuickAnswerQueue(store: store)
    private lazy var replies = QuickReplyQueue(store: store)

    // Main thread only.
    private var pendingRegistrations: [CAPPluginCall] = []
    private var registrationTimeout: DispatchWorkItem?
    private var keyboardHeight: Double = 0
    /// What is said to cover the foot is a bar (`isBar`), not the keyboard.
    private var keyboardBar = false
    private var scanCall: CAPPluginCall?

    /// Haptics' generators, made once and kept prepared (`prepare()` again after each fires), so a tap is felt on its
    /// frame without a cold Taptic Engine spinning up for it: back-to-back answers (Quick review) stay warm. Main
    /// thread only, as UIKit's feedback generators are.
    private lazy var lightImpactGenerator = UIImpactFeedbackGenerator(style: .light)
    private lazy var mediumImpactGenerator = UIImpactFeedbackGenerator(style: .medium)
    private lazy var heavyImpactGenerator = UIImpactFeedbackGenerator(style: .heavy)
    private lazy var notificationGenerator = UINotificationFeedbackGenerator()
    private lazy var selectionGenerator = UISelectionFeedbackGenerator()

    /// Saves being written a piece at a time (`fileSaveBegin` … `fileSaveFinish`), by id. `fileQueue` only.
    private var fileSaves: [String: FileSave] = [:]
    private let fileQueue = DispatchQueue(label: "dev.pill.app.files")
    /// Files shared in by the share extension, staged in the App Group container (`ShareFileStore`); nil without the
    /// App Group. Read and let go on `shareQueue` only.
    private let shareFiles = ShareFileStore.appGroup(AppGroupKeychain.accessGroup)
    /// The projects' pictures the share sheet draws (`ShareIconStore`); nil without the App Group. Written on `shareQueue` only.
    private let shareIcons = ShareIconStore.appGroup(AppGroupKeychain.accessGroup)
    private let shareQueue = DispatchQueue(label: "dev.pill.app.share-files")
    /// A sign-in's return, caught on the loopback (`PillCore.OauthCapture`): each end is told to the page.
    private lazy var oauthCapture = OauthCapture { [weak self] event in
        DispatchQueue.main.async { self?.signInEnded(event) }
    }
    /// The capture last started and not yet ended, the Safari sheet its sign-in page is in, and the time asked of iOS
    /// to keep listening behind another app. Main thread only.
    private var signInId: String?
    private var signInSheet: SignInSheet?
    /// Who waits for a sign-in's sheet on its way out to be gone; nil when none is.
    private var signInSheetGone: [() -> Void]?
    /// Counts the captures asked for and the pages that left: one still being bound when it moves on opens nothing.
    private var signInTurn = 0
    private var signInGrace = UIBackgroundTaskIdentifier.invalid
    /// The system's own sign-in session (`oauthAuthSessionStart`), held while it is up. Main thread only.
    private var authSession: ASWebAuthenticationSession?
    /// Takes a link that is that session's return, should iOS hand it to the app rather than to the session. Main thread only.
    private var authLink: ((String) -> Bool)?
    /// The return last given back to the browser, so one that comes here again is let go of. Main thread only.
    private var linkGivenBack: String?
    private var navigationWatch: MainFrameNavigationWatch?
    /// A sheet of this plugin's is up or on its way (a saved file's or a plain share sheet, the QR scanner, a sign-in): main
    /// thread only. Held from just before `present` until that sheet answers, so a second waits its turn as `BUSY`,
    /// never stacked on it, even in the moment before UIKit says the first is presented.
    private var presentingSheet = false
    /// The app was put away (`didEnterBackground`) since it was last in front, so coming back is a return; false while it
    /// was only inactive (Notification Center, Control Center, a system sheet over it). Main thread only.
    private var didEnterBackground = false
    /// The web view that draws files and is never shown (`PillOffstage.swift`): none until one is asked for. Made in `load()`,
    /// before the page can ask or leave, as it is asked on the bridge's thread and told of a page's leaving on the main one.
    private var offstage: PillOffstage!

    /// How long `pushRegister` waits for APNs before giving up.
    private static let registrationWait: TimeInterval = 30

    override public func load() {
        offstage = PillOffstage(pool: { [weak self] in self?.bridge?.webView?.configuration.processPool })
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(didRegisterForPush(_:)), name: .capacitorDidRegisterForRemoteNotifications, object: nil)
        center.addObserver(self, selector: #selector(didFailToRegisterForPush(_:)), name: .capacitorDidFailToRegisterForRemoteNotifications, object: nil)
        // Links: `.onOpenURL` and universal links reach Capacitor's scene proxy, which posts these once the bridge is up.
        center.addObserver(self, selector: #selector(didOpenURL(_:)), name: .capacitorOpenURL, object: nil)
        center.addObserver(self, selector: #selector(didOpenURL(_:)), name: .capacitorOpenUniversalLink, object: nil)
        center.addObserver(self, selector: #selector(keyboardWillChange(_:)), name: UIResponder.keyboardWillChangeFrameNotification, object: nil)
        center.addObserver(self, selector: #selector(keyboardWillHide(_:)), name: UIResponder.keyboardWillHideNotification, object: nil)
        center.addObserver(self, selector: #selector(didBecomeActive(_:)), name: UIApplication.didBecomeActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(resigningActive(_:)), name: UIApplication.willResignActiveNotification, object: nil)
        center.addObserver(self, selector: #selector(enteredBackground(_:)), name: UIApplication.didEnterBackgroundNotification, object: nil)
        center.addObserver(self, selector: #selector(enteringForeground(_:)), name: UIApplication.willEnterForegroundNotification, object: nil)
        // A new page in the old one's place (a reload too, not a route the app changes itself): its sign-in goes with it.
        // Not `isLoading`, which an iframe's load turns on too.
        if let webView = bridge?.webView {
            let watch = MainFrameNavigationWatch(before: webView.navigationDelegate) { [weak self] in
                self?.signInPageLeft()
                self?.offerSelectionActions(.none)
                self?.offstage.left()
            }
            webView.navigationDelegate = watch
            navigationWatch = watch
        }
        // Launched in the back (a push, a background refresh): the first time in front is a return too.
        didEnterBackground = UIApplication.shared.applicationState == .background
        // Background sync (`AppDelegate`'s `BackgroundSync`): told to the page as window events `@pill/sync` listens for.
        center.addObserver(self, selector: #selector(syncWake(_:)), name: BackgroundSync.wake, object: nil)
        center.addObserver(self, selector: #selector(backgroundExpiring(_:)), name: BackgroundSync.expiring, object: nil)
        // A reply typed on the lock screen waits: the page reads the replies (`quickReply`).
        center.addObserver(self, selector: #selector(quickReplyTyped(_:)), name: QuickReplyRelay.typed, object: nil)
        center.addObserver(self, selector: #selector(otaChanged(_:)), name: PillOtaEngine.changed, object: nil)
        // `load()` runs on the main thread, from `MainViewController.capacitorDidLoad()`.
        PillLinks.shared.plugin = self
        // Haptics warm from the start: the first tap is felt as promptly as the next.
        warmHaptics()
        // Files a save left behind (the app killed mid-save, a share sheet never closed): gone after an hour.
        fileQueue.async { FileSave.sweep(keeping: []) }
        // Shared files the web never took (or never let go): gone after an hour; the waiting share's own batch after a
        // day, so a share opened long after it was made still has its files.
        shareQueue.async { [shareFiles, store] in shareFiles?.sweep(keeping: PendingShare.waitingBatch(in: store)) }
        // A share saved while Pill is already in the front (beside the host app on an iPad): no didBecomeActive follows.
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(),
            Unmanaged.passUnretained(self).toOpaque(),
            { _, observer, _, _, _ in
                guard let observer else { return }
                Unmanaged<PillNativePlugin>.fromOpaque(observer).takeUnretainedValue().offerPendingShare()
            },
            Self.shareSavedName,
            nil,
            .deliverImmediately
        )
        // A cold launch from a share can become active before this plugin loads, so its didBecomeActive is missed.
        offerPendingShare()
        // A widget's button (`PillWidgetOpenIntent`): its link, now or once this app is in front.
        CFNotificationCenterAddObserver(
            CFNotificationCenterGetDarwinNotifyCenter(),
            Unmanaged.passUnretained(self).toOpaque(),
            { _, observer, _, _, _ in
                guard let observer else { return }
                Unmanaged<PillNativePlugin>.fromOpaque(observer).takeUnretainedValue().openPendingWidgetLink()
            },
            WidgetPendingLink.notificationName as CFString,
            nil,
            .deliverImmediately
        )
        openPendingWidgetLink()
    }

    deinit {
        // A view still up is held by its own web view until it is ended.
        if let offstage { DispatchQueue.main.async { offstage.left() } }
        NotificationCenter.default.removeObserver(self)
        CFNotificationCenterRemoveEveryObserver(CFNotificationCenterGetDarwinNotifyCenter(), Unmanaged.passUnretained(self).toOpaque())
    }

    /// The share extension's "saved" Darwin notification, scoped by the App Group both carry.
    private static let shareSavedName = ShareInbox.savedNotificationName(appGroup: AppGroupKeychain.accessGroup) as CFString

    // MARK: - Vault

    /// A key the web may use: a valid vault key outside the native-only `push.*`, `qa.*` and `share.*`.
    private func webKey(_ call: CAPPluginCall) -> String? {
        guard let key = call.getString("key"), PillKeys.isWebKey(key) else {
            call.reject("Not a vault key the web may use", "BAD_KEY")
            return nil
        }
        return key
    }

    @objc func vaultGet(_ call: CAPPluginCall) {
        guard let key = webKey(call) else { return }
        do {
            let value = try store.string(for: key)
            call.resolve(["value": orNull(value)])
        } catch {
            call.reject("The Keychain could not be read", "KEYCHAIN", error)
        }
    }

    /// The most bytes one vault value holds (UTF-8), as Android's `MAX_VAULT_VALUE`: keys and tokens, never a file.
    private static let maxVaultValue = 256 * 1024

    @objc func vaultSet(_ call: CAPPluginCall) {
        guard let key = webKey(call) else { return }
        guard let value = call.getString("value") else {
            call.reject("A vault value is a string", "BAD_VALUE")
            return
        }
        guard value.utf8.count <= Self.maxVaultValue else {
            call.reject("A vault value is at most 256 KiB", "BAD_VALUE")
            return
        }
        do {
            try store.set(value, for: key)
            call.resolve([:])
        } catch {
            call.reject("The Keychain could not be written", "KEYCHAIN", error)
        }
    }

    @objc func vaultDelete(_ call: CAPPluginCall) {
        guard let key = webKey(call) else { return }
        do {
            try store.delete(key)
            // Signing out: where a share or a Shortcut may go, and any Shortcut's handoff, go with the pairing.
            if key == ShareInbox.hubTokenKey { forgetShareTargets() }
            call.resolve([:])
        } catch {
            call.reject("The Keychain could not be written", "KEYCHAIN", error)
        }
    }

    // MARK: - Push

    @objc func pushPermission(_ call: CAPPluginCall) {
        let request = call.getBool("request") ?? false
        let center = UNUserNotificationCenter.current()
        center.getNotificationSettings { settings in
            switch settings.authorizationStatus {
            case .authorized, .provisional, .ephemeral:
                call.resolve(["state": "granted"])
            case .denied:
                call.resolve(["state": "denied"])
            case .notDetermined:
                guard request else {
                    call.resolve(["state": "prompt"])
                    return
                }
                center.requestAuthorization(options: [.alert, .badge, .sound]) { granted, _ in
                    call.resolve(["state": granted ? "granted" : "denied"])
                }
            @unknown default:
                call.resolve(["state": "prompt"])
            }
        }
    }

    @objc func pushRegister(_ call: CAPPluginCall) {
        guard let hubId = call.getString("hubId"), let deviceId = call.getString("deviceId"),
              PushCrypto.isContextId(hubId), PushCrypto.isContextId(deviceId) else {
            call.reject("A hub or device id is 1-128 printable ASCII characters", "BAD_ID")
            return
        }
        do {
            // The push key is made once and never leaves the Keychain; only its public half goes to the hub.
            var sk = try store.data(for: PillKeys.pushSk)
            if sk?.count != 32 {
                let fresh = PushCrypto.generatePrivateKey()
                try store.set(fresh, for: PillKeys.pushSk)
                sk = fresh
            }
            // Replies typed under another hub never reach this one.
            try QuickReplyBinding.bind(hubId: hubId, in: store)
            // The notification service extension reads these to open what arrives.
            try store.set(hubId, for: PillKeys.pushHubId)
            try store.set(deviceId, for: PillKeys.pushDeviceId)
            guard let sk else { throw PushCryptoError.key }
            let pk = try PushCrypto.publicKey(of: sk)
            let keyId = try PushCrypto.pushKeyId(devicePk: pk)
            let pushPub = Base64URL.encode(pk)
            DispatchQueue.main.async {
                self.pendingRegistrations.append(call)
                self.registration = (pushPub, keyId)
                self.armRegistrationTimeout()
                UIApplication.shared.registerForRemoteNotifications()
            }
        } catch {
            call.reject("The push key could not be prepared", "PUSH_KEY", error)
        }
    }

    private var registration: (pushPub: String, keyId: String)?

    private func armRegistrationTimeout() {
        registrationTimeout?.cancel()
        let work = DispatchWorkItem { [weak self] in
            self?.finishRegistrations { $0.reject("APNs did not answer", "PUSH_TIMEOUT") }
        }
        registrationTimeout = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.registrationWait, execute: work)
    }

    private func finishRegistrations(_ each: (CAPPluginCall) -> Void) {
        registrationTimeout?.cancel()
        registrationTimeout = nil
        let calls = pendingRegistrations
        pendingRegistrations.removeAll()
        calls.forEach(each)
    }

    @objc private func didRegisterForPush(_ note: Notification) {
        guard let token = note.object as? Data else { return }
        let hex = PushCrypto.hex(token)
        DispatchQueue.main.async {
            guard let registration = self.registration else { return }
            self.finishRegistrations {
                $0.resolve([
                    "provider": "apns",
                    "token": hex,
                    "environment": Self.apnsEnvironment,
                    "pushPub": registration.pushPub,
                    "pushKeyId": registration.keyId,
                ])
            }
        }
    }

    @objc private func didFailToRegisterForPush(_ note: Notification) {
        let error = note.object as? Error
        DispatchQueue.main.async {
            self.finishRegistrations { $0.reject("APNs registration failed", "PUSH_REGISTER", error) }
        }
    }

    /// Which APNs gateway this build's token belongs to, as the relay names it: debug builds are signed with the
    /// development `aps-environment` (APNs' sandbox), release (TestFlight, App Store, ad hoc) builds with production.
    private static var apnsEnvironment: String {
        #if DEBUG
        return "sandbox"
        #else
        return "production"
        #endif
    }

    @objc func pushUnregister(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            UIApplication.shared.unregisterForRemoteNotifications()
        }
        do {
            // A later pushRegister makes a fresh key: anything sealed to the old one can no longer be opened here.
            try store.delete(PillKeys.pushSk)
            try store.delete(PillKeys.pushHubId)
            try store.delete(PillKeys.pushDeviceId)
            // Nor is a reply typed under it sent anywhere.
            try QuickReplyBinding.forget(in: store)
            call.resolve([:])
        } catch {
            call.reject("The push key could not be removed", "KEYCHAIN", error)
        }
    }

    @objc func quickAnswersTake(_ call: CAPPluginCall) {
        do {
            call.resolve(["answers": try answers.take().map(\.dictionary)])
        } catch {
            call.reject("The quick answers could not be read", "KEYCHAIN", error)
        }
    }

    /// The replies typed on the lock screen for the paired hub and not yet with it, oldest first:
    /// `{ replies: [{ clientMsgId, channel, text, at, hubId }] }`. Read, not taken: each stays until `quickRepliesDone`
    /// names it. Any for another hub are let go of, never handed over; with none paired, none. Refused when the Keychain
    /// cannot be read (the paired hub or the replies), as Android refuses when its Keystore cannot: the page then reads
    /// null, not none waiting, and keeps its wait.
    @objc func quickRepliesRead(_ call: CAPPluginCall) {
        do {
            let pairedHub = try store.string(for: PillKeys.pushHubId)
            call.resolve(["replies": try replies.all(for: pairedHub).map(\.dictionary)])
        } catch {
            call.reject("The replies could not be read", "KEYCHAIN", error)
        }
    }

    /// The hub has these replies (`sent`), or refused them for good (`refused`): off the device, and the notification
    /// each was typed on put right (`QuickReplyRelay`).
    @objc func quickRepliesDone(_ call: CAPPluginCall) {
        let ids = { (key: String) -> [String] in
            Array((call.getArray(key) ?? []).compactMap { $0 as? String }.filter(QuickReplyQueue.isClientMsgId).prefix(QuickReplyQueue.maxEntries))
        }
        let sent = ids("sent")
        let refused = ids("refused")
        do {
            try replies.remove(sent + refused)
        } catch {
            call.reject("The replies could not be let go of", "KEYCHAIN", error)
            return
        }
        QuickReplyRelay.shared.settle(sent: sent, refused: refused)
        call.resolve([:])
    }

    @objc private func quickReplyTyped(_ note: Notification) {
        onMain { [weak self] in self?.notifyListeners("quickReply", data: [:]) }
    }

    @objc func notifyLocal(_ call: CAPPluginCall) {
        let title = call.getString("title") ?? ""
        let body = call.getString("body") ?? ""
        guard !title.isEmpty || !body.isEmpty else {
            call.resolve(["shown": false])
            return
        }
        let center = UNUserNotificationCenter.current()
        center.getNotificationSettings { settings in
            let allowed: Set<UNAuthorizationStatus> = [.authorized, .provisional, .ephemeral]
            guard allowed.contains(settings.authorizationStatus) else {
                call.resolve(["shown": false])
                return
            }
            let content = UNMutableNotificationContent()
            content.title = title
            content.body = body
            content.sound = .default
            var info: [String: String] = [:]
            // Only an ask, thread, discussion or task link: a notification never carries a pairing link.
            if let link = call.getString("deepLink"), DeepLink.isNotificationLink(link) {
                info[PushPresentation.InfoKey.deepLink] = link
            }
            let tag = call.getString("tag").flatMap { $0.isEmpty ? nil : $0 }
            if let tag { info[PushPresentation.InfoKey.collapseId] = tag }
            content.userInfo = info
            // A tag replaces the notification shown under the same tag. `local:` keeps these ids apart from the
            // collapse ids of pushes, as on Android.
            let request = UNNotificationRequest(identifier: "local:" + (tag ?? UUID().uuidString), content: content, trigger: nil)
            center.add(request) { error in
                call.resolve(["shown": error == nil])
            }
        }
    }

    // MARK: - Biometrics

    @objc func biometricsAvailable(_ call: CAPPluginCall) {
        // Whether the device can prove its owner at all (a passcode at least), whatever the biometric's state: a
        // biometric locked out after failed tries still opens with the passcode, so App lock stays shut.
        let secure = LAContext().canEvaluatePolicy(.deviceOwnerAuthentication, error: nil)
        let context = LAContext()
        var error: NSError?
        guard context.canEvaluatePolicy(.deviceOwnerAuthenticationWithBiometrics, error: &error) else {
            call.resolve(["kind": "none", "secure": secure])
            return
        }
        let kind: String
        switch context.biometryType {
        case .faceID:
            kind = "face"
        case .touchID:
            kind = "touch"
        case .opticID:
            kind = "iris"
        default:
            kind = "none"
        }
        call.resolve(["kind": kind, "secure": secure])
    }

    @objc func biometricsAuthenticate(_ call: CAPPluginCall) {
        let reason = call.getString("reason").flatMap { $0.isEmpty ? nil : $0 } ?? NSLocalizedString("Unlock Pill", comment: "")
        let context = LAContext()
        // Face ID or Touch ID, with the device passcode as the fallback the system offers.
        context.evaluatePolicy(.deviceOwnerAuthentication, localizedReason: reason) { ok, _ in
            call.resolve(["ok": ok])
        }
    }

    // MARK: - QR codes

    @objc func qrScan(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            guard self.scanCall == nil else {
                call.reject("A scan is already open", "BUSY")
                return
            }
            guard AVCaptureDevice.default(for: .video) != nil else {
                call.reject("This device has no camera", "UNAVAILABLE")
                return
            }
            switch AVCaptureDevice.authorizationStatus(for: .video) {
            case .authorized:
                self.presentScanner(call)
            case .notDetermined:
                AVCaptureDevice.requestAccess(for: .video) { granted in
                    DispatchQueue.main.async {
                        if granted {
                            self.presentScanner(call)
                        } else {
                            call.reject("Camera access is off", "DENIED")
                        }
                    }
                }
            default:
                call.reject("Camera access is off", "DENIED")
            }
        }
    }

    /// Main thread. The scanner holds the shared sheet latch from its present until it finishes (a code, Cancel, no
    /// camera), or until its present is found dropped; either way the latch and `scanCall` are let go.
    private func presentScanner(_ call: CAPPluginCall) {
        guard let host = bridge?.viewController, let window = host.viewIfLoaded?.window else {
            call.reject("No view to present from", "UNAVAILABLE")
            return
        }
        guard !presentingSheet, Self.canPresent(from: host, in: window) else {
            call.reject("Another sheet is open", "BUSY")
            return
        }
        presentingSheet = true
        scanCall = call
        let scanner = QRScannerViewController()
        scanner.modalPresentationStyle = .fullScreen
        var heal: DispatchWorkItem?
        scanner.onFinish = { [weak self, weak scanner] text in
            heal?.cancel()
            heal = nil
            scanner?.dismiss(animated: true)
            self?.presentingSheet = false
            self?.scanCall = nil
            call.resolve(["text": orNull(text)])
        }
        heal = presentHeld(scanner, from: host, presented: {}, dropped: { [weak self, weak scanner] in
            // Never shown, so never finished: no later answer either.
            scanner?.onFinish = nil
            self?.presentingSheet = false
            self?.scanCall = nil
            call.reject("Another sheet is open", "BUSY")
        })
    }

    // MARK: - Haptics

    @objc func hapticsImpact(_ call: CAPPluginCall) {
        let style = call.getString("style") ?? "light"
        onMain { [weak self] in
            guard let self else { return call.resolve([:]) }
            let generator: UIImpactFeedbackGenerator
            switch style {
            case "heavy": generator = self.heavyImpactGenerator
            case "medium": generator = self.mediumImpactGenerator
            default: generator = self.lightImpactGenerator
            }
            generator.impactOccurred()
            generator.prepare()
            call.resolve([:])
        }
    }

    @objc func hapticsNotify(_ call: CAPPluginCall) {
        let type: UINotificationFeedbackGenerator.FeedbackType
        switch call.getString("type") ?? "success" {
        case "warning": type = .warning
        case "error": type = .error
        default: type = .success
        }
        onMain { [weak self] in
            guard let self else { return call.resolve([:]) }
            self.notificationGenerator.notificationOccurred(type)
            self.notificationGenerator.prepare()
            call.resolve([:])
        }
    }

    /// A selection tick (a detent, a picked option): `UISelectionFeedbackGenerator`, the lightest the Taptic Engine plays.
    @objc func hapticsSelection(_ call: CAPPluginCall) {
        onMain { [weak self] in
            guard let self else { return call.resolve([:]) }
            self.selectionGenerator.selectionChanged()
            self.selectionGenerator.prepare()
            call.resolve([:])
        }
    }

    /// Makes and prepares every haptic generator. Main thread only.
    private func warmHaptics() {
        lightImpactGenerator.prepare()
        mediumImpactGenerator.prepare()
        heavyImpactGenerator.prepare()
        notificationGenerator.prepare()
        selectionGenerator.prepare()
    }

    // MARK: - Sharing

    @objc func shareOut(_ call: CAPPluginCall) {
        let title = call.getString("title").flatMap { $0.isEmpty ? nil : $0 }
        let text = call.getString("text").flatMap { $0.isEmpty ? nil : $0 }
        // A web address alone: the sheet hands a `file:` URL on as the file it names.
        let url = ShareLink.url(call.getString("url"))
        var items: [Any] = []
        if let text { items.append(text) }
        if let url { items.append(url) }
        if items.isEmpty, let title { items.append(title) }
        guard !items.isEmpty else {
            call.reject("Nothing to share", "BAD_VALUE")
            return
        }
        DispatchQueue.main.async {
            guard let host = self.bridge?.viewController, let window = host.viewIfLoaded?.window else {
                call.reject("No view to present from", "UNAVAILABLE")
                return
            }
            // A `present` UIKit drops (another sheet up, or one coming or going) never completes: said `BUSY` instead.
            guard !self.presentingSheet, Self.canPresent(from: host, in: window) else {
                call.reject("Another sheet is open", "BUSY")
                return
            }
            self.presentingSheet = true
            let sheet = UIActivityViewController(activityItems: items, applicationActivities: nil)
            // On iPad the sheet is a popover, anchored at the middle of the web view.
            if let popover = sheet.popoverPresentationController {
                popover.sourceView = host.view
                popover.sourceRect = CGRect(x: host.view.bounds.midX, y: host.view.bounds.midY, width: 0, height: 0)
                popover.permittedArrowDirections = []
            }
            var answered = false
            var heal: DispatchWorkItem?
            sheet.completionWithItemsHandler = { [weak self] _, completed, _, _ in
                heal?.cancel()
                heal = nil
                guard !answered else { return }
                answered = true
                self?.presentingSheet = false
                call.resolve(["completed": completed])
            }
            heal = self.presentHeld(sheet, from: host, presented: {}, dropped: { [weak self] in
                guard !answered else { return }
                answered = true
                self?.presentingSheet = false
                call.reject("Another sheet is open", "BUSY")
            })
        }
    }

    @objc func getPendingShare(_ call: CAPPluginCall) {
        do {
            let share = try PendingShare.take(from: store)
            call.resolve(["share": orNull(share?.dictionary)])
        } catch {
            call.reject("The shared item could not be read", "KEYCHAIN", error)
        }
    }

    /// Up to `length` bytes (at most 512 KiB) of a staged shared file from `offset`, as base64: `{data, eof, size}`.
    /// The file is named by its batch and its id (UUIDs), never by a path.
    @objc func shareFileReadChunk(_ call: CAPPluginCall) {
        guard let batchId = call.getString("batchId"), let id = call.getString("id"),
              let offset = (call.options["offset"] as? NSNumber)?.int64Value,
              let length = (call.options["length"] as? NSNumber)?.intValue else {
            call.reject("Not a shared file's piece", "BAD_VALUE")
            return
        }
        guard let shareFiles else {
            call.reject("Shared files are not available", "NOT_FOUND")
            return
        }
        shareQueue.async {
            do {
                let chunk = try shareFiles.readChunk(batchId: batchId, id: id, offset: offset, length: length)
                call.resolve(["data": chunk.data.base64EncodedString(), "eof": chunk.eof, "size": Int(chunk.size)])
            } catch ShareFileError.badValue {
                call.reject("Not a shared file's piece", "BAD_VALUE")
            } catch ShareFileError.notFound {
                call.reject("No such shared file", "NOT_FOUND")
            } catch {
                call.reject("The shared file could not be read", "IO", error)
            }
        }
    }

    /// Lets a share's staged files go, once the web has read them (or given up).
    @objc func shareFileRelease(_ call: CAPPluginCall) {
        guard let batchId = call.getString("batchId"), ShareFileStore.isUUID(batchId) else {
            call.reject("Not a shared batch", "BAD_VALUE")
            return
        }
        guard let shareFiles else {
            call.resolve([:])
            return
        }
        shareQueue.async {
            do {
                try shareFiles.release(batchId: batchId)
                call.resolve([:])
            } catch {
                call.reject("The shared files could not be removed", "IO", error)
            }
        }
    }

    /// Where a share or a Shortcut may go: `{assistantName?, projects: [{id, name, glyph?, picture?}], pictures?, clear?}`,
    /// checked (`ShareTargets`) and kept for the share extension and the App Intents. `pictures`: those the page has not
    /// sent before, kept on disk (`ShareIconStore`) while a project names them. `clear: true` forgets it all.
    @objc func syncShareTargets(_ call: CAPPluginCall) {
        if call.getBool("clear") == true {
            forgetShareTargets()
            call.resolve([:])
            return
        }
        let raw = call.options["projects"] as? [Any] ?? []
        let projects: [ShareTargets.Project] = raw.compactMap { entry in
            guard let o = entry as? [String: Any], let id = o["id"] as? String, let name = o["name"] as? String else { return nil }
            // `glyph`: kept only when it is one the app draws; `picture`: only a hash (`ShareTargets.Project`).
            return ShareTargets.Project(id: id, name: name, glyph: o["glyph"] as? String, picture: o["picture"] as? String)
        }
        let targets = ShareTargets(assistantName: call.getString("assistantName"), projects: projects, updatedAt: IntentHandoff.nowMs())
        do {
            try targets.save(to: store)
        } catch {
            call.reject("The Keychain could not be written", "KEYCHAIN", error)
            return
        }
        // The places are kept before this returns, so a sign-out right after forgets them; the pictures in turn on
        // `shareQueue`, where its forgetting them comes after. Answered once they are there: the page then counts them sent.
        let pictures = (call.options["pictures"] as? [String: Any] ?? [:]).compactMapValues { $0 as? String }
        shareQueue.async { [shareIcons] in
            shareIcons?.sync(pictures, for: targets)
            call.resolve([:])
        }
        PillAppShortcuts.updateAppShortcutParameters()
    }

    /// What a Shortcut, Siri or the Action Button asked (`IntentHandoff`), taken once within five minutes:
    /// `{intent: {action, prompt?, destination?} | null}`.
    @objc func getPendingIntent(_ call: CAPPluginCall) {
        do {
            let intent = try IntentHandoff.take(from: store)
            call.resolve(["intent": orNull(intent?.dictionary)])
        } catch {
            call.reject("The Shortcut could not be read", "KEYCHAIN", error)
        }
    }

    /// Signed out: the destinations and their pictures, any waiting Shortcut, and any waiting share with its staged files go.
    private func forgetShareTargets() {
        try? ShareTargets.clear(from: store)
        // The projects last shared to are this pairing's too.
        try? ShareRecents.clear(from: store)
        try? store.delete(PillKeys.shareIntent)
        shareQueue.async { [shareFiles, shareIcons, store] in
            PendingShare.discard(from: store, files: shareFiles)
            shareIcons?.clear()
        }
        PillAppShortcuts.updateAppShortcutParameters()
    }

    // MARK: - Saving files

    /// Saves a file from the hub's address (`/files/stream/<ticket>`): fetched by the app straight to disk, then handed
    /// to the share sheet (Save to Files, AirDrop…). Only that address, over http or https, with no redirect elsewhere;
    /// only an answer that is the hub's file (200, with its `Content-Disposition`) is kept.
    @objc func fileSaveFromUrl(_ call: CAPPluginCall) {
        guard let text = call.getString("url"), let url = FileSave.streamURL(text) else {
            call.reject("Not the hub's file address", "BAD_URL")
            return
        }
        let name = FileSave.cleanName(call.getString("name"))
        let guardian = SameOriginRedirects(origin: url)
        let session = URLSession(configuration: .ephemeral, delegate: guardian, delegateQueue: nil)
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 60)
        request.httpShouldHandleCookies = false
        let task = session.downloadTask(with: request) { [weak self] temp, response, error in
            defer { session.finishTasksAndInvalidate() }
            guard let self else { return }
            guard error == nil, let temp, let http = response as? HTTPURLResponse, http.statusCode == 200,
                  http.value(forHTTPHeaderField: "Content-Disposition") != nil else {
                call.reject("The file could not be fetched", "FETCH", error)
                return
            }
            // The download's own file is gone once this returns: moved into a folder of its own first.
            let placed: URL
            do {
                placed = try self.fileQueue.sync {
                    self.reapIdleSaves()
                    FileSave.sweep(keeping: Set(self.fileSaves.keys))
                    return try FileSave.place(temp, name: name)
                }
            } catch {
                call.reject("The file could not be written", "WRITE", error)
                return
            }
            self.presentFile(placed, call)
        }
        task.resume()
    }

    /// Starts a save of bytes the page holds, sent in pieces: `{ id }`.
    @objc func fileSaveBegin(_ call: CAPPluginCall) {
        let name = FileSave.cleanName(call.getString("name"))
        let size = call.getDouble("size") ?? -1
        guard size.isFinite, size >= 0, size <= Double(FileSave.maxBytes), size == size.rounded() else {
            call.reject("A file's size is 0 to 2 GiB", "BAD_SIZE")
            return
        }
        fileQueue.async {
            self.reapIdleSaves()
            FileSave.sweep(keeping: Set(self.fileSaves.keys))
            guard self.fileSaves.count < FileSave.maxOpen else {
                call.reject("Too many files being saved at once", "BUSY")
                return
            }
            do {
                let save = try FileSave(name: name, size: Int64(size))
                self.fileSaves[save.id] = save
                call.resolve(["id": save.id])
            } catch {
                call.reject("The file could not be written", "WRITE", error)
            }
        }
    }

    /// One piece of a save, as base64 (at most 1 MiB once decoded), written after the ones before it.
    @objc func fileSaveChunk(_ call: CAPPluginCall) {
        guard let id = call.getString("id"), let text = call.getString("data"), text.utf8.count <= FileSave.maxChunkBase64,
              let data = Data(base64Encoded: text), data.count <= FileSave.maxChunk else {
            call.reject("A piece is base64 of at most 1 MiB", "BAD_CHUNK")
            return
        }
        fileQueue.async {
            guard let save = self.fileSaves[id] else {
                call.reject("No such save", "NO_SAVE")
                return
            }
            do {
                try save.write(data)
                call.resolve([:])
            } catch {
                self.fileSaves[id] = nil
                save.discard()
                call.reject("The file could not be written", "WRITE", error)
            }
        }
    }

    /// Ends a save once every piece is written, and hands the file to the share sheet.
    @objc func fileSaveFinish(_ call: CAPPluginCall) {
        guard let id = call.getString("id") else {
            call.reject("No such save", "NO_SAVE")
            return
        }
        fileQueue.async {
            guard let save = self.fileSaves.removeValue(forKey: id) else {
                call.reject("No such save", "NO_SAVE")
                return
            }
            do {
                try save.close()
            } catch {
                save.discard()
                call.reject("The file is not whole", "SIZE", error)
                return
            }
            self.presentFile(save.file, call)
        }
    }

    /// Lets go of a save and what it wrote. Resolves whether or not there was one.
    @objc func fileSaveAbort(_ call: CAPPluginCall) {
        let id = call.getString("id") ?? ""
        fileQueue.async {
            self.fileSaves.removeValue(forKey: id)?.discard()
            call.resolve([:])
        }
    }

    /// Lets go of saves no piece has reached for `FileSave.idleAfter` (a page closed mid-save). `fileQueue` only.
    private func reapIdleSaves() {
        let cutoff = Date().addingTimeInterval(-FileSave.idleAfter)
        for (id, save) in fileSaves where save.lastTouch < cutoff {
            fileSaves[id] = nil
            save.discard()
        }
    }

    /// Whether a sheet may be presented from `host` now: nothing presented over it or over the window's root (the
    /// SwiftUI host `MainViewController` lives in), even on its way out, and `host` itself neither coming nor going.
    /// UIKit drops a `present` made otherwise, with no completion, so it is checked before, never after: the share
    /// sheet's own presentation is deferred, its `presentingViewController` still nil when `present` returns.
    private static func canPresent(from host: UIViewController, in window: UIWindow) -> Bool {
        host.presentedViewController == nil
            && window.rootViewController?.presentedViewController == nil
            && !host.isBeingDismissed
            && !host.isBeingPresented
    }

    /// How long a sheet's `present` may take to put it up before it is taken as dropped. Far past any share sheet's
    /// slow first launch (its extensions are looked up out of process), so a real one is never cut short.
    static let presentGrace: TimeInterval = 15

    /// When the app last came to the front (`didBecomeActive`), on the clock `asyncAfter` keeps, which stops while the
    /// device sleeps: nil until it first does after this plugin loads. Main thread only.
    private static var lastActive: DispatchTime?

    /// Presents `controller` from `host`, the sheet latch already held (main thread). `presented` runs once UIKit has
    /// it up. Should UIKit drop the present silently anyway (no completion, and `presentGrace` later no presenter),
    /// `dropped` runs instead, so neither the latch nor the call is held forever. The returned item stands for that
    /// check, which ends once it is cancelled: by the present's completion, or by the sheet's own answer.
    private func presentHeld(_ controller: UIViewController, from host: UIViewController, presented: @escaping () -> Void,
                             dropped: @escaping () -> Void) -> DispatchWorkItem {
        let heal = DispatchWorkItem {}
        Self.healAfterGrace(heal, host: host, controller: controller, dropped: dropped)
        host.present(controller, animated: true) {
            heal.cancel()
            presented()
        }
        return heal
    }

    /// `presentHeld`'s check, `presentGrace` from now (or at `due`; main thread): nothing once `heal` is cancelled or
    /// the sheet is up; `dropped` once the sheet is gone, never shown. A sheet still held while the app is not in front
    /// is given another grace instead: a suspended app's clock runs on without it, so a sheet UIKit holds back until the
    /// app is back (a save finished just as it left) is never taken for dropped on return, its file let go under it.
    /// Nor is one checked soon after the app came back: it waits out a whole grace from that return, UIKit maybe only
    /// now putting up a sheet it deferred. A host in no window has no scene to wait on: dropped once that grace is out.
    private static func healAfterGrace(_ heal: DispatchWorkItem, host: UIViewController, controller: UIViewController,
                                       dropped: @escaping () -> Void, at due: DispatchTime? = nil) {
        // Weak, so a pending check keeps neither alive; a sheet gone is one never shown.
        DispatchQueue.main.asyncAfter(deadline: due ?? DispatchTime.now() + presentGrace) { [weak host, weak controller] in
            guard !heal.isCancelled else { return }
            if let controller, controller.presentingViewController != nil || host?.presentedViewController === controller {
                return
            }
            if let host, let controller {
                if let state = host.viewIfLoaded?.window?.windowScene?.activationState, state != .foregroundActive {
                    Self.healAfterGrace(heal, host: host, controller: controller, dropped: dropped)
                    return
                }
                if let back = Self.lastActive.map({ $0 + Self.presentGrace }), back > .now() {
                    Self.healAfterGrace(heal, host: host, controller: controller, dropped: dropped, at: back)
                    return
                }
            }
            dropped()
        }
    }

    /// The share sheet for a saved file (a popover at the web view's middle on iPad). One at a time: while it, or any
    /// other sheet, is up, a second save is refused `BUSY` (its file let go) and says nothing of being ready; so is one
    /// whose present UIKit dropped, found `presentGrace` later. Ready is said once UIKit has the sheet up. A file put
    /// away unshared goes at once; a shared one stays for the share extension that may still be reading it, until the
    /// hourly sweep.
    private func presentFile(_ file: URL, _ call: CAPPluginCall) {
        DispatchQueue.main.async {
            guard let host = self.bridge?.viewController, let window = host.viewIfLoaded?.window else {
                FileSave.discard(file)
                call.reject("No view to present from", "UNAVAILABLE")
                return
            }
            guard !self.presentingSheet, Self.canPresent(from: host, in: window) else {
                FileSave.discard(file)
                call.reject("Another sheet is open", "BUSY")
                return
            }
            self.presentingSheet = true
            let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
            if let popover = sheet.popoverPresentationController {
                popover.sourceView = host.view
                popover.sourceRect = CGRect(x: host.view.bounds.midX, y: host.view.bounds.midY, width: 0, height: 0)
                popover.permittedArrowDirections = []
            }
            var answered = false
            var heal: DispatchWorkItem?
            sheet.completionWithItemsHandler = { [weak self] _, completed, _, _ in
                heal?.cancel()
                heal = nil
                guard !answered else { return }
                answered = true
                self?.presentingSheet = false
                if !completed { FileSave.discard(file) }
                call.resolve(["completed": completed, "destination": "share"])
            }
            heal = self.presentHeld(sheet, from: host, presented: { [weak self] in
                self?.notifyListeners("fileSaveReady", data: [:])
            }, dropped: { [weak self] in
                guard !answered else { return }
                answered = true
                self?.presentingSheet = false
                FileSave.discard(file)
                call.reject("Another sheet is open", "BUSY")
            })
        }
    }

    // MARK: - Keyboard

    @objc func keyboardInset(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            call.resolve(["height": self.keyboardHeight, "bar": self.keyboardBar])
        }
    }

    @objc private func keyboardWillChange(_ note: Notification) {
        guard let frame = (note.userInfo?[UIResponder.keyboardFrameEndUserInfoKey] as? NSValue)?.cgRectValue,
              let view = bridge?.viewController?.view, let screen = view.window?.screen else { return }
        // The end frame is in screen coordinates; what matters is how much of the web view it covers: none once it no
        // longer stands on the foot (an iPad's undocked, split or floating keyboard, or an empty end frame).
        let covered = view.convert(frame, from: screen.coordinateSpace)
        let overlap = covered.intersection(view.bounds)
        let onFoot = !overlap.isEmpty && Self.standsOnFoot(covered, in: view.bounds, safeBottom: view.safeAreaInsets.bottom)
        // Measured from the foot: a bar held just above it (iPadOS's hovering Shortcuts Bar) leaves a gap under it the
        // composer cannot use either, so the gap counts. With it a tall bar can say more than the page's keyboard floor
        // (80pt): `bar` says what it is, so the page never takes it for the keys.
        let height = onFoot ? Double(view.bounds.maxY - overlap.minY) : 0
        setKeyboardHeight(max(0, min(Double(view.bounds.height), height)), bar: Self.isBar(covered, onFoot: onFoot), durationMs: Self.animationMs(note))
    }

    /// A bar of the keys' (an iPad's Shortcuts Bar, an iPhone's with a hardware keyboard), not the keys: on the foot, and
    /// itself no taller than a bar (its own height; the gap under a hovering one is not its).
    static func isBar(_ covered: CGRect, onFoot: Bool) -> Bool {
        return onFoot && covered.height <= 96
    }

    /// The keys, or a bar of theirs, stand on the web view's foot: docked flush with it, or an iPad's Shortcuts Bar
    /// (Undo, Redo, Paste, the suggestions: 44-69pt, shown with a hardware keyboard and grown by anything to paste)
    /// held just above it, inside the home indicator's band, over the composer. A keyboard undocked, split or floating
    /// mid-screen, and anything small or narrow, is neither.
    static func standsOnFoot(_ covered: CGRect, in bounds: CGRect, safeBottom: CGFloat) -> Bool {
        guard !covered.isEmpty else { return false }
        if covered.maxY >= bounds.maxY - 1 { return true }
        let band = max(24, safeBottom + 12)
        return covered.maxY >= bounds.maxY - band && covered.height <= 96 && covered.width >= min(bounds.width * 0.3, 240)
    }

    @objc private func keyboardWillHide(_ note: Notification) {
        setKeyboardHeight(0, bar: false, durationMs: Self.animationMs(note))
    }

    /// How long the keyboard takes to get where it is going, in ms: 0 when it does not animate (a hardware keyboard,
    /// the end of an interactive dismissal), UIKit's usual 250 when it does not say.
    private static func animationMs(_ note: Notification) -> Int {
        let seconds = (note.userInfo?[UIResponder.keyboardAnimationDurationUserInfoKey] as? NSNumber)?.doubleValue ?? 0.25
        guard seconds.isFinite else { return 250 }
        // Clamped as a Double first: a huge value never reaches `Int(_:)`, which would trap.
        return Int(min(1000, max(0, seconds * 1000)).rounded())
    }

    /// Main thread (UIKit posts the keyboard's notifications there). The page is told at once, with the keyboard's own
    /// length, so its foot slides with the keys from their first frame (`shell/viewport.ts`).
    private func setKeyboardHeight(_ height: Double, bar: Bool, durationMs: Int) {
        // WebKit's own reveal of the focused field, started with the keyboard, cancelled before it moves the page (as
        // `DocumentScrollLock` holds it in `MainViewController`); a zoomed page is left where it is.
        if let scrollView = bridge?.webView?.scrollView, scrollView.zoomScale <= 1.01 {
            if scrollView.contentInset != .zero {
                scrollView.contentInset = .zero
            }
            if scrollView.contentOffset != .zero {
                scrollView.setContentOffset(.zero, animated: false)
            }
        }
        let rounded = height.rounded()
        let saidBar = bar && rounded > 0
        guard rounded != keyboardHeight || saidBar != keyboardBar else { return }
        keyboardHeight = rounded
        keyboardBar = saidBar
        notifyListeners("keyboardInset", data: ["height": rounded, "bar": saidBar, "duration": durationMs])
    }

    // MARK: - Voice

    /// The microphone only, as on Android: dictation records here and the hub turns it into text, so the phone never
    /// asks for (or links) on-device speech recognition.
    @objc func voiceRequestPermission(_ call: CAPPluginCall) {
        requestMicrophone { granted in
            call.resolve(["state": granted ? "granted" : "denied"])
        }
    }

    private func requestMicrophone(_ done: @escaping (Bool) -> Void) {
        AVAudioApplication.requestRecordPermission(completionHandler: done)
    }

    // MARK: - Appearance

    /// The page's theme (`ink` Dark, `paper` Light) for the app's own chrome: the interface style, the status bar and
    /// the ground behind the web view. `followsSystem` (System in the page) leaves the style unpinned. `ground`, and
    /// `inkGround` and `paperGround` for both modes (`#RRGGBB`): a palette's own; none of them, Pill Default's.
    @objc func setAppearance(_ call: CAPPluginCall) {
        guard let appearance = ChromeAppearance(
            mode: call.getString("mode"),
            followsSystem: call.getBool("followsSystem") ?? false,
            ground: call.getString("ground"),
            inkGround: call.getString("inkGround"),
            paperGround: call.getString("paperGround")
        ) else {
            call.reject("mode must be ink or paper")
            return
        }
        DispatchQueue.main.async {
            (self.bridge?.viewController as? MainViewController)?.applyAppearance(appearance)
            call.resolve([:])
        }
    }

    // MARK: - Clipboard

    /// Puts text on the device's clipboard. The web view's own refuses a write once the page has waited for anything
    /// (a machine's clipboard, over the hub). Never logged: it may be a password. `sensitive`: kept to this device, never
    /// handed on to the member's others (Universal Clipboard).
    @objc func clipboardWrite(_ call: CAPPluginCall) {
        guard let text = call.getString("text"), !text.isEmpty else {
            call.reject("text must be words to copy")
            return
        }
        let sensitive = call.getBool("sensitive") ?? false
        DispatchQueue.main.async {
            if sensitive {
                UIPasteboard.general.setItems([[UTType.utf8PlainText.identifier: text]], options: [.localOnly: true])
            } else {
                UIPasteboard.general.string = text
            }
            call.resolve(["ok": true])
        }
    }

    /// The text on the device's clipboard, for a press of the member's own (Paste): `ok` with it, `empty` with none on
    /// it, `blocked` where there is some and iOS gave none: it asks them itself over another app's words, and they said
    /// no. Whether there is any is asked first, which iOS answers without asking them.
    @objc func clipboardRead(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            let board = UIPasteboard.general
            let holds = board.hasStrings
            guard let text = board.string else {
                call.resolve(["status": holds ? "blocked" : "empty"])
                return
            }
            call.resolve(text.isEmpty ? ["status": "empty"] : ["status": "ok", "text": text])
        }
    }

    // MARK: - Selected words

    /// What the system's edit menu over the page's selected words offers beside Copy (`MainViewController.buildMenu`),
    /// until it is said again.
    @objc func setSelectionActions(_ call: CAPPluginCall) {
        let next = SelectionActions(cite: call.getBool("cite") ?? false, vocab: call.getBool("vocab") ?? false)
        DispatchQueue.main.async {
            self.offerSelectionActions(next)
            call.resolve(["supported": true])
        }
    }

    /// Main thread only.
    private func offerSelectionActions(_ next: SelectionActions) {
        (bridge?.viewController as? MainViewController)?.offerSelectionActions(next)
    }

    func selectionActionChosen(_ action: String) {
        notifyListeners("selectionAction", data: ["action": action])
    }

    // MARK: - Media proxy

    /// The loopback media proxy (`PillCore.LoopbackMediaProxy`): `{ port, token }` for `http://127.0.0.1:<port>/m/<id>?t=`
    /// and its bridge `ws://127.0.0.1:<port>/bridge?t=`, so `AVPlayer` reads a pill.link file by byte ranges. Started on
    /// the first call and kept for the app's life; asked again after the app comes back, it may answer a new port (the
    /// system can tear a listener down while the app is suspended). The token is never logged.
    @objc func mediaProxyInfo(_ call: CAPPluginCall) {
        LoopbackMediaProxy.shared.info { result in
            switch result {
            case .success(let info):
                call.resolve(["port": Int(info.port), "token": info.token])
            case .failure(let error):
                call.reject("The media proxy could not start", "PROXY", error)
            }
        }
    }

    // MARK: - Sign-ins

    /// Listens on 127.0.0.1 for a sign-in's return and, given `authorize_url`, opens that page in a Safari sheet over the
    /// app once it does: `{ status: "listening", id, port }`, `{ status: "port_in_use" }` or `{ status: "error", detail }`.
    /// How it ends is the `oauthCapture` event, once. A newer one ends the one before it.
    @objc func oauthCaptureStart(_ call: CAPPluginCall) {
        let failed = { (detail: String) in call.resolve(["status": "error", "detail": detail]) }
        // JSON's `true` and `false` are `NSNumber`s too, never numbers here.
        let number = { (key: String) -> Double? in
            guard let value = call.options[key] as? NSNumber, CFGetTypeID(value) != CFBooleanGetTypeID() else { return nil }
            return value.doubleValue
        }
        let ask: OauthCaptureAsk
        switch OauthCaptureAsk.check(host: call.getString("host"), port: number("port"), path: call.getString("path"),
                                     state: call.getString("state"), ttlMs: number("ttl_ms")) {
        case .success(let checked): ask = checked
        case .failure(let refusal): return failed(refusal.detail)
        }
        var page: URL?
        if let text = call.getString("authorize_url") {
            guard let url = OauthLink.authorizeURL(text) else { return failed("not a sign-in page") }
            page = url
        }
        DispatchQueue.main.async {
            self.signInTurn += 1
            let turn = self.signInTurn
            // An older sign-in's sheet makes way for this one's.
            self.closeSignInSheet {
                guard turn == self.signInTurn else { return failed(Self.signInReplaced) }
                self.oauthCapture.start(ask) { started in
                    DispatchQueue.main.async {
                        // A newer one was asked for, or the page left, while this one was bound: it opens nothing. Its page
                        // never learns the id, so a cancel cannot have come first.
                        guard turn == self.signInTurn else {
                            if case .listening(let id, _) = started { self.oauthCapture.end(id) }
                            return failed(Self.signInReplaced)
                        }
                        switch started {
                        case .listening(let id, let port):
                            self.signInId = id
                            if let page, !self.presentSignIn(page, id) {
                                self.signInId = nil
                                self.oauthCapture.end(id)
                                return failed("another sheet is open")
                            }
                            call.resolve(["status": "listening", "id": id, "port": Int(port)])
                        case .portInUse:
                            call.resolve(["status": "port_in_use"])
                        case .failed(let detail):
                            failed(detail)
                        }
                    }
                }
            }
        }
    }

    /// Stops a capture; its port is free once this answers. False for one that ended already.
    @objc func oauthCaptureCancel(_ call: CAPPluginCall) {
        oauthCapture.end(call.getString("id") ?? "") { call.resolve(["cancelled": $0]) }
    }

    /// Main thread. The sign-in page in a Safari sheet, with Safari's own cookies kept out of the app's reach. False when
    /// another sheet is up.
    private func presentSignIn(_ page: URL, _ id: String) -> Bool {
        guard let host = bridge?.viewController, let window = host.viewIfLoaded?.window,
              !presentingSheet, Self.canPresent(from: host, in: window) else { return false }
        presentingSheet = true
        let safari = SFSafariViewController(url: page)
        safari.delegate = self
        safari.dismissButtonStyle = .cancel
        safari.modalPresentationStyle = .pageSheet
        // Put away by its button alone: a stray swipe never loses a sign-in.
        safari.isModalInPresentation = true
        let sheet = SignInSheet(safari)
        signInSheet = sheet
        _ = presentHeld(safari, from: host, presented: { sheet.isUp = true }, dropped: { [weak self] in
            guard let self, self.signInSheet === sheet else { return }
            self.signInSheet = nil
            self.presentingSheet = false
            self.oauthCapture.end(id, kind: .error, detail: "the sign-in page could not be shown")
        })
        return true
    }

    private static let signInReplaced = "another sign-in was started"

    /// Main thread. Puts the sign-in's sheet away, if it is up; `then` once it is gone, or one already on its way out is.
    private func closeSignInSheet(then: @escaping () -> Void) {
        if signInSheetGone != nil {
            signInSheetGone?.append(then)
            return
        }
        guard let sheet = signInSheet else { return then() }
        let gone = signInSheetLeaves(then)
        // Already signed in there, the return can come before the sheet is up, when UIKit drops a dismiss. From its
        // presenter: Safari's own `dismiss` would put away only what is over it (a share sheet), if anything is.
        sheet.whenUp {
            guard let presenter = sheet.safari.presentingViewController else { return gone() }
            presenter.dismiss(animated: true, completion: gone)
        }
    }

    /// Main thread. The sign-in's sheet is on its way out: the latch is held, and `then` waits, until the returned block
    /// is run, or 2 seconds, so the page is told whatever becomes of the animation.
    private func signInSheetLeaves(_ then: @escaping () -> Void = {}) -> () -> Void {
        signInSheet = nil
        signInSheetGone = [then]
        var isGone = false
        let gone = { [weak self] in
            guard !isGone else { return }
            isGone = true
            guard let self else { return }
            self.presentingSheet = false
            let waiting = self.signInSheetGone ?? []
            self.signInSheetGone = nil
            waiting.forEach { $0() }
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2, execute: gone)
        return gone
    }

    /// Main thread. A capture ended: its sheet goes, then the page is told, so what it shows next is not under the sheet.
    private func signInEnded(_ event: OauthCapture.Event) {
        let isCurrent = event.id == signInId
        let tell = { [weak self] in
            var data: [String: Any] = ["id": event.id, "kind": event.kind.rawValue]
            data["query"] = event.query
            data["detail"] = event.detail
            self?.notifyListeners("oauthCapture", data: data)
            // Only now: given back sooner, the app could be suspended before its page is told, and the code age.
            if isCurrent { self?.releaseSignInGrace() }
        }
        guard isCurrent else { return tell() }
        signInId = nil
        closeSignInSheet(then: tell)
    }

    /// Main thread. The page that asked is gone, and nobody is left to tell.
    private func signInPageLeft() {
        signInTurn += 1
        oauthCapture.pageLeft()
        signInId = nil
        releaseSignInGrace()
        closeSignInSheet {}
        if let session = authSession {
            authSession = nil
            authLink = nil
            presentingSheet = false
            session.cancel()
        }
    }

    /// Main thread. Put away mid sign-in (an authenticator app, a code in Mail): iOS gives about 30 seconds, in which it
    /// goes on listening. Suspended after that, it listens again as soon as the app is back.
    private func holdSignIn() {
        oauthCapture.enteredBackground()
        guard signInId != nil, signInGrace == .invalid else { return }
        signInGrace = UIApplication.shared.beginBackgroundTask(withName: "dev.pill.app.sign-in") { [weak self] in
            self?.oauthCapture.backgroundTimeEnded()
            self?.releaseSignInGrace()
        }
        if signInGrace == .invalid { oauthCapture.backgroundTimeEnded() }
    }

    private func releaseSignInGrace() {
        guard signInGrace != .invalid else { return }
        UIApplication.shared.endBackgroundTask(signInGrace)
        signInGrace = .invalid
    }

    /// Whether a sign-in may come back to the app's own page and be taken by this app. Never yet: iOS first asks
    /// https://app.pill.link/.well-known/apple-app-site-association whose app this is, which is there only once a stable
    /// release has put it there. Until then sign-ins stay on the loopback. itm_01MAVNBR8JZCPH9V8K64T8JY6Z turns it on, with
    /// the two entitlements for `app.pill.link`.
    @objc func oauthLinkReady(_ call: CAPPluginCall) {
        call.resolve(["ready": false])
    }

    /// The system's sign-in session, for a provider that comes back to `pill://oauth-callback` (`callback_scheme`) or to the
    /// app's own page (`callback_url`, `OauthLink.appCallback` alone): Safari's own sign-ins, and no listener. `{ status: "caught", query }`, `{ status: "cancelled" }` or `{ status: "error", detail }`. Only a
    /// return with the one `state` the page was opened with is caught.
    @objc func oauthAuthSessionStart(_ call: CAPPluginCall) {
        let failed = { (detail: String) in call.resolve(["status": "error", "detail": detail]) }
        let onPage = call.getString("callback_url") == OauthLink.appCallback
        guard onPage || call.getString("callback_scheme") == OauthLink.scheme else { return failed("not a scheme of this app") }
        guard let page = call.getString("authorize_url").flatMap(OauthLink.authorizeURL), let state = OauthLink.state(of: page) else {
            return failed("not a sign-in page")
        }
        DispatchQueue.main.async {
            guard let host = self.bridge?.viewController, let window = host.viewIfLoaded?.window,
                  !self.presentingSheet, Self.canPresent(from: host, in: window) else { return failed("another sheet is open") }
            var session: ASWebAuthenticationSession?
            var isOver = false
            let ended: ASWebAuthenticationSession.CompletionHandler = { [weak self] url, error in
                DispatchQueue.main.async {
                    // Its return came as the app's link, and it was put away for it.
                    guard !isOver else { return }
                    isOver = true
                    // Not one a page that left had up: another sheet may hold the latch by now.
                    if let self, let session, self.authSession === session {
                        self.authSession = nil
                        self.authLink = nil
                        self.presentingSheet = false
                    }
                    session = nil
                    if let url {
                        guard let query = OauthLink.returned(url.absoluteString, state: state) else { return failed("not this sign-in's return") }
                        call.resolve(["status": "caught", "query": query])
                    } else if OauthLink.isClosed(error as NSError?, domain: ASWebAuthenticationSessionError.errorDomain, cancelled: ASWebAuthenticationSessionError.Code.canceledLogin.rawValue) {
                        call.resolve(["status": "cancelled"])
                    } else {
                        failed("the sign-in page could not be shown")
                    }
                }
            }
            if !onPage {
                session = ASWebAuthenticationSession(url: page, callbackURLScheme: OauthLink.scheme, completionHandler: ended)
            } else {
                session = ASWebAuthenticationSession(url: page, callback: .https(host: OauthLink.appHost, path: OauthLink.appPath), completionHandler: ended)
            }
            // Safari's own sign-ins, so one already signed in there is one tap here.
            session?.prefersEphemeralWebBrowserSession = false
            session?.presentationContextProvider = self
            self.authSession = session
            self.authLink = { [weak self] link in
                guard !isOver, let query = OauthLink.returned(link, state: state) else { return false }
                isOver = true
                self?.authSession = nil
                self?.authLink = nil
                self?.presentingSheet = false
                session?.cancel()
                session = nil
                call.resolve(["status": "caught", "query": query])
                return true
            }
            self.presentingSheet = true
            // Refused, its handler is not called.
            if session?.start() != true {
                isOver = true
                self.authSession = nil
                self.authLink = nil
                self.presentingSheet = false
                session = nil
                failed("the sign-in page could not be shown")
            }
        }
    }

    // MARK: - Links and lifecycle

    @objc func appUrlOpen(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            call.resolve(["url": orNull(PillLinks.shared.takeLaunch())])
        }
    }

    @objc private func didOpenURL(_ note: Notification) {
        guard let object = note.object as? [String: Any], let url = object["url"] as? URL else { return }
        #if DEBUG
        if WidgetDebugPreview.handle(url) { return }
        #endif
        let text = url.absoluteString
        // A sign-in's return is for its own session alone, never a link for the page.
        if OauthLink.isReturn(text) { return DispatchQueue.main.async { self.signInLinkCame(text, url) } }
        DispatchQueue.main.async { PillLinks.shared.open(text) }
    }

    /// Main thread. A sign-in's return that iOS gave the app: the session's up now, or one begun in the browser, whose tab
    /// is waiting there. That one goes back to it, once: iOS opens an app's own link in the browser when the app asks.
    private func signInLinkCame(_ text: String, _ url: URL) {
        if authLink?(text) == true { return }
        guard OauthLink.browsers(text) != nil, linkGivenBack != text else { return }
        linkGivenBack = text
        UIApplication.shared.open(url)
    }

    @objc private func didBecomeActive(_ note: Notification) {
        // Posted on the main thread: a sheet's pending check counts its grace from here (`healAfterGrace`).
        Self.lastActive = .now()
        // How it came back (`ResumeInfo`): after a glance at Notification Center the page only asks its line.
        notifyListeners("resume", data: ["fromBackground": didEnterBackground])
        didEnterBackground = false
        offerPendingShare()
        openPendingWidgetLink()
        // Back in front: the Taptic Engine let its preparation go meanwhile, so the next tap is warmed again.
        warmHaptics()
    }

    /// The page says again what its selected words may do once it is back (`resume`).
    @objc private func resigningActive(_ note: Notification) {
        offerSelectionActions(.none)
    }

    @objc private func enteredBackground(_ note: Notification) {
        didEnterBackground = true
        // Told at once: the web view may say nothing, and `pillbackgroundexpiring` comes only as the grace ends.
        notifyListeners("background", data: [:])
        offstage.left()
        holdSignIn()
    }

    @objc private func enteringForeground(_ note: Notification) {
        releaseSignInGrace()
        oauthCapture.enteringForeground()
    }

    // MARK: - In-app UI update

    @objc private func otaChanged(_ note: Notification) {
        guard let state = note.object as? [String: Any] else { return }
        // Posted from whichever thread changed it, and the web view is the main thread's. Always queued, never `onMain`'s
        // at once: a change made on the main thread would then pass one still waiting for it, and the page keep the older.
        DispatchQueue.main.async { [weak self] in self?.notifyListeners("otaStateChanged", data: state) }
    }

    @objc func otaGetState(_ call: CAPPluginCall) {
        call.resolve(PillOtaEngine.manager.state().json)
    }

    /// Answers once the check is over, a newer UI staged or not: what went wrong is the state's `lastError`.
    @objc func otaCheckNow(_ call: CAPPluginCall) {
        PillOtaEngine.manager.checkNow { call.resolve($0.json) }
    }

    /// The page is loaded anew right after it is answered.
    @objc func otaApplyStaged(_ call: CAPPluginCall) {
        let folder = PillOtaEngine.manager.applyStaged()
        call.resolve(["applied": folder != nil])
        if let folder { DispatchQueue.main.async { PillOta.shared.load(folder) } }
    }

    @objc func otaConfirmBoot(_ call: CAPPluginCall) {
        call.resolve(["confirmed": PillOtaEngine.manager.confirmBoot()])
    }

    @objc func otaRollbackToBundled(_ call: CAPPluginCall) {
        let was = PillOtaEngine.manager.rollbackToBundled()
        call.resolve(["rolledBack": was])
        if was { DispatchQueue.main.async { PillOta.shared.load(nil) } }
    }

    // MARK: - Store rating

    /// The App Store's own rating sheet over the app: `requested` is false with no scene in front to put it on. iOS
    /// decides whether it is drawn (at most three times a year), and never says so, nor what was said in it.
    @objc func requestReview(_ call: CAPPluginCall) {
        DispatchQueue.main.async {
            let own = self.bridge?.viewController?.viewIfLoaded?.window?.windowScene
            let scenes = [own].compactMap { $0 } + UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
            guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) else {
                call.resolve(["requested": false])
                return
            }
            AppStore.requestReview(in: scene)
            call.resolve(["requested": true])
        }
    }

    // MARK: - Hidden drawing view

    /// As the page reads it: an answer, or one word of `OffstageFault`'s, in the message itself.
    private static func offstageSays(_ call: CAPPluginCall) -> OffstageDesk.Tell {
        return { told in
            switch told {
            case let .opened(sessionId, drawn, title, blurb): call.resolve(["sessionId": sessionId, "drawn": drawn, "title": title, "blurb": blurb])
            case let .painted(png): call.resolve(["pngBase64": png])
            case let .refused(why): call.reject(why.rawValue, why.rawValue.uppercased())
            }
        }
    }

    /// Opens a file's text in that view, begun if there is none: `{ sessionId, drawn, title, blurb }`.
    @objc func offstageOpen(_ call: CAPPluginCall) {
        offstage.ask({
            OffstageAsk(OffstageOpen(
                sessionId: call.getString("sessionId"), code: call.getString("code") ?? "", kind: call.getString("as") ?? "",
                text: call.getString("text") ?? "", side: call.getDouble("side") ?? .nan, timeoutMs: call.getDouble("timeoutMs")
            ))
        }, Self.offstageSays(call))
    }

    /// Paints what is open: `{ pngBase64 }`, `across` by `down`.
    @objc func offstagePaint(_ call: CAPPluginCall) {
        offstage.ask({
            let number = { (key: String) in call.getDouble(key) ?? .nan }
            return OffstageAsk(OffstagePaint(
                sessionId: call.getString("sessionId") ?? "", across: number("across"), down: number("down"),
                x: number("x"), y: number("y"), w: number("w"), h: number("h"), timeoutMs: call.getDouble("timeoutMs")
            ))
        }, Self.offstageSays(call))
    }

    /// Takes the view down; with `kill`, whatever it is doing.
    @objc func offstageClose(_ call: CAPPluginCall) {
        offstage.close(sessionId: call.getString("sessionId"), kill: call.getBool("kill") ?? false) { call.resolve() }
    }

    // MARK: - Widgets

    /// Widget writes and clears, one at a time and in the order they were asked.
    private static let widgetQueue = DispatchQueue(label: "dev.pill.app.widgets")
    /// Bumped by every clear (under `widgetLock`): a write asked for before it is dropped, so a sign-out is final.
    private static var widgetGeneration = 0
    private static let widgetLock = NSLock()
    /// `widgetQueue` only: the first write after a launch reloads every widget even when the file says the same (a
    /// widget that could not read it before the first unlock is waiting for that).
    private static var widgetsReloadedThisLaunch = false

    private static func currentWidgetGeneration() -> Int {
        widgetLock.lock()
        defer { widgetLock.unlock() }
        return widgetGeneration
    }

    /// The snapshot the widgets draw, from the web app (`platform/widgetSnapshot.ts`): read strictly, written sanitized
    /// to the App Group, and every widget reloaded when it changed. `{ ok: false }` for one refused (or dropped by a
    /// clear asked after it).
    @objc func widgetsSync(_ call: CAPPluginCall) {
        guard let text = call.getString("snapshot"), let snapshot = WidgetSnapshot.decode(text), let url = WidgetStore.url else {
            call.resolve(["ok": false])
            return
        }
        let generation = Self.currentWidgetGeneration()
        Self.widgetQueue.async {
            guard generation == Self.currentWidgetGeneration() else {
                call.resolve(["ok": false])
                return
            }
            let first = !Self.widgetsReloadedThisLaunch
            if WidgetSnapshotFile.read(at: url) == snapshot {
                if first {
                    Self.widgetsReloadedThisLaunch = true
                    Self.reloadWidgets()
                }
                call.resolve(["ok": true])
                return
            }
            let ok = WidgetSnapshotFile.write(snapshot, to: url)
            if ok {
                Self.widgetsReloadedThisLaunch = true
                Self.reloadWidgets()
            }
            call.resolve(["ok": ok])
        }
    }

    /// Signed out, or the hub forgotten: the widgets go back to their quiet state, and no write asked before stands.
    @objc func widgetsClear(_ call: CAPPluginCall) {
        Self.widgetLock.lock()
        Self.widgetGeneration += 1
        Self.widgetLock.unlock()
        Self.widgetQueue.async {
            if let url = WidgetStore.url { WidgetSnapshotFile.clear(at: url) }
            Self.reloadWidgets()
            call.resolve(["ok": true])
        }
    }

    private static func reloadWidgets() {
        #if canImport(WidgetKit)
        WidgetCenter.shared.reloadAllTimelines()
        #endif
    }

    /// A link a widget's button left in the App Group, opened as any `pill://` link is (the web app checks it again).
    func openPendingWidgetLink() {
        onMain {
            guard let link = WidgetPendingLink.take() else { return }
            PillLinks.shared.open(link)
        }
    }

    /// The share extension keeps what was shared and never opens Pill, so whenever Pill loads, comes to the front, or
    /// hears the extension's "saved" notification with a share waiting, it offers `pill://share`, the link the web app
    /// takes it on (`getPendingShare`, once: a second offer finds nothing). Never in place of a launch link that is
    /// already waiting.
    private func offerPendingShare() {
        guard PendingShare.isWaiting(in: store) else { return }
        onMain { PillLinks.shared.offer("pill://share") }
    }

    /// Woken in the back to fetch: the page checks its line and catches up, still hidden.
    @objc private func syncWake(_ note: Notification) {
        onMain { [weak self] in self?.bridge?.triggerWindowJSEvent(eventName: "pillsyncwake") }
    }

    /// The grace in the back is ending: the page saves its copy now. At once when already on the main thread (iOS's
    /// own expiry handler, after which the app is suspended).
    @objc private func backgroundExpiring(_ note: Notification) {
        onMain { [weak self] in self?.bridge?.triggerWindowJSEvent(eventName: "pillbackgroundexpiring") }
    }

    private func onMain(_ work: @escaping () -> Void) {
        if Thread.isMainThread { work() } else { DispatchQueue.main.async(execute: work) }
    }

    /// For `PillLinks`: whether the web app listens for links yet.
    func emitLink(_ url: String) -> Bool {
        guard hasListeners("appUrlOpen") else { return false }
        notifyListeners("appUrlOpen", data: ["url": url])
        return true
    }
}

extension PillNativePlugin: SFSafariViewControllerDelegate, ASWebAuthenticationPresentationContextProviding {
    /// Cancel on the sign-in's sheet (Safari puts it away itself): told at once, so the page asks for the address instead.
    public func safariViewControllerDidFinish(_ controller: SFSafariViewController) {
        guard controller === signInSheet?.safari else { return }
        // Safari is still sliding away: a sign-in started now waits for it.
        whenAway(controller, then: signInSheetLeaves())
        guard let id = signInId else { return }
        signInId = nil
        oauthCapture.end(id, detail: "the sign-in page was closed")
    }

    /// Main thread. `then` once UIKit has let the controller go (it tells only whoever dismissed it), or 2 seconds on.
    private func whenAway(_ controller: UIViewController, looks: Int = 40, then: @escaping () -> Void) {
        guard controller.presentingViewController != nil, looks > 0 else { return then() }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in
            self?.whenAway(controller, looks: looks - 1, then: then)
        }
    }

    public func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        bridge?.viewController?.viewIfLoaded?.window ?? ASPresentationAnchor()
    }
}

/// Hears the page itself being loaded anew (a reload, a new page in its place), and never an iframe: WebKit tells its
/// navigation delegate of the main frame's navigations alone. Stands before the delegate there was (Capacitor's
/// `WebViewDelegationHandler`, which the bridge owns), and passes everything on to it. Main thread only.
final class MainFrameNavigationWatch: NSObject, WKNavigationDelegate {
    private weak var forward: WKNavigationDelegate?
    private let onStart: () -> Void

    init(before forward: WKNavigationDelegate?, onStart: @escaping () -> Void) {
        self.forward = forward
        self.onStart = onStart
    }

    func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
        onStart()
        forward?.webView?(webView, didStartProvisionalNavigation: navigation)
    }

    override func responds(to aSelector: Selector!) -> Bool {
        super.responds(to: aSelector) || (forward?.responds(to: aSelector) ?? false)
    }

    override func forwardingTarget(for aSelector: Selector!) -> Any? {
        if let forward, forward.responds(to: aSelector) { return forward }
        return super.forwardingTarget(for: aSelector)
    }
}

/// A sign-in page's Safari sheet, and whether UIKit has it up yet (its present is deferred). Main thread only.
private final class SignInSheet {
    let safari: SFSafariViewController
    private var waiting: (() -> Void)?
    var isUp = false {
        didSet {
            waiting?()
            waiting = nil
        }
    }

    init(_ safari: SFSafariViewController) {
        self.safari = safari
    }

    /// `work` now, or as soon as it is up.
    func whenUp(_ work: @escaping () -> Void) {
        if isUp { work() } else { waiting = work }
    }
}

/// A missing value as JSON null rather than a missing key.
private func orNull(_ value: Any?) -> Any {
    value ?? NSNull()
}

/// A file being saved, in a folder of its own under `tmp/pill-downloads/<id>/`, named as the page asked (cleaned).
/// Its handle is used on `PillNativePlugin.fileQueue` only.
final class FileSave {
    /// At most this many saves are open at once; a piece is at most 1 MiB; a file at most 2 GiB.
    static let maxOpen = 4
    static let maxChunk = 1 << 20
    static let maxChunkBase64 = ((1 << 20) / 3 + 1) * 4
    static let maxBytes: Int64 = 2 << 30
    /// A name is at most this many characters, and this many UTF-8 bytes (APFS takes 255), its ending kept.
    static let maxNameCharacters = 180
    static let maxNameBytes = 240
    /// A folder left behind longer than this is removed.
    static let staleAfter: TimeInterval = 60 * 60
    /// An open save no piece has reached for this long is let go.
    static let idleAfter: TimeInterval = 15 * 60

    let id: String
    let file: URL
    let size: Int64
    private var written: Int64 = 0
    private let handle: FileHandle
    /// When a piece last reached it (`PillNativePlugin.reapIdleSaves`).
    private(set) var lastTouch = Date()

    init(name: String, size: Int64) throws {
        id = UUID().uuidString.lowercased()
        let dir = Self.root.appendingPathComponent(id, isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let path = dir.appendingPathComponent(name, isDirectory: false)
        guard FileManager.default.createFile(atPath: path.path, contents: nil) else { throw CocoaError(.fileWriteUnknown) }
        handle = try FileHandle(forWritingTo: path)
        file = path
        self.size = size
    }

    func write(_ data: Data) throws {
        guard written + Int64(data.count) <= size else { throw CocoaError(.fileWriteOutOfSpace) }
        try handle.write(contentsOf: data)
        written += Int64(data.count)
        lastTouch = Date()
    }

    /// Closes the file: whole only when every byte said at the start is written.
    func close() throws {
        try handle.close()
        guard written == size else { throw CocoaError(.fileReadCorruptFile) }
    }

    func discard() {
        try? handle.close()
        Self.discard(file)
    }

    static var root: URL {
        FileManager.default.temporaryDirectory.appendingPathComponent("pill-downloads", isDirectory: true)
    }

    /// Removes a saved file's own folder (never anything outside `pill-downloads`).
    static func discard(_ file: URL) {
        let dir = file.deletingLastPathComponent().standardizedFileURL
        guard dir.deletingLastPathComponent().standardizedFileURL.path == root.standardizedFileURL.path else { return }
        try? FileManager.default.removeItem(at: dir)
    }

    /// Moves a downloaded file into a folder of its own, under its name.
    static func place(_ temp: URL, name: String) throws -> URL {
        let dir = root.appendingPathComponent(UUID().uuidString.lowercased(), isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let file = dir.appendingPathComponent(name, isDirectory: false)
        try FileManager.default.moveItem(at: temp, to: file)
        return file
    }

    /// Removes folders older than `staleAfter`, but never one of an open save.
    static func sweep(keeping open: Set<String>) {
        let fm = FileManager.default
        guard let dirs = try? fm.contentsOfDirectory(at: root, includingPropertiesForKeys: [.contentModificationDateKey]) else { return }
        let cutoff = Date().addingTimeInterval(-staleAfter)
        for dir in dirs where !open.contains(dir.lastPathComponent) {
            let modified = (try? dir.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate ?? .distantPast
            if modified < cutoff { try? fm.removeItem(at: dir) }
        }
    }

    /// The hub's file address (`/files/stream/<ticket>`, under whatever path the hub is served from) over https, or over
    /// plain http only to a host `AllowedCleartextHosts` allows (this machine, the local network, the tailnet), with no user, password, query or fragment, and no `..` in its path. Nil for anything else (`isStreamFileUrl`).
    static func streamURL(_ text: String) -> URL? {
        guard text.utf8.count <= 4096, let c = URLComponents(string: text), let scheme = c.scheme?.lowercased(),
              scheme == "https" || scheme == "http", let host = c.host, !host.isEmpty,
              c.user == nil, c.password == nil, c.query == nil, c.fragment == nil,
              scheme == "https" || AllowedCleartextHosts.isAllowed(host) else { return nil }
        let path = c.percentEncodedPath
        guard !path.split(separator: "/").contains(where: { $0 == ".." || $0 == "." }),
              let marker = path.range(of: "/files/stream/", options: .backwards) else { return nil }
        let ticket = path[marker.upperBound...]
        guard !ticket.isEmpty, ticket.allSatisfy({ ("0"..."9").contains($0) || ("a"..."f").contains($0) }) else { return nil }
        return c.url
    }

    /// Whether two addresses are the same origin: scheme, host and port.
    static func sameOrigin(_ a: URL, _ b: URL) -> Bool {
        func port(_ u: URL) -> Int? { u.port ?? (u.scheme?.lowercased() == "https" ? 443 : u.scheme?.lowercased() == "http" ? 80 : nil) }
        return a.scheme?.lowercased() == b.scheme?.lowercased() && a.host?.lowercased() == b.host?.lowercased() && port(a) == port(b)
    }

    /// A file's name as it is saved, as `cleanFileName` in `platform/native.ts`: its last part only, no control or
    /// bidi characters, `_` for what Windows refuses, no leading dot, at most `maxNameCharacters` characters and
    /// `maxNameBytes` UTF-8 bytes with its ending kept; `file` when nothing is left.
    static func cleanName(_ raw: String?) -> String {
        let parts = (raw ?? "").split(whereSeparator: { $0 == "/" || $0 == "\\" }).map(String.init)
        let last = parts.last(where: { !$0.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }) ?? ""
        var scalars = String.UnicodeScalarView()
        for scalar in last.unicodeScalars {
            let v = scalar.value
            if v < 0x20 || (0x7F...0x9F).contains(v) || v == 0x200E || v == 0x200F || (0x202A...0x202E).contains(v) || (0x2066...0x2069).contains(v) {
                continue
            }
            if "<>:\"|?*".unicodeScalars.contains(scalar) {
                scalars.append("_")
            } else {
                scalars.append(scalar)
            }
        }
        var out = String(scalars).trimmingCharacters(in: .whitespacesAndNewlines)
        while let first = out.first, first == "." || first.isWhitespace { out.removeFirst() }
        let dot = out.lastIndex(of: ".")
        let ext = dot.map { String(out[$0...]) }.flatMap { $0.count <= 16 && $0.count < out.count ? $0 : nil } ?? ""
        var stem = String(out.dropLast(ext.count))
        while !stem.isEmpty && ((stem + ext).count > maxNameCharacters || (stem + ext).utf8.count > maxNameBytes) { stem.removeLast() }
        out = stem + ext
        return out.isEmpty ? "file" : out
    }
}

/// Follows a redirect only to the same origin's file address; anything else stops it (the answer is then not a 200).
final class SameOriginRedirects: NSObject, URLSessionTaskDelegate {
    private let origin: URL

    init(origin: URL) {
        self.origin = origin
    }

    func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                    newRequest request: URLRequest, completionHandler: @escaping (URLRequest?) -> Void) {
        guard let next = request.url, FileSave.streamURL(next.absoluteString) != nil, FileSave.sameOrigin(origin, next) else {
            completionHandler(nil)
            return
        }
        completionHandler(request)
    }
}

/// Links that open the app: a `pill://` link, a pill.link universal link, or a tapped notification's link. The first
/// that arrives before the web app listens is its launch link (`appUrlOpen`, taken once); once it listens, each one
/// is an `appUrlOpen` event. The web app checks every link itself before following it.
final class PillLinks {
    static let shared = PillLinks()

    /// Main thread only.
    weak var plugin: PillNativePlugin?
    private var launch: String?

    func open(_ url: String) {
        if plugin?.emitLink(url) == true { return }
        launch = url
    }

    /// As `open`, but before the web app listens it never takes the place of a launch link already waiting.
    func offer(_ url: String) {
        if plugin?.emitLink(url) == true { return }
        if launch == nil { launch = url }
    }

    func takeLaunch() -> String? {
        defer { launch = nil }
        return launch
    }
}

/// A full-screen camera view that reads one QR code. The only control is Cancel.
final class QRScannerViewController: UIViewController, AVCaptureMetadataOutputObjectsDelegate {
    var onFinish: ((String?) -> Void)?

    private let session = AVCaptureSession()
    private let sessionQueue = DispatchQueue(label: "dev.pill.app.qr")
    private var preview: AVCaptureVideoPreviewLayer?
    private var camera: AVCaptureDevice?
    private var rotationCoordinator: AVCaptureDevice.RotationCoordinator?
    private var rotationObservation: NSKeyValueObservation?
    private var finished = false
    private var ready = false

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = .black

        if let device = AVCaptureDevice.default(for: .video),
           let input = try? AVCaptureDeviceInput(device: device), session.canAddInput(input) {
            session.addInput(input)
            camera = device
            let output = AVCaptureMetadataOutput()
            if session.canAddOutput(output) {
                session.addOutput(output)
                output.setMetadataObjectsDelegate(self, queue: .main)
                if output.availableMetadataObjectTypes.contains(.qr) {
                    output.metadataObjectTypes = [.qr]
                    ready = true
                }
            }
        }

        let layer = AVCaptureVideoPreviewLayer(session: session)
        layer.videoGravity = .resizeAspectFill
        view.layer.addSublayer(layer)
        preview = layer
        trackRotation()

        var style = UIButton.Configuration.filled()
        style.title = NSLocalizedString("Cancel", comment: "")
        style.baseForegroundColor = .white
        style.baseBackgroundColor = UIColor.black.withAlphaComponent(0.5)
        style.cornerStyle = .capsule
        let cancel = UIButton(configuration: style)
        cancel.translatesAutoresizingMaskIntoConstraints = false
        cancel.addTarget(self, action: #selector(cancelTapped), for: .touchUpInside)
        view.addSubview(cancel)
        NSLayoutConstraint.activate([
            cancel.leadingAnchor.constraint(equalTo: view.safeAreaLayoutGuide.leadingAnchor, constant: 16),
            cancel.topAnchor.constraint(equalTo: view.safeAreaLayoutGuide.topAnchor, constant: 12),
            cancel.heightAnchor.constraint(greaterThanOrEqualToConstant: 44),
        ])
    }

    override func viewDidLayoutSubviews() {
        super.viewDidLayoutSubviews()
        preview?.frame = view.bounds
        applyRotation()
    }

    override func viewWillTransition(to size: CGSize, with coordinator: UIViewControllerTransitionCoordinator) {
        super.viewWillTransition(to: size, with: coordinator)
        coordinator.animate(alongsideTransition: { _ in self.applyRotation() }, completion: { _ in self.applyRotation() })
    }

    // MARK: Rotation

    /// The preview keeps the scene upright whichever way the phone or iPad is held (an iPad in landscape showed it on its
    /// side): the camera's own rotation coordinator, followed as it changes.
    private func trackRotation() {
        guard let camera, let preview else { return }
        let coordinator = AVCaptureDevice.RotationCoordinator(device: camera, previewLayer: preview)
        rotationCoordinator = coordinator
        rotationObservation = coordinator.observe(\.videoRotationAngleForHorizonLevelPreview, options: [.initial, .new]) { [weak self] _, _ in
            DispatchQueue.main.async { self?.applyRotation() }
        }
    }

    /// Main thread only.
    private func applyRotation() {
        guard let connection = preview?.connection, let coordinator = rotationCoordinator else { return }
        let angle = coordinator.videoRotationAngleForHorizonLevelPreview
        if connection.videoRotationAngle != angle, connection.isVideoRotationAngleSupported(angle) {
            connection.videoRotationAngle = angle
        }
    }

    override func viewDidAppear(_ animated: Bool) {
        super.viewDidAppear(animated)
        guard ready else {
            finish(nil)
            return
        }
        let session = session
        sessionQueue.async { session.startRunning() }
    }

    override func viewWillDisappear(_ animated: Bool) {
        super.viewWillDisappear(animated)
        let session = session
        sessionQueue.async { if session.isRunning { session.stopRunning() } }
    }

    func metadataOutput(_ output: AVCaptureMetadataOutput, didOutput metadataObjects: [AVMetadataObject], from connection: AVCaptureConnection) {
        guard let code = metadataObjects.lazy.compactMap({ $0 as? AVMetadataMachineReadableCodeObject }).first(where: { $0.type == .qr }),
              let text = code.stringValue, !text.isEmpty else { return }
        UINotificationFeedbackGenerator().notificationOccurred(.success)
        finish(text)
    }

    @objc private func cancelTapped() {
        finish(nil)
    }

    private func finish(_ text: String?) {
        guard !finished else { return }
        finished = true
        onFinish?(text)
        onFinish = nil
    }
}
