import java.nio.ByteBuffer
import java.util.TreeSet
import java.util.zip.ZipFile

// Kotlin: AGP 9 compiles Kotlin itself (built-in Kotlin, on by default, with its bundled Kotlin Gradle plugin), so
// 'org.jetbrains.kotlin.android' is not applied; applying it alongside AGP 9 is a build error.
plugins {
    id("com.android.application")
    // The Glance widgets are Compose (Wave N7b).
    id("org.jetbrains.kotlin.plugin.compose")
}

/** A shared value from variables.gradle (rootProject.ext). */
fun shared(name: String): Any = rootProject.extra[name]!!
fun libVersion(name: String): String = shared(name) as String

// Release signing reads environment variables only; no keystore or password is ever committed.
val releaseKeystore: String? = System.getenv("PILL_ANDROID_KEYSTORE")?.takeIf { it.isNotBlank() }

/** A build setting from the environment, else a Gradle property (F-Droid's build passes no environment); empty is unset. */
fun setting(env: String, property: String): String? =
    System.getenv(env)?.takeIf { it.isNotEmpty() } ?: (findProperty(property) as String?)?.takeIf { it.isNotEmpty() }

// In-app UI updates (`OtaVerifier.kt`): the one release channel this build takes them from, and that channel's root alone.
// `redpill` is for dogfood APKs of the play flavor: never a bundle (Google Play's), never foss.
val otaChannel: String = setting("PILL_OTA_CHANNEL", "pillOtaChannel") ?: "stable"
if (otaChannel != "stable" && otaChannel != "redpill") {
    throw GradleException("PILL_OTA_CHANNEL (or the Gradle property pillOtaChannel) must be stable or redpill, not \"$otaChannel\"")
}
if (otaChannel == "redpill") {
    val refused = Regex("(package|sign|bundle)(Play|Foss)(Debug|Release)?Bundle|bundle(Play|Foss)?(Debug|Release)?|(package|assemble)Foss(Debug|Release)")
    gradle.taskGraph.whenReady {
        if (allTasks.any { refused.matches(it.name) }) throw GradleException("PILL_OTA_CHANNEL=redpill is for play APKs alone, never an App Bundle or foss")
    }
}

// The native shell's Chinese (`src/chinese/res`: values-zh-rCN and values-zh-rTW). Android picks words by the phone's language
// alone, so they are in a build only when it asks for them, as `scripts/build-android.sh` does (wiki
// `architecture/i18n-chinese-localization` §1): PILL_I18N_CHINESE=1, or the Gradle property pillI18nChinese. So is the list of
// languages Android 13's settings offer for Pill alone (`src/chinese/AndroidManifest.xml`, `res/xml/locales_config.xml`).
val chinese: Boolean = setting("PILL_I18N_CHINESE", "pillI18nChinese") == "1"

/** The channel's root (`pill/crates/release/keys`), its JSON on one line. */
fun otaRoot(): String =
    groovy.json.JsonOutput.toJson(groovy.json.JsonSlurper().parse(rootDir.resolve("../../crates/release/keys/${if (otaChannel == "redpill") "redpill-root" else "root"}.json")))

/** A Java string literal, for BuildConfig. */
fun literal(text: String): String = "\"" + text.replace("\\", "\\\\").replace("\"", "\\\"") + "\""

// A store build's version: each Play upload needs a higher code. Unset or empty keeps the default.
// `scripts/android-version.sh` works both out from a release tag.
val appVersionCode: Int = setting("PILL_ANDROID_VERSION_CODE", "pillVersionCode")?.let {
    // 2100000000 is the highest code Google Play takes.
    it.toIntOrNull()?.takeIf { code -> code in 1..2_100_000_000 }
        ?: throw GradleException("PILL_ANDROID_VERSION_CODE (or the Gradle property pillVersionCode) must be a whole number from 1 to 2100000000, not \"$it\"")
} ?: 1
val appVersionName: String = setting("PILL_ANDROID_VERSION_NAME", "pillVersionName")?.let {
    // One to three numbers, then semver's optional pre-release and build parts.
    it.trim().takeIf { name -> Regex("""[0-9]+(\.[0-9]+){0,2}(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?(\+[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?""").matches(name) }
        ?: throw GradleException("PILL_ANDROID_VERSION_NAME (or the Gradle property pillVersionName) must be a version, as 1.2.0 or 1.2.0-beta.1, not \"$it\"")
} ?: "1.0"

