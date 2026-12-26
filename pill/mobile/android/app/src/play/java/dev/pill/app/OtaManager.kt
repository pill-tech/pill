package dev.pill.app

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.nio.channels.FileChannel
import java.nio.file.StandardOpenOption
import java.security.MessageDigest
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
import okhttp3.CookieJar
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

/** What this build says of itself. */
internal class OtaConfig(
    enabled: Boolean,
    /** The one channel this build takes, and that channel's root. */
    val channel: String,
    val root: OtaRoot?,
    val releasesBase: String,
    val nativeVersion: String,
    val nativeBuild: String,
    /** The web UI inside the app itself: its `pill-build.json`'s `app_version`. */
    val bundledVersion: String,
    /** A unit test's own server; null in an app. */
    val testBase: String? = null,
) {
    val enabled = enabled && root != null && channel in setOf("stable", "redpill")
}

/** A bundle on disk. `state.json` keeps these by the same names on both platforms. */
internal data class OtaRecord(
    val version: String,
    val commit: String,
    val sha256: String,
    val dirName: String,
    val manifestSeq: Long,
    val appliedAt: Long? = null,
    val headline: String? = null,
    val notes: String? = null,
    val publishedAt: Long? = null,
    /** The oldest app it runs in, asked again on every launch: an older app may be installed over this one. */
    val minNativeVersion: String? = null,
) {
    fun runsOn(native: OtaVersion?): Boolean = minNativeVersion == null || OtaVersion.parseFloor(minNativeVersion)?.let { native?.meets(it) } == true

    val parsed: OtaVersion? get() = OtaVersion.parse(version)

    // `putOpt` leaves out what is null.
    fun json(): JSONObject = JSONObject().put("version", version).put("commit", commit).put("sha256", sha256).put("dirName", dirName)
        .put("manifestSeq", manifestSeq).putOpt("appliedAt", appliedAt).putOpt("headline", headline).putOpt("notes", notes).putOpt("publishedAt", publishedAt)
        .putOpt("minNativeVersion", minNativeVersion)

    companion object {
        /** Null when there is none, or it does not read as one. */
        fun of(o: JSONObject?): OtaRecord? = try {
            o?.let {
                OtaRecord(
                    it.getString("version"), it.getString("commit"), it.getString("sha256"), it.getString("dirName"), it.getLong("manifestSeq"),
                    it.long("appliedAt"), it.text("headline"), it.text("notes"), it.long("publishedAt"), it.text("minNativeVersion"),
                )
            }
        } catch (_: JSONException) {
            null
        }
    }
}

private fun JSONObject.long(name: String): Long? = if (isNull(name)) null else getLong(name)
private fun JSONObject.text(name: String): String? = if (isNull(name)) null else getString(name)

internal data class OtaDisk(
    /** Whose state this is: a build of another channel starts afresh, and keeps no bundle another root signed. */
    val channel: String,
    val nativeBuildFingerprint: String,
    val seenSeq: Long = 0,
    val seenManifestSha256: String = "",
    val active: OtaRecord? = null,
    val previous: OtaRecord? = null,
    val staged: OtaRecord? = null,
    val bootPending: Boolean = false,
    val quarantined: List<String> = emptyList(),
    val lastCheckedAt: Long? = null,
    val lastError: String? = null,
    val rolledBackFrom: String? = null,
) {
    fun json(): JSONObject = JSONObject().put("channel", channel).put("nativeBuildFingerprint", nativeBuildFingerprint)
        .put("seenSeq", seenSeq).put("seenManifestSha256", seenManifestSha256)
        .putOpt("active", active?.json()).putOpt("previous", previous?.json()).putOpt("staged", staged?.json())
        .put("bootPending", bootPending).put("quarantined", JSONArray(quarantined))
        .putOpt("lastCheckedAt", lastCheckedAt).putOpt("lastError", lastError).putOpt("rolledBackFrom", rolledBackFrom)

    companion object {
        /**
         * Only the channel has to be there: a field a later app adds, or a bundle that does not read, never costs the sequence
         * already taken or what is quarantined.
         */
        fun of(o: JSONObject): OtaDisk = OtaDisk(
            channel = o.getString("channel"),
            nativeBuildFingerprint = o.text("nativeBuildFingerprint").orEmpty(),
            seenSeq = o.long("seenSeq") ?: 0,
            seenManifestSha256 = o.text("seenManifestSha256").orEmpty(),
            active = OtaRecord.of(o.optJSONObject("active")),
            previous = OtaRecord.of(o.optJSONObject("previous")),
            staged = OtaRecord.of(o.optJSONObject("staged")),
            bootPending = !o.isNull("bootPending") && o.getBoolean("bootPending"),
            quarantined = if (o.isNull("quarantined")) emptyList() else o.getJSONArray("quarantined").let { all -> List(all.length()) { all.getString(it) } },
            lastCheckedAt = o.long("lastCheckedAt"),
            lastError = o.text("lastError"),
            rolledBackFrom = o.text("rolledBackFrom"),
        )
    }
}

