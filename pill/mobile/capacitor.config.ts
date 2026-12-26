// The Capacitor shell around the web client. Connect-only and bundled: the app loads `pill/client/app/dist` from
// inside its own binary (never a remote `server.url`) and pairs with a hub the way a browser does. A newer web client
// is taken only from Pill's own signed release (`OtaManager`, never in the foss flavor), unpacked on the phone. No node
// and no agent harness run on the phone.
import type { CapacitorConfig } from "@capacitor/cli";

const config: CapacitorConfig = {
  appId: "dev.pill.app",
  appName: "Pill",
  webDir: "../client/app/dist",
  // Bundled assets only. `hostname` and the schemes are Capacitor's defaults, written out so the page's origin
  // (`capacitor://localhost` on iOS, `https://localhost` on Android) is a decision, not an accident.
  server: {
    hostname: "localhost",
    iosScheme: "capacitor",
    androidScheme: "https",
  },
  // Capacitor logs every plugin call with its arguments in debug builds by default: vault values among them.
  loggingBehavior: "none",
  ios: {
    // The app's own delegate (QuickApproveHandler) answers notification taps and lock-screen actions.
    handleApplicationNotifications: false,
    contentInset: "never",
    // Off, so a live view's cross-origin frame (Browser Use's viewer, a Run Cloud simulator's signed viewer on
    // `*.run.cloud`) loads in WKWebView as it does in a browser. A frame never navigates the app's own page (its
    // sandbox has no `allow-top-navigation`), so no `allowNavigation` entry is needed for it.
    limitsNavigationsToAppBoundDomains: false,
    webContentsDebuggingEnabled: false,
  },
  android: {
    allowMixedContent: false,
    captureInput: false,
    webContentsDebuggingEnabled: false,
  },
};

export default config;