android {
    namespace = "dev.pill.app"
    compileSdk = shared("compileSdkVersion") as Int
    defaultConfig {
        applicationId = "dev.pill.app"
        minSdk = shared("minSdkVersion") as Int
        // Set explicitly: AGP 9 otherwise defaults targetSdk to compileSdk (37).
        targetSdk = shared("targetSdkVersion") as Int
        versionCode = appVersionCode
        versionName = appVersionName
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    // Two builds of the one app: `play` (Google Play, dogfood) has push over Firebase Cloud Messaging; `foss` (F-Droid,
    // stores without Google services) has no Firebase or Google Play services code at all. `PushBridge` is the seam.
    flavorDimensions += "store"
    productFlavors {
        create("play") {
            dimension = "store"
            isDefault = true
            buildConfigField("boolean", "PILL_OTA_ENABLED", "true")
            buildConfigField("String", "PILL_OTA_CHANNEL", literal(otaChannel))
            buildConfigField("String", "PILL_OTA_ROOT", literal(otaRoot()))
            buildConfigField("String", "PILL_OTA_RELEASES_BASE", literal("https://releases.pill.dev"))
        }
        create("foss") {
            dimension = "store"
            // F-Droid updates the app whole: no updater (`src/foss`), no root and no address.
            buildConfigField("boolean", "PILL_OTA_ENABLED", "false")
        }
    }
    // Off, so a build of the same source is the same file: the list of dependencies (encrypted to Google's key, in the
    // APK's signing block and the bundle) and the Git commit.
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }
    buildFeatures {
        // `BuildConfig.DEBUG`: the share sheet's visual preview (MainActivity, ShareTargetActivity) exists only in debug.
        buildConfig = true
    }
    androidResources {
        // Files and dirs to omit from the packaged assets dir, modified to accommodate modern web apps.
        // Default: https://android.googlesource.com/platform/frameworks/base/+/282e181b58cf72b6ca770dc7ca5f91f135444502/tools/aapt/AaptAssets.cpp#61
        ignoreAssetsPattern = "!.svn:!.git:!.ds_store:!*.scc:.*:!CVS:!thumbs.db:!picasa.ini:!*~"
    }
    buildFeatures {
        compose = true
        // BuildConfig.DEBUG gates the widget gallery (`pill://debug-widgets-preview`).
        buildConfig = true
    }
    compileOptions {
        // Kotlin's jvmTarget follows targetCompatibility under built-in Kotlin.
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
    if (chinese) sourceSets.getByName("main").res.directories.add("src/chinese/res")
    // JVM tests live in src/test/kotlin; main code stays in src/main/java, which Kotlin compiles too.
    sourceSets.getByName("test").kotlin.directories.add("src/test/kotlin")
    // The JVM tests read what each flavor's APK gets as its assets (`BuildNoticesTest`).
    testOptions.unitTests.isIncludeAndroidResources = true
    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = System.getenv("PILL_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("PILL_ANDROID_KEYSTORE_ALIAS")
                keyPassword = System.getenv("PILL_ANDROID_KEYSTORE_KEY_PASSWORD") ?: System.getenv("PILL_ANDROID_KEYSTORE_PASSWORD")
            }
        }
    }
    buildTypes {
        getByName("release") {
            isMinifyEnabled = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (releaseKeystore != null) signingConfig = signingConfigs.getByName("release")
            vcsInfo.include = false
        }
    }
}

/**
 * Writes the open-source notices Google ships inside its own libraries (`third_party_licenses.txt`, and the `.json` that says
 * where in it each one is) as one text. Every library is looked in, whoever's it is: Firebase brings in some under other
 * names than its own (`com.google.android.datatransport`), and the next one is not to be missed. Each licence is given once, whole, under every name that has it: two libraries may
 * give one name different texts (Kotlin's), and then both are there. The same libraries always give the same file.
 */