/** What the page is told (`OtaState` in the web client). */
internal data class OtaState(
    val enabled: Boolean,
    val channel: String?,
    val nativeVersion: String,
    val bundledVersion: String,
    val activeVersion: String,
    val usingOta: Boolean = false,
    val checking: Boolean = false,
    val staged: OtaRecord? = null,
    val lastCheckedAt: Long? = null,
    val lastError: String? = null,
    val rolledBackFrom: String? = null,
) {
    /** As JSON says it, into [out]: every field there, null where there is nothing. */
    fun <T : JSONObject> writeTo(out: T): T = out.apply {
        put("enabled", enabled)
        put("channel", channel ?: JSONObject.NULL)
        put("nativeVersion", nativeVersion)
        put("bundledVersion", bundledVersion)
        put("activeVersion", activeVersion)
        put("usingOta", usingOta)
        put("checking", checking)
        put(
            "staged",
            staged?.let {
                JSONObject().put("version", it.version).put("commit", it.commit).put("manifestSeq", it.manifestSeq)
                    .put("headline", it.headline ?: JSONObject.NULL).put("notes", it.notes ?: JSONObject.NULL).put("publishedAt", it.publishedAt ?: 0)
            } ?: JSONObject.NULL,
        )
        put("lastCheckedAt", lastCheckedAt ?: JSONObject.NULL)
        put("lastError", lastError ?: JSONObject.NULL)
        put("rolledBackFrom", rolledBackFrom ?: JSONObject.NULL)
    }
}

/** How the engine reaches the network. Both calls block, and throw [OtaException]. */
internal interface OtaFetcher {
    /** A small file whole, refused past [limit] bytes. */
    fun fetch(url: String, limit: Int): ByteArray

    /** A file to disk, stopped as soon as it is past [size] bytes. */
    fun download(url: String, to: File, size: Long)
}

/**
 * The in-app UI update's engine: checks for a newer signed web UI, unpacks and stages it, puts it in the app when the person
 * says so, and goes back when it does not start. What touches Android's own classes is in [PillOta]; this runs the same on
 * a JVM, where its tests do. `OtaManager.swift` is iOS's. Wiki: architecture/mobile-app/signed-ui-ota.
 *
 * A bundle just put in must call `otaConfirmBoot` within 12 seconds. Until it does, `bootPending` is on disk: the timer goes
 * back while the app lives, and the next launch does when it did not.
 */
