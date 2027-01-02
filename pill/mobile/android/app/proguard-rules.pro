# R8 rules for the release build (`isMinifyEnabled = true` in build.gradle.kts), on top of
# proguard-android-optimize.txt and the consumer rules each library ships (Capacitor, AndroidX, Firebase, Tink).
#
# Everything below is reached by name rather than by a call R8 can follow: the manifest, WorkManager, Capacitor's
# bridge or reflection. AAPT already keeps manifest components by name; these rules say so explicitly, so a library
# whose consumer rules change, or a component started from somewhere AAPT does not see, never ships renamed or stripped.

# Stack traces from the field stay readable (with the mapping file); file names themselves are not shipped.
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile

# --- Manifest and WorkManager components -------------------------------------------------------------------------

# WorkManager builds a worker from its class name, stored in its database across app updates, through the
# (Context, WorkerParameters) constructor: a renamed or stripped worker would fail every periodic sync after an update.
-keep class dev.pill.app.SyncWorker {
    public <init>(android.content.Context, androidx.work.WorkerParameters);
}

# Started by FCM from the manifest's MESSAGING_EVENT service (play flavor only; matches nothing in foss).
-keep class dev.pill.app.PillFirebaseMessagingService { public <init>(); }

# Lock-screen Approve / Decline: the notification's PendingIntent names this receiver.
-keep class dev.pill.app.QuickApproveReceiver { public <init>(); }
-keep class dev.pill.app.ShareChosenReceiver { public <init>(); }

# Bound by the browser behind a sign-in's tab, by the name in the tab's intent.
-keep class dev.pill.app.SignInKeepAliveService { public <init>(); }

# The web view that is never shown, begun by the manifest's name for it, and the one method its page may call, by name.
-keep class dev.pill.app.OffstageService { public <init>(); }
-keepclassmembers class dev.pill.app.** { @android.webkit.JavascriptInterface <methods>; }

# "Share to Pill": the share sheet names this activity from the manifest's SEND / SEND_MULTIPLE filters.
-keep class dev.pill.app.share.ShareTargetActivity { public <init>(); }

# --- Capacitor bridge --------------------------------------------------------------------------------------------

# The web client calls PillNative's methods by their names (`voiceRequestPermission`, `vaultGet`...), which Capacitor
# finds by reflection from @PluginMethod, and permission results come back through @PermissionCallback by name.
-keep class dev.pill.app.PillNativePlugin {
    public <init>();
    @com.getcapacitor.PluginMethod public *;
    @com.getcapacitor.annotation.PermissionCallback *;
    @com.getcapacitor.annotation.ActivityCallback *;
}
-keep @com.getcapacitor.annotation.CapacitorPlugin class * {
    public <init>();
    @com.getcapacitor.PluginMethod public *;
    @com.getcapacitor.annotation.PermissionCallback *;
    @com.getcapacitor.annotation.ActivityCallback *;
}

# --- Tink (pill.push.v1 X25519) ----------------------------------------------------------------------------------

# Only Tink's subtle X25519 is called directly (PushCrypto). Tink reads its protobuf-lite messages' fields by
# reflection; keep them so a key or proto R8 thinks unused never breaks decryption of a push.
-keep class com.google.crypto.tink.subtle.X25519 { public *; }
-keepclassmembers class * extends com.google.crypto.tink.shaded.protobuf.GeneratedMessageLite { <fields>; }
# Compile-time-only annotations Tink references but never needs at run time.
-dontwarn com.google.errorprone.annotations.**
-dontwarn javax.annotation.**

# --- org.json ----------------------------------------------------------------------------------------------------

# org.json is the platform's own (android.jar), never bundled; the rule keeps R8 from ever treating a copy a
# dependency might bring as app code to rename (the push payload and quick-answer queue read and write JSON by key).
-keep class org.json.** { *; }
-dontwarn org.json.**

# --- Home screen widgets (Wave N7b) ------------------------------------------------------------------------------

# Glance draws each widget through a one-time SessionWorker and finds the widget by its receiver's class; a widget
# class merged or renamed by R8 full mode would draw another widget's content or stay on "Loading…".
-keep class * extends androidx.glance.appwidget.GlanceAppWidget { *; }
-keep class * extends androidx.glance.appwidget.GlanceAppWidgetReceiver { <init>(); }
# WorkManager builds a one-time work's input merger (OverwritingInputMerger) by reflection from its class name.
-keep class * extends androidx.work.InputMerger { public <init>(); }
# R8 full mode (AGP 9's default) no longer keeps a class's no-argument constructor for code that builds it by
# reflection, and these libraries do exactly that; a release build crashed at launch without them
# (`NoSuchMethodException: androidx.work.impl.WorkDatabase_Impl.<init> []`, from WorkManagerInitializer):
#   Room builds its generated `<Database>_Impl` (WorkManager's WorkDatabase_Impl) from its class name.
-keep class * extends androidx.room.RoomDatabase { <init>(); }
#   App Startup builds every Initializer named in the manifest's InitializationProvider meta-data.
-keep class * implements androidx.startup.Initializer { <init>(); }
#   WorkManager builds every worker (Glance's SessionWorker, its own diagnostics and constraint workers) by name.
-keep class * extends androidx.work.ListenableWorker {
    public <init>(android.content.Context, androidx.work.WorkerParameters);
}
#   Glance builds a run-callback action's ActionCallback from its class name (ActionCallbackBroadcastReceiver). Pill's
#   widgets use none today (their taps start an activity); kept so one added later is never stripped.
-keep class * implements androidx.glance.appwidget.action.ActionCallback { <init>(); }
# Named by the manifest and by PendingIntents: the minute tick, the settings screen and the DEBUG gallery.
-keep class dev.pill.app.widgets.WidgetRefreshReceiver { public <init>(); }
-keep class dev.pill.app.widgets.WidgetConfigActivity { public <init>(); }
-keep class dev.pill.app.widgets.WidgetDebugPreviewActivity { public <init>(); }
-keep class dev.pill.app.widgets.WidgetDictateActivity { public <init>(); }