@CacheableTask
abstract class GoogleNotices : DefaultTask() {
    @get:InputFiles
    @get:PathSensitive(PathSensitivity.NONE)
    abstract val libraries: ConfigurableFileCollection

    @get:OutputDirectory
    abstract val assets: DirectoryProperty

    @TaskAction
    fun write() {
        val order = String.CASE_INSENSITIVE_ORDER.thenComparing(Comparator.naturalOrder<String>())
        val namesOf = HashMap<String, TreeSet<String>>()
        for (library in libraries.files) for ((name, text) in noticesIn(library)) namesOf.getOrPut(text) { TreeSet(order) } += name
        if (namesOf.isEmpty()) throw GradleException("None of the libraries has a third-party notice: is third_party_licenses.txt still where Google keeps them?")
        val rule = "=".repeat(80)
        val sections = namesOf.entries.sortedWith(compareBy<Map.Entry<String, TreeSet<String>>, String>(order) { it.value.first() }.thenBy { it.key })
        val file = assets.get().file("play-licenses/THIRD_PARTY_NOTICES-google-play-services.txt").asFile
        file.parentFile.mkdirs()
        file.writeText(
            "Upstream third-party open-source notices extracted verbatim from Google Play services and Firebase SDK archives bundled in the Google Play build of Pill.\n" +
                sections.joinToString("") { (text, names) -> "\n$rule\n${names.joinToString("\n")}\n$rule\n\n$text\n" },
        )
    }

    /** Each notice in one library, by name: its words as they are, less the blank lines around them. Most libraries have none. */
    private fun noticesIn(library: File): List<Pair<String, String>> = ZipFile(library).use { zip ->
        fun bytes(name: String): ByteArray? = zip.getEntry(name)?.let { entry -> zip.getInputStream(entry).use { it.readBytes() } }
        fun bad(why: String): Nothing = throw GradleException("${library.name}: $why")
        val index = bytes("third_party_licenses.json")
        val texts = bytes("third_party_licenses.txt")
        if (index == null && texts == null) return@use emptyList()
        if (index == null || texts == null) bad("only one of third_party_licenses.json and third_party_licenses.txt is there")
        val entries = groovy.json.JsonSlurper().parse(index, "UTF-8") as? Map<*, *> ?: bad("third_party_licenses.json is not a list of names")
        if (entries.isEmpty() && texts.isNotEmpty()) bad("third_party_licenses.json names none of the notices in third_party_licenses.txt")
        entries.map { (name, at) ->
            // Counted in bytes, not characters.
            val start = ((at as? Map<*, *>)?.get("start") as? Number)?.toInt() ?: -1
            val length = ((at as? Map<*, *>)?.get("length") as? Number)?.toInt() ?: -1
            if (start < 0 || length <= 0 || length > texts.size - start) bad("$name is not where third_party_licenses.json says")
            val text = Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(texts, start, length)).toString()
            val words = text.replace("\r\n", "\n").replace('\r', '\n').replace(Regex("^(?:[ \\t]*\n)+"), "").trimEnd()
            if (words.isEmpty()) bad("$name has no words")
            name.toString() to words
        }
    }
}

if (chinese) androidComponents.onVariants { variant -> variant.sources.manifests.addStaticManifestFile("src/chinese/AndroidManifest.xml") }

// In the play flavor alone, and never under `public/`: an in-app UI update brings a web client of its own, which has none of
// this, so the app reads the text out to the page itself (`BuildNotices`).
androidComponents {
    onVariants(selector().withFlavor("store" to "play")) { variant ->
        val notices = tasks.register<GoogleNotices>("generate${variant.name.replaceFirstChar { it.uppercase() }}GoogleNotices") {
            libraries.from(
                variant.runtimeConfiguration.incoming.artifactView {
                    attributes { attribute(ArtifactTypeDefinition.ARTIFACT_TYPE_ATTRIBUTE, "aar") }
                    componentFilter { it is ModuleComponentIdentifier }
                }.files,
            )
        }
        variant.sources.assets!!.addGeneratedSourceDirectory(notices, GoogleNotices::assets)
    }
}