internal class OtaManager(
    private val config: OtaConfig,
    private val folder: File,
    private val fetcher: OtaFetcher,
    /** Unix seconds. */
    private val now: () -> Long = { System.currentTimeMillis() / 1000 },
    /** Runs its work after so many ms, unless what it answers is called first. */
    private val after: (Long, () -> Unit) -> () -> Unit = ::otaTimer,
    /** One thing at a time: checks, unpacking, sweeping. */
    private val work: ExecutorService = Executors.newSingleThreadExecutor(),
) {
    /** Told of each change to `checking`, `staged` or `lastError`, on no particular thread. */
    @Volatile var onChange: ((OtaState) -> Unit)? = null

    /** The watchdog went back: load this folder, or the app's own bundle when null. On no particular thread. */
    @Volatile var onRollback: ((File?) -> Unit)? = null

    private val bundled: OtaVersion? = OtaVersion.parse(config.bundledVersion)
    private val native: OtaVersion? = OtaVersion.parseNative(config.nativeVersion)
    private val bundles = File(folder, "bundles")
    private val downloads = File(folder, "downloads")
    private val stateFile = File(folder, "state.json")

    private val lock = ReentrantLock()

    // Under `lock`.
    private var disk = OtaDisk(config.channel, "${config.nativeVersion}+${config.nativeBuild}")
    private var started = false
    private var checking = false
    private var waiting = ArrayList<(OtaState) -> Unit>()

    /** The page said it started, in this process: only then does the app check by itself. */
    private var confirmed = false
    private var stopWatchdog: (() -> Unit)? = null
    private var told: Triple<Boolean, OtaRecord?, String?> = Triple(false, null, null)

    // --- Launch ------------------------------------------------------------------------------------------------------

    /** The folder the web view loads first, or null for the app's own bundle. Before the page loads, on every launch. */
    fun start(): File? {
        if (!config.enabled) return null
        val path = lock.withLock {
            if (started) {
                // The activity made anew in the same process: nothing crashed, and what waits to start gets its time again.
                if (disk.bootPending) armWatchdog()
                return disk.active?.let(::place)
            }
            val read = try {
                readState()
            } catch (_: IOException) {
                // There, and not to be read now: the app's own bundle, and nothing written over what is there.
                return null
            }
            started = true
            if (read?.channel == disk.channel) disk = read.copy(nativeBuildFingerprint = disk.nativeBuildFingerprint)
            // What the app itself carries now is as new, or newer (an update from the store): its own bundle it is. Asked
            // on every launch, not only when the fingerprint changed: a dogfood build may keep its version and number.
            // Nor is one kept that needs a newer app than this.
            fun newer(record: OtaRecord?): OtaRecord? = record?.takeIf { bundled != null && (it.parsed ?: bundled) > bundled && it.runsOn(native) }
            disk = disk.copy(staged = newer(disk.staged), previous = newer(disk.previous), active = newer(disk.active))
            if (disk.active == null) disk = disk.copy(previous = null, bootPending = false)
            if (disk.bootPending) goBack()
            if (disk.active?.let(::isWhole) == false) disk = disk.copy(active = null, previous = null)
            if (disk != read) runCatching { persist() }
            told = Triple(false, disk.staged, disk.lastError)
            disk.active?.let(::place)
        }
        work.execute {
            downloads.deleteRecursively()
            sweep()
        }
        return path
    }

    // --- What the page asks ------------------------------------------------------------------------------------------

    fun state(): OtaState = lock.withLock { snapshot() }

    /** Checks now, whatever the last check's time. One at a time: a second ask waits for the first's answer. */
    fun checkNow(done: (OtaState) -> Unit = {}) {
        val starts = lock.withLock {
            if (!config.enabled || !started) return@withLock null
            waiting += done
            (!checking).also { checking = true }
        }
        when (starts) {
            null -> done(state())
            true -> {
                tell()
                work.execute(::runCheck)
            }
            false -> Unit
        }
    }

    /** Puts the staged bundle in: the folder to load now, or null when there is none to put in. */
    fun applyStaged(): File? {
        val path = lock.withLock {
            val staged = disk.staged
            if (!config.enabled || !started || disk.bootPending || staged == null) return null
            val version = staged.parsed
            if (!isWhole(staged) || bundled == null || version == null || version <= bundled) {
                disk = disk.copy(staged = null)
                runCatching { persist() }
                return@withLock null
            }
            val before = disk
            disk = disk.copy(active = staged.copy(appliedAt = now()), previous = disk.active, staged = null, bootPending = true, rolledBackFrom = null)
            try {
                // Never loaded unless a launch after a crash would know to go back.
                persist()
            } catch (_: IOException) {
                disk = before
                return null
            }
            armWatchdog()
            place(staged)
        }
        tell()
        if (path != null) work.execute(::sweep)
        return path
    }

    /** The page runs. False only where there are no updates at all. */
    fun confirmBoot(): Boolean {
        if (!config.enabled) return false
        val first = lock.withLock {
            disarmWatchdog()
            if (disk.bootPending) {
                disk = disk.copy(bootPending = false)
                runCatching { persist() }
            }
            (!confirmed).also { confirmed = true }
        }
        if (first) after(SETTLE_MS) { checkNow() }
        return true
    }

    /** Back to the app's own bundle: true when another was in use, and the app's own is to be loaded now. */
    fun rollbackToBundled(): Boolean {
        lock.withLock {
            if (!config.enabled || disk.active == null) return false
            disarmWatchdog()
            disk = disk.copy(active = null, previous = null, bootPending = false)
            runCatching { persist() }
        }
        work.execute(::sweep)
        return true
    }

    // --- The app's comings and goings --------------------------------------------------------------------------------

    /** Put away: Android may freeze the page with the app, so the time it has to start waits too. */
    fun enteredBackground() = lock.withLock { disarmWatchdog() }

    fun enteredForeground() {
        val due = lock.withLock {
            if (!config.enabled || !started) return
            if (disk.bootPending) armWatchdog()
            val last = disk.lastCheckedAt
            val time = now()
            // A clock set back since makes it due, never put off.
            confirmed && (last == null || time < last || time - last >= CHECK_EVERY_S)
        }
        if (due) checkNow()
    }

    // --- Going back --------------------------------------------------------------------------------------------------

    /** Under [lock]. */
    private fun armWatchdog() {
        stopWatchdog?.invoke()
        stopWatchdog = after(BOOT_WINDOW_MS, ::bootTimedOut)
    }

    private fun disarmWatchdog() {
        stopWatchdog?.invoke()
        stopWatchdog = null
    }

    private fun bootTimedOut() {
        val back = lock.withLock {
            // Put away or confirmed since, just as the time ran out.
            if (stopWatchdog == null || !disk.bootPending) return
            stopWatchdog = null
            goBack()
            runCatching { persist() }
            disk.active?.let(::place)
        }
        onRollback?.invoke(back)
        tell()
        work.execute(::sweep)
    }

    /** The bundle in use never started: it is never taken again, and the one before it is back. Under [lock]. */
    private fun goBack() {
        val broken = disk.active ?: return
        disk = disk.copy(
            quarantined = (disk.quarantined - broken.sha256 + broken.sha256).takeLast(MAX_QUARANTINED),
            rolledBackFrom = broken.version,
            active = disk.previous?.takeIf(::isWhole),
            previous = null,
            bootPending = false,
            staged = disk.staged?.takeIf { it.sha256 != broken.sha256 },
        )
    }

    // --- A check -----------------------------------------------------------------------------------------------------

    private fun runCheck() {
        val failed = try {
            check()
            null
        } catch (e: OtaException) {
            e.code
        } catch (_: Exception) {
            OtaException.Code.IO
        }
        val (state, calls) = lock.withLock {
            disk = disk.copy(lastCheckedAt = now(), lastError = failed?.text)
            runCatching { persist() }
            checking = false
            snapshot() to waiting.also { waiting = ArrayList() }
        }
        tell()
        calls.forEach { it(state) }
    }

    private fun check() {
        val root = config.root ?: return
        val bundled = bundled ?: throw OtaException(OtaException.Code.BUNDLED_VERSION_UNKNOWN, "the app's own bundle does not say its version")
        val address = "${config.releasesBase}/channels/${config.channel}.json"
        if (!OtaUrls.allowed(address, config.testBase)) throw OtaException(OtaException.Code.BAD_URL, "updates come from releases.pill.dev")
        val bytes = fetcher.fetch(address, 1 shl 20)
        val signature = fetcher.fetch("$address.sig", 64 shl 10)

        val (manifest, running) = lock.withLock {
            val (manifest, digest) = OtaVerifier.verify(bytes, signature, root, config.channel, now(), disk.seenSeq, disk.seenManifestSha256)
            disk = disk.copy(
                seenSeq = manifest.seq,
                seenManifestSha256 = digest,
                // The channel went back to an earlier release: what waits is no longer offered.
                staged = disk.staged?.takeIf { waits -> waits.parsed?.let { it <= manifest.version } == true },
            )
            persist()
            manifest to runningVersion(bundled)
        }
        val offer = OtaVerifier.offer(manifest, running, bundled, native)
        val artifact = (offer as? OtaVerifier.Offer.Bundle)?.artifact ?: return
        val ready = lock.withLock { artifact.sha256 in disk.quarantined || disk.staged?.let { it.sha256 == artifact.sha256 && isWhole(it) } == true }
        if (!ready) stage(artifact, manifest, bundled)
    }

    /** Fetches, checks and unpacks a release's bundle, and only then says it is there. On [work]. */
    private fun stage(artifact: OtaManifest.Artifact, manifest: OtaManifest, bundled: OtaVersion) {
        if (artifact.size !in 1..MAX_BUNDLE) throw OtaException(OtaException.Code.SIZE_MISMATCH, "a bundle of ${artifact.size} bytes")
        makeFolders()
        val name = artifact.sha256.take(12)
        val archive = File(downloads, "$name.zip.tmp")
        val unpacked = File(bundles, "$name.tmp")
        try {
            fetchArtifact(artifact, archive)
            unpacked.deleteRecursively()
            OtaZip.extract(archive, unpacked)
            OtaBundle.check(unpacked, manifest.version)
            lock.withLock {
                // Another may have been put in while this one came.
                if (manifest.version <= runningVersion(bundled) || artifact.sha256 in disk.quarantined) return
                if (disk.active?.dirName == name || disk.previous?.dirName == name) throw IOException("a bundle in use has its name")
                val place = File(bundles, name)
                if (place.exists() && !place.deleteRecursively() || !unpacked.renameTo(place)) throw IOException("the bundle could not be put in its place")
                disk = disk.copy(
                    staged = OtaRecord(
                        version = manifest.versionText,
                        commit = manifest.commit,
                        sha256 = artifact.sha256,
                        dirName = name,
                        manifestSeq = manifest.seq,
                        headline = manifest.headline,
                        notes = manifest.notes.ifEmpty { null },
                        publishedAt = manifest.publishedAt,
                        minNativeVersion = manifest.minNativeVersion?.toString(),
                    ),
                )
                persist()
            }
        } finally {
            archive.delete()
            unpacked.deleteRecursively()
        }
        sweep()
    }

    /** From the first of its addresses that gives the very file the manifest names. */
    private fun fetchArtifact(artifact: OtaManifest.Artifact, archive: File) {
        var failed = OtaException(OtaException.Code.BAD_URL, "none of the bundle's addresses is one updates come from")
        for (address in (listOf(artifact.url) + artifact.mirrors).filter { OtaUrls.allowed(it, config.testBase) }) {
            try {
                archive.delete()
                fetcher.download(address, archive, artifact.size)
                if (archive.length() != artifact.size) throw OtaException(OtaException.Code.SIZE_MISMATCH, "${archive.length()} bytes, the manifest says ${artifact.size}")
                val digest = sha256(archive)
                if (digest != artifact.sha256) throw OtaException(OtaException.Code.HASH_MISMATCH, "its SHA-256 is $digest")
                return
            } catch (e: OtaException) {
                failed = e
            }
        }
        throw failed
    }

    private fun sha256(file: File): String {
        val hash = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buffer = ByteArray(64 shl 10)
            while (true) {
                val count = input.read(buffer)
                if (count < 0) break
                hash.update(buffer, 0, count)
            }
        }
        return OtaBytes.hex(hash.digest())
    }

    // --- What is known. Under `lock`. -------------------------------------------------------------------------------

    private fun runningVersion(bundled: OtaVersion): OtaVersion = disk.active?.parsed ?: bundled

    private fun snapshot(): OtaState =
        if (!config.enabled) {
            OtaState(false, null, config.nativeVersion, config.bundledVersion, config.bundledVersion)
        } else {
            OtaState(
                true, config.channel, config.nativeVersion, config.bundledVersion, disk.active?.version ?: config.bundledVersion, disk.active != null,
                checking, disk.staged, disk.lastCheckedAt, disk.lastError, disk.rolledBackFrom,
            )
        }

    private fun place(record: OtaRecord): File = File(bundles, record.dirName)

    private fun isWhole(record: OtaRecord): Boolean =
        record.dirName.length == 12 && record.sha256.startsWith(record.dirName) && OtaBytes.isSha256(record.sha256) && File(place(record), "index.html").isFile

    /** Null when there is none, or it does not read as one; throws when it is there and cannot be read. */
    private fun readState(): OtaDisk? {
        if (!stateFile.exists()) return null
        val text = stateFile.readText()
        return try {
            OtaDisk.of(JSONObject(text))
        } catch (_: JSONException) {
            null
        }
    }

    /** Whole or not at all, and on the disk before it counts. */
    private fun persist() {
        makeFolders()
        val fresh = File(folder, "state.json.tmp")
        FileOutputStream(fresh).use {
            it.write(disk.json().toString().toByteArray())
            it.fd.sync()
        }
        if (!fresh.renameTo(stateFile)) throw IOException("state.json could not be replaced")
        // The folder too, where the system lets it be: a power cut could else bring the old one back.
        runCatching { FileChannel.open(folder.toPath(), StandardOpenOption.READ).use { it.force(true) } }
    }

    private fun makeFolders() {
        for (place in listOf(bundles, downloads)) if (!place.isDirectory && !place.mkdirs()) throw IOException("$place could not be made")
    }

    // --- Off the lock -----------------------------------------------------------------------------------------------

    /** Deletes every bundle nothing names. On [work], as every unpacking is, so never one still being written. */
    private fun sweep() {
        val kept = lock.withLock { listOfNotNull(disk.active, disk.previous, disk.staged).map { it.dirName } }
        bundles.listFiles().orEmpty().filter { it.name !in kept }.forEach { it.deleteRecursively() }
    }

    private fun tell() {
        val state = lock.withLock {
            val state = snapshot()
            val next = Triple(state.checking, state.staged, state.lastError)
            if (next == told) return
            told = next
            state
        }
        onChange?.invoke(state)
    }

    companion object {
        const val BOOT_WINDOW_MS = 12_000L
        const val SETTLE_MS = 2_000L
        const val CHECK_EVERY_S = 5 * 60L
        const val MAX_BUNDLE = 150L shl 20
        private const val MAX_QUARANTINED = 32
    }
}