dependencies {
    implementation(fileTree(mapOf("dir" to "libs", "include" to listOf("*.jar"))))
    implementation("androidx.appcompat:appcompat:${libVersion("androidxAppCompatVersion")}")
    implementation("androidx.coordinatorlayout:coordinatorlayout:${libVersion("androidxCoordinatorLayoutVersion")}")
    implementation("androidx.core:core-splashscreen:${libVersion("coreSplashScreenVersion")}")
    implementation("androidx.core:core:${libVersion("androidxCoreVersion")}")
    implementation("androidx.activity:activity:${libVersion("androidxActivityVersion")}")
    implementation("androidx.fragment:fragment:${libVersion("androidxFragmentVersion")}")
    implementation(project(":capacitor-android"))

    // Push: FCM only (no Analytics), in the play flavor alone. It stays dormant until the user registers for push.
    "playImplementation"(platform("com.google.firebase:firebase-bom:${libVersion("firebaseBomVersion")}"))
    "playImplementation"("com.google.firebase:firebase-messaging")
    // In-app UI updates, in the play flavor alone: an HTTP client that shares no cookies with the web view.
    "playImplementation"("com.squareup.okhttp3:okhttp:${libVersion("okhttpVersion")}")
    // Google Play's own rating sheet, in the play flavor alone (`FlavorReview`).
    "playImplementation"("com.google.android.play:review:${libVersion("playReviewVersion")}")
    // X25519 for pill.push.v1, Ed25519 for a release's signature; the rest is javax.crypto.
    implementation("com.google.crypto.tink:tink-android:${libVersion("tinkAndroidVersion")}")
    implementation("androidx.biometric:biometric:${libVersion("androidxBiometricVersion")}")
    // Custom Tabs: a sign-in page in the browser's own tab, over the app.
    implementation("androidx.browser:browser:${libVersion("androidxBrowserVersion")}")
    // QR scanning: CameraX for frames, ZXing to decode them on the device (no ML Kit, no Play services model).
    implementation("androidx.camera:camera-camera2:${libVersion("cameraxVersion")}")
    implementation("androidx.camera:camera-lifecycle:${libVersion("cameraxVersion")}")
    implementation("androidx.camera:camera-view:${libVersion("cameraxVersion")}")
    implementation("com.google.zxing:core:${libVersion("zxingCoreVersion")}")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:${libVersion("kotlinxCoroutinesVersion")}")
    // Background sync: one periodic wake to catch up in the back (SyncWorker). Pinned exactly, as the rest.
    implementation("androidx.work:work-runtime-ktx:2.10.1")
    // Home screen widgets (Wave N7b): Glance (Pill's Dark and Light only, so no Material 3 palette library).
    implementation("androidx.glance:glance-appwidget:${libVersion("glanceVersion")}")

    testImplementation("junit:junit:${libVersion("junitVersion")}")
    // The real org.json (android.jar only has stubs): the tests read the vectors file with it.
    testImplementation("org.json:json:${libVersion("orgJsonVersion")}")
    androidTestImplementation("androidx.test.ext:junit:${libVersion("androidxJunitVersion")}")
    androidTestImplementation("androidx.test.espresso:espresso-core:${libVersion("androidxEspressoCoreVersion")}")
}

// The names the JVM tests had before the app had flavors, for the dogfood build and anything else that still uses them.
for (type in listOf("Debug", "Release")) tasks.register("test${type}UnitTest") { dependsOn("testPlay${type}UnitTest") }

// Written by `npx cap sync` (Groovy): Java 21 and any Capacitor plugin projects.
apply(from = "capacitor.build.gradle")

// FCM needs google-services.json, which is never committed; without it the app builds and push stays off. Never for the
// foss flavor (see the root build file); a run that names neither flavor still leaves foss out.
if (rootProject.extra["googleServices"] as Boolean) {
    apply(plugin = "com.google.gms.google-services")
    tasks.configureEach { if (Regex("process.*Foss.*GoogleServices").matches(name)) enabled = false }
}