private val otaTimers by lazy { Executors.newSingleThreadScheduledExecutor() }

internal fun otaTimer(ms: Long, block: () -> Unit): () -> Unit {
    val timer = otaTimers.schedule(block, ms, TimeUnit.MILLISECONDS)
    return { timer.cancel(false) }
}

/**
 * Plain HTTPS GETs with nothing kept: no cookies, no cache, and nothing said but which app asks.
 *
 * OkHttp, not `HttpURLConnection`: Capacitor makes the web view's cookies the whole process's (`CookieHandler.setDefault`), and
 * `HttpURLConnection` sends and keeps those with no way to say no.
 */
internal class OtaHttpFetcher(
    private val userAgent: String,
    /** A unit test's own server; null in an app. */
    private val testBase: String? = null,
) : OtaFetcher {
    private val client by lazy {
        OkHttpClient.Builder()
            .cookieJar(CookieJar.NO_COOKIES)
            .cache(null)
            // Followed below, each one checked.
            .followRedirects(false)
            .followSslRedirects(false)
            .connectTimeout(30, TimeUnit.SECONDS)
            .readTimeout(30, TimeUnit.SECONDS)
            .callTimeout(15, TimeUnit.MINUTES)
            .build()
    }

    override fun fetch(url: String, limit: Int): ByteArray {
        val out = java.io.ByteArrayOutputStream()
        get(url, limit.toLong()) { bytes, count -> out.write(bytes, 0, count) }
        return out.toByteArray()
    }

    override fun download(url: String, to: File, size: Long) {
        FileOutputStream(to).use { out -> get(url, size) { bytes, count -> out.write(bytes, 0, count) } }
    }

    /** One GET, its body handed on as it comes and stopped past [limit]. */
    private fun get(url: String, limit: Long, sink: (ByteArray, Int) -> Unit) {
        var at = url.toHttpUrlOrNull() ?: throw OtaException(OtaException.Code.BAD_URL, "not an address")
        repeat(MAX_REDIRECTS + 1) {
            val request = Request.Builder().url(at)
                .header("User-Agent", userAgent)
                // The very bytes that were signed, never a packed form of them.
                .header("Accept-Encoding", "identity")
                .build()
            try {
                client.newCall(request).execute().use { response ->
                    if (response.code in 300..399) {
                        val to = response.header("Location")?.let(at::resolve)
                        if (to == null || !OtaUrls.redirectAllowed(url, to.toString(), testBase)) {
                            throw OtaException(OtaException.Code.BAD_URL, "sent on to somewhere updates do not come from")
                        }
                        at = to
                        return@repeat
                    }
                    if (response.code != 200) throw OtaException(OtaException.Code.NETWORK, "HTTP ${response.code}")
                    if (response.body.contentLength() > limit) throw OtaException(OtaException.Code.SIZE_MISMATCH, "more bytes than there should be")
                    val buffer = ByteArray(64 shl 10)
                    var received = 0L
                    val input = response.body.byteStream()
                    while (true) {
                        val count = input.read(buffer)
                        if (count < 0) return
                        received += count
                        if (received > limit) throw OtaException(OtaException.Code.SIZE_MISMATCH, "more bytes than there should be")
                        sink(buffer, count)
                    }
                }
            } catch (e: IOException) {
                throw OtaException(OtaException.Code.NETWORK, e.javaClass.simpleName)
            }
        }
        throw OtaException(OtaException.Code.NETWORK, "sent on too many times")
    }

    private companion object {
        const val MAX_REDIRECTS = 5
    }
}
