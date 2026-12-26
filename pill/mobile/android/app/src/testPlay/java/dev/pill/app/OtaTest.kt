package dev.pill.app

import com.google.crypto.tink.subtle.Ed25519Sign
import java.io.File
import java.util.Base64
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.json.JSONObject
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/*
 * The in-app UI update: `OtaVerifier` against the vectors `pill/crates/release` signs (`ota-verify-vectors.json`) and the
 * roots this repository pins, `OtaZip` against `ota-zip-vectors.json`, and `OtaManager` whole, against a release server and
 * a clock of the test's own. `OtaTests.swift` holds iOS to the same.
 */

/** `pill/mobile`, found by walking up. */
private val mobile: File = generateSequence(File("").absoluteFile) { it.parentFile }.first { File(it, "test-vectors/ota-zip-vectors.json").isFile }

private fun vectors(name: String): List<JSONObject> =
    JSONObject(File(mobile, "test-vectors/$name").readText()).getJSONArray("vectors").let { all -> List(all.length()) { all.getJSONObject(it) } }

private fun codeOf(body: () -> Unit): String = try {
    body()
    "ok"
} catch (e: OtaException) {
    e.code.text
}

/** A release key of the test's, and what it signs as `ssh-keygen -Y sign` writes it. */
private class TestSigner(seed: Int) {
    private val pair = Ed25519Sign.KeyPair.newKeyPairFromSeed(ByteArray(32) { seed.toByte() })
    private val blob = string("ssh-ed25519") + OtaBytes.sshString(pair.publicKey)
    val line = "ssh-ed25519 " + Base64.getEncoder().encodeToString(blob)

    fun root(): OtaRoot = OtaRoot.parse("""{"schema":1,"root_version":1,"threshold":1,"keys":[{"id":"a","key":"$line"}],"revoked":[]}""".toByteArray())

    fun sign(message: ByteArray): ByteArray {
        val digest = java.security.MessageDigest.getInstance("SHA-512").digest(message)
        val head = string("pill-release") + string("") + string("sha512")
        val sig = Ed25519Sign(pair.privateKey).sign("SSHSIG".toByteArray() + head + OtaBytes.sshString(digest))
        val whole = "SSHSIG".toByteArray() + byteArrayOf(0, 0, 0, 1) + OtaBytes.sshString(blob) + head + OtaBytes.sshString(string("ssh-ed25519") + OtaBytes.sshString(sig))
        return "-----BEGIN SSH SIGNATURE-----\n${Base64.getEncoder().encodeToString(whole)}\n-----END SSH SIGNATURE-----\n".toByteArray()
    }

    private fun string(text: String) = OtaBytes.sshString(text.toByteArray())
}

class OtaVerifierTest {
    @Test
    fun theVectorsEveryVerifierReads() {
        val vectors = vectors("ota-verify-vectors.json")
        assertTrue(vectors.size >= 18)
        for (v in vectors) {
            val name = v.getString("name")
            var tooOld = false
            val said = codeOf {
                val (manifest, _) = OtaVerifier.verify(
                    Base64.getDecoder().decode(v.getString("manifest_b64")), v.getString("sig").toByteArray(), OtaRoot.parse(v.getJSONObject("root").toString().toByteArray()),
                    v.getString("channel"), v.getLong("now"), v.getLong("seen_seq"), v.getString("seen_sha256"),
                )
                val old = OtaVersion.parse("0.0.0")!!
                tooOld = OtaVerifier.offer(manifest, old, old, OtaVersion.parseNative(v.getString("native_version"))) == OtaVerifier.Offer.NativeTooOld
            }
            // `native_too_old` is no error of the app's: it says nothing, and does nothing.
            assertEquals(name, v.getString("expected_reason"), if (tooOld) "native_too_old" else said)
            assertEquals(name, v.getBoolean("expected_ok"), said == "ok" && !tooOld)
        }
    }

    @Test
    fun theRootsThisRepositoryPins() {
        val stable = OtaRoot.parse(File(mobile, "../crates/release/keys/root.json").readBytes())
        // As `keys.rs` lists them.
        assertEquals(
            listOf(
                "SHA256:SgixR0EY2f2an5iqm4AYAj/eTQDbj99cAlFf0+QPpmQ", "SHA256:elm2R61OjPEneBq5axhkbFhU148xG24stbRInvskOao",
                "SHA256:l9S8C6TyL4WuBhlgFi8d9p2z9SnP4hnx4JI6x8LGz8A", "SHA256:aMDATm0jL9o+fzI7y8rVFHtG8e10tP8k9lEkrFDv7Bc",
            ),
            stable.keys.map { it.key.fingerprint },
        )
        assertTrue(stable.keys.all { it.requireUv })
        val redpill = OtaRoot.parse(File(mobile, "../crates/release/keys/redpill-root.json").readBytes())
        assertEquals(listOf("redpill-release-primary"), redpill.keys.map { it.id })
        assertFalse(stable.isTest || redpill.isTest)
    }

    /**
     * Two manifests as `releases.pill.dev` served them on 26 Dec 2026: `stable` signed by a YubiKey in a browser, `redpill` by
     * its own key. Each is good under its own channel's pinned root, and nobody's under the other's.
     */
    @Test
    fun theReleasesTheRealKeysSigned() {
        for ((channel, own, other) in listOf(Triple("stable", "root", "redpill-root"), Triple("redpill", "redpill-root", "root"))) {
            val manifest = File(mobile, "test-vectors/ota-channel-$channel.json").readBytes()
            val signature = File(mobile, "test-vectors/ota-channel-$channel.json.sig").readBytes()
            fun verify(root: String, channel: String, bytes: ByteArray) =
                codeOf { OtaVerifier.verify(bytes, signature, OtaRoot.parse(File(mobile, "../crates/release/keys/$root.json").readBytes()), channel, 1_798_300_000) }
            assertEquals("ok", verify(own, channel, manifest))
            assertEquals("unknown_key", verify(other, channel, manifest))
            assertEquals("wrong_channel", verify(own, if (channel == "stable") "redpill" else "stable", manifest))
            assertEquals("bad_signature", verify(own, channel, manifest + 10))
        }
    }

    @Test
    fun thisBuildHoldsItsOwnChannelsRootAlone() {
        assertTrue(BuildConfig.PILL_OTA_ENABLED)
        assertEquals("stable", BuildConfig.PILL_OTA_CHANNEL)
        val pinned = OtaRoot.parse(File(mobile, "../crates/release/keys/root.json").readBytes())
        assertEquals(pinned.keys.map { it.key.fingerprint }, OtaRoot.parse(BuildConfig.PILL_OTA_ROOT.toByteArray()).keys.map { it.key.fingerprint })
    }

    @Test
    fun rootsThatAreRefused() {
        val (a, b) = TestSigner(1).line to TestSigner(2).line
        fun root(keys: String, threshold: Int = 1, more: String = "") =
            codeOf { OtaRoot.parse("""{"schema":1,"root_version":1,"threshold":$threshold,"keys":[$keys]$more}""".toByteArray()) }
        assertEquals("ok", root("""{"id":"a","key":"$a"},{"id":"b","key":"$b"}""", threshold = 2))
        assertEquals("malformed", root("""{"id":"a","key":"$a"}""", threshold = 0))
        assertEquals("malformed", root("""{"id":"a","key":"$a"}""", threshold = 2))
        assertEquals("one key twice", "malformed", root("""{"id":"a","key":"$a"},{"id":"b","key":"$a"}"""))
        assertEquals("one name twice", "malformed", root("""{"id":"a","key":"$a"},{"id":"a","key":"$b"}"""))
        assertEquals("malformed", root("""{"id":"a","key":"ssh-rsa AAAA"}"""))
        assertEquals("malformed", root("""{"id":"a","key":"$a","require_uv":"yes"}"""))
        assertEquals("a field twice", "malformed", root("""{"id":"a","key":"$a"}""", more = ""","threshold":1"""))
    }

    @Test
    fun versionsReadAndOrderAsTheReleasesDo() {
        for (bad in listOf("", "1", "1.2", "1..2", "1.2.3.4", "9_9.0.0", "1.2.3-", "1.2.3-rc.01", "1.2.3-<b>", "+1.2.3", "1.2.3+", "1.2.x", "-1.2.3", "1.2.3-a..b", "99999999999999999999.0.0")) {
            assertNull(bad, OtaVersion.parse(bad))
        }
        val rising = listOf("0.9.9", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-redpill.2", "1.0.0-redpill.10", "1.0.0", "v1.0.1+sha", "1.0.10").map { OtaVersion.parse(it)!! }
        for (i in rising.indices) for (j in rising.indices) assertEquals("$i $j", i < j, rising[i] < rising[j])
        assertEquals(OtaVersion.parse("1.0.0+a"), OtaVersion.parse("v1.0.0+b"))
        val floor = OtaVersion.parse("1.0.1")!!
        assertTrue(OtaVersion.parseNative("1.0.1-beta.1")!!.meets(floor))
        assertTrue(OtaVersion.parseNative("1.1")!!.meets(floor))
        assertFalse(OtaVersion.parseNative("1.0")!!.meets(floor))
        assertNull(OtaVersion.parseNative("one"))
        assertEquals(floor, OtaVersion.parseFloor("1.0.1"))
        for (bad in listOf("v1.0.1", " 1.0.1", "1.0.1\n", "1.0.1-beta", "1.0.1+a", "1.0", "")) assertNull(bad, OtaVersion.parseFloor(bad))
    }

    @Test
    fun aSequenceTakenIsTheVeryManifestTaken() {
        val signer = TestSigner(1)
        fun verify(seq: String, seenSeq: Long = 0, seenSha256: String = "", floor: String = ""): String {
            val manifest = """{"schema":1,"channel":"stable","version":"1.0.1","manifest_seq":$seq,"published_at":1,"expires_at":9,"root_version":1,$floor"artifacts":[]}""".toByteArray()
            return codeOf { OtaVerifier.verify(manifest, signer.sign(manifest), signer.root(), "stable", 1, seenSeq, seenSha256) }
        }
        assertEquals("ok", verify("4"))
        assertEquals("a digest that was lost is no digest", "stale_seq", verify("4", seenSeq = 4))
        assertEquals("ok", verify("9007199254740991"))
        assertEquals("malformed", verify("9007199254740992"))
        assertEquals("malformed", verify("9007199254740993"))
        assertEquals("ok", verify("4", floor = """"min_native_version":"1.0.1","""))
        for (bad in listOf("1.0", "v1.0.1", "1.0.1-beta.1", " 1.0.1")) assertEquals(bad, "malformed", verify("4", floor = """"min_native_version":"$bad","""))
    }

    @Test
    fun anEcdsaSignatureHasOneEncoding() {
        fun der(r: ByteArray, s: ByteArray): ByteArray {
            val body = byteArrayOf(2, r.size.toByte()) + r + byteArrayOf(2, s.size.toByte()) + s
            return byteArrayOf(0x30, body.size.toByte()) + body
        }
        fun of(vararg bytes: Int) = ByteArray(bytes.size) { bytes[it].toByte() }
        val n = "00ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc6325".chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        assertArrayEquals(der(of(1), of(2)), OtaWebAuthn.lowS(der(of(1), of(2))))
        // n - 1 is the higher form of 1.
        assertArrayEquals(der(of(1), of(1)), OtaWebAuthn.lowS(der(of(1), n + 0x50)))
        for (bad in listOf(der(of(1), n + 0x51), der(of(0), of(1)), der(of(1), of(0)), der(of(0, 1), of(1)), der(of(0x80), of(1)), der(of(1), of(2)) + 0, of(0x30, 0x81, 6, 2, 1, 1, 2, 1, 2), der(of(), of(1)), of())) {
            assertNull(OtaBytes.hex(bad), OtaWebAuthn.lowS(bad))
        }
    }

    @Test
    fun whereUpdatesComeFrom() {
        for (good in listOf("https://releases.pill.dev/channels/stable.json.sig", "https://releases.pill.dev/v1.0.2-redpill.3/pill-web-ui-v1.0.2-redpill.3.zip", "https://github.com/pill-tech/pill/releases/download/v1.0.2/a.zip")) {
            assertTrue(good, OtaUrls.allowed(good))
        }
        for (bad in listOf(
            "http://releases.pill.dev/a.zip", "https://releases.pill.dev.evil.com/a", "https://releases.pill.dev@evil.com/a", "https://evil.com/https://releases.pill.dev/a", "https://releases.pill.dev:8443/a",
            "https://releases.pill.dev/", "https://releases.pill.dev/../a", "https://releases.pill.dev/%2e%2e/a", "https://releases.pill.dev/a?b", "https://releases.pill.dev/a#b", "https://github.com/pill-tech/other/releases/download/a",
            "https://github.com/pill-tech/pill/releases/download/../../../../evil/a", "http://127.0.0.1:9/a", "file:///etc/hosts", "",
        )) {
            assertFalse(bad, OtaUrls.allowed(bad))
        }
        val github = "https://github.com/pill-tech/pill/releases/download/v1/a.zip"
        assertTrue(OtaUrls.redirectAllowed(github, "https://release-assets.githubusercontent.com/x?sig=1"))
        assertFalse(OtaUrls.redirectAllowed("https://releases.pill.dev/a", "https://release-assets.githubusercontent.com/x"))
        assertFalse(OtaUrls.redirectAllowed(github, "https://evil.com/x"))
        assertFalse(OtaUrls.redirectAllowed(github, "http://release-assets.githubusercontent.com/x"))
    }
}

class OtaZipTest {
    @get:Rule val scratch = TemporaryFolder()

    @Test
    fun theArchivesBothAppsTakeOrRefuse() {
        val vectors = vectors("ota-zip-vectors.json")
        assertTrue(vectors.size >= 35)
        vectors.forEachIndexed { i, v ->
            val name = v.getString("name")
            val archive = scratch.newFile("$i.zip").apply { writeBytes(Base64.getDecoder().decode(v.getString("zip"))) }
            val said = v.getJSONObject("limits")
            val usual = OtaZip.Limits()
            val limits = OtaZip.Limits(said.optInt("entries", usual.entries), said.optLong("entry", usual.entryBytes), said.optLong("total", usual.totalBytes))
            val out = File(scratch.root, "$i")
            val files = v.optJSONObject("files")
            if (files == null) {
                assertTrue(name, runCatching { OtaZip.extract(archive, out, limits) }.exceptionOrNull() is OtaException)
                return@forEachIndexed
            }
            OtaZip.extract(archive, out, limits)
            for (path in files.keys()) assertArrayEquals("$name: $path", Base64.getDecoder().decode(files.getString(path)), File(out, path).readBytes())
            assertEquals(name, files.length(), out.walk().count { it.isFile })
        }
        assertFalse("nothing lands outside", File(scratch.root, "index.html").exists())
    }
}

class OtaBundleTest {
    @get:Rule val scratch = TemporaryFolder()

    @Test
    fun thePagesThatMayRunCodeThatIsNotTheAppsOwn() {
        val pages = JSONObject(File(mobile, "test-vectors/ota-page-vectors.json").readText())
        fun list(name: String) = pages.getJSONArray(name).let { all -> List(all.length()) { all.getString(it) } }
        assertTrue(list("refused").size >= 27)
        for (page in list("refused")) assertNotNull(page, OtaBundle.foreignCode(page))
        for (page in list("taken")) assertNull(page, OtaBundle.foreignCode(page))
    }

    @Test
    fun aBundleWhosePageCannotBeReadAsUtf8IsRefused() {
        File(scratch.root, "assets").mkdir()
        File(scratch.root, "assets/a.js").writeText("1")
        File(scratch.root, "pill-build.json").writeText("""{"app_version":"1.0.1"}""")
        val page = "<script src='https://evil.example/a.js'></script>"
        for ((bytes, said) in listOf(
            "<script src=/assets/a.js></script>".toByteArray() to "ok",
            page.toByteArray() to "bad_bundle",
            byteArrayOf(-1, -2) + page.toByteArray(Charsets.UTF_16LE) to "bad_bundle",
        )) {
            File(scratch.root, "index.html").writeBytes(bytes)
            assertEquals(said, codeOf { OtaBundle.check(scratch.root, OtaVersion.parse("1.0.1")!!) })
        }
    }
}

class OtaManagerTest {
    @get:Rule val scratch = TemporaryFolder()

    /** A release server, and the clock and timers of a phone, all the test's. */
    private inner class World : OtaFetcher {
        val signer = TestSigner(1)
        var channel = "stable"
        val files = HashMap<String, ByteArray>()
        val asked = ArrayList<String>()
        var time = 1_800_000_000L
        val timers = ArrayList<Pair<Long, () -> Unit>>()
        val folder = File(scratch.newFolder(), "pill-ota")
        val work = Executors.newSingleThreadExecutor()

        override fun fetch(url: String, limit: Int): ByteArray {
            synchronized(asked) { asked += url }
            val data = files[url] ?: throw OtaException(OtaException.Code.NETWORK, "HTTP 404")
            if (data.size > limit) throw OtaException(OtaException.Code.SIZE_MISMATCH, "")
            return data
        }

        override fun download(url: String, to: File, size: Long) = to.writeBytes(fetch(url, size.toInt()))

        /** Runs the timers that wait [ms]. */
        fun fire(ms: Long) {
            val due = timers.filter { it.first == ms }
            timers.removeAll(due.toSet())
            due.forEach { it.second() }
        }

        fun settle() {
            work.submit {}.get(20, TimeUnit.SECONDS)
        }

        fun bundles(): List<String> = File(folder, "bundles").list().orEmpty().sorted()

        fun app(bundled: String = "1.0.0+abc", native: String = "1.0.0", build: String = "2", root: OtaRoot? = signer.root()) = OtaManager(
            OtaConfig(true, channel, root, "https://releases.pill.dev", native, build, bundled), folder, this, { time },
            { ms, block ->
                var live = true
                timers += ms to { if (live) block() }
                { live = false }
            },
            work,
        )

        fun bundle(version: String, index: String = "<script type=module src=/assets/a.js></script>") =
            zip("index.html" to index, "pill-build.json" to """{"commit":null,"dirty":null,"app_version":"$version+0123456789ab"}""", "assets/a.js" to "/* $version */")

        /** As Java writes one: deflated, each entry's sizes after it. */
        fun zip(vararg files: Pair<String, String>): ByteArray = java.io.ByteArrayOutputStream().also { out ->
            ZipOutputStream(out).use { zip ->
                for ((name, text) in files) {
                    zip.putNextEntry(ZipEntry(name).apply { time = 0 })
                    zip.write(text.toByteArray())
                    zip.closeEntry()
                }
            }
        }.toByteArray()

        /** Puts a release on the channel. */
        fun publish(
            version: String,
            seq: Int,
            bundle: ByteArray = bundle(version),
            floor: String? = null,
            expires: Long = 1_900_000_000,
            signer: TestSigner = this.signer,
            url: String? = null,
            mirror: String? = null,
        ) {
            val name = "pill-web-ui-v$version.zip"
            val address = url ?: "https://releases.pill.dev/v$version/$name".also { files[it] = bundle }
            val mirrors = mirror?.let { ""","mirrors":["$it"]""" }.orEmpty()
            val least = floor?.let { """"min_native_version":"$it",""" }.orEmpty()
            val sha = OtaBytes.hex(OtaBytes.sha256(bundle))
            val manifest = """
                {"schema":1,"channel":"$channel","version":"$version","manifest_seq":$seq,"published_at":1799999999,"expires_at":$expires,"root_version":1,"commit":"c0ffee",$least"notes":"## Faster\n\nWords.","artifacts":[
                {"name":"pill-v$version-linux-x86_64.tar.gz","os":"linux","arch":"x86_64","kind":"cli","sha256":"${"0".repeat(64)}","size":9,"url":"https://releases.pill.dev/x"},
                {"name":"$name","os":"any","arch":"any","kind":"web-ui","sha256":"$sha","size":${bundle.size},"url":"$address"$mirrors}]}
            """.trimIndent().toByteArray()
            files["https://releases.pill.dev/channels/$channel.json"] = manifest
            files["https://releases.pill.dev/channels/$channel.json.sig"] = signer.sign(manifest)
        }

        fun check(app: OtaManager): OtaState {
            val answers = LinkedBlockingQueue<OtaState>()
            app.checkNow { answers.put(it) }
            return answers.poll(20, TimeUnit.SECONDS)!!.also { settle() }
        }

        /** Runs [version] in the app, as confirmed. */
        fun run(app: OtaManager, version: String, seq: Int) {
            publish(version, seq)
            assertEquals(version, check(app).staged?.version)
            assertNotNull(app.applyStaged())
            assertTrue(app.confirmBoot())
            settle()
        }
    }

    @Test
    fun aNewUiIsStagedPutInAndKept() {
        val world = World()
        val app = world.app()
        assertNull(app.start())
        val told = ArrayList<OtaState>()
        app.onChange = { told += it }
        world.publish("1.0.1", 5)
        val state = world.check(app)
        val staged = state.staged!!
        assertEquals(listOf("1.0.1", "c0ffee", 5L, "Faster", "## Faster\n\nWords.", 1_799_999_999L), staged.run { listOf(version, commit, manifestSeq, headline, notes, publishedAt) })
        assertNull(state.lastError)
        assertEquals(world.time, state.lastCheckedAt)
        assertEquals(listOf(true, false), told.map { it.checking })
        assertEquals("1.0.0+abc", state.activeVersion)
        assertFalse(state.usingOta)
        // As the page reads it.
        val json = JSONObject(state.writeTo(JSONObject()).toString())
        assertEquals(world.time, json.getLong("lastCheckedAt"))
        assertEquals(1_799_999_999L, json.getJSONObject("staged").getLong("publishedAt"))
        assertEquals(5L, json.getJSONObject("staged").getLong("manifestSeq"))

        val folder = app.applyStaged()!!
        assertTrue("1.0.1" in File(folder, "assets/a.js").readText())
        assertNull("not twice, and never over one not yet started", app.applyStaged())
        assertTrue(app.confirmBoot())
        world.fire(OtaManager.BOOT_WINDOW_MS)
        assertEquals("1.0.1", app.state().activeVersion)
        assertNull(app.state().staged)

        // The next launch loads it first, and a check finds nothing newer.
        val next = world.app()
        assertEquals(folder, next.start())
        assertNull(world.check(next).staged)
        assertNull(next.state().lastError)
    }

    @Test
    fun aUiThatDoesNotStartIsTakenBackAndNeverTakenAgain() {
        val world = World()
        val app = world.app()
        app.start()
        world.run(app, "1.0.1", 1)
        world.publish("1.0.2", 2)
        world.check(app)
        assertNotNull(app.applyStaged())
        var back: File? = null
        app.onRollback = { back = it }
        world.fire(OtaManager.BOOT_WINDOW_MS)
        world.settle()
        assertEquals(world.bundles(), listOf(back!!.name))
        assertEquals("1.0.1", app.state().activeVersion)
        assertEquals("1.0.2", app.state().rolledBackFrom)
        assertNull("quarantined", world.check(app).staged)
        assertNull(app.state().lastError)
        world.publish("1.0.3", 3)
        assertEquals("1.0.3", world.check(app).staged?.version)
    }

    @Test
    fun aLaunchAfterACrashGoesBack() {
        val world = World()
        val app = world.app()
        app.start()
        world.publish("1.0.1", 1)
        world.check(app)
        assertNotNull(app.applyStaged())
        // The activity made anew in the same process is no crash.
        assertNotNull(app.start())
        // The app was killed before the page said it started.
        val next = world.app()
        assertNull(next.start())
        assertEquals("1.0.1", next.state().rolledBackFrom)
        world.settle()
        assertEquals(emptyList<String>(), world.bundles())
        assertNull(world.check(next).staged)
    }

    @Test
    fun theTimeToStartWaitsWhileTheAppIsAway() {
        val world = World()
        val app = world.app()
        app.start()
        world.publish("1.0.1", 1)
        world.check(app)
        assertNotNull(app.applyStaged())
        app.enteredBackground()
        world.fire(OtaManager.BOOT_WINDOW_MS)
        assertTrue(app.state().usingOta)
        app.enteredForeground()
        world.fire(OtaManager.BOOT_WINDOW_MS)
        assertFalse(app.state().usingOta)
    }

    @Test
    fun aNewerAppFromTheStoreBringsItsOwnUi() {
        val world = World()
        val app = world.app()
        app.start()
        world.run(app, "1.0.1", 1)
        world.publish("1.0.2", 2)
        world.check(app)
        assertNotNull("still newer than the app's own", world.app(bundled = "1.0.0", build = "3").start())
        // Even one that kept its version and build number, as a dogfood build may.
        val same = world.app(bundled = "1.0.1")
        assertNull(same.start())
        assertEquals("1.0.2", same.state().staged?.version)
        val newer = world.app(bundled = "1.0.2", native = "1.0.2", build = "9")
        assertNull(newer.start())
        assertNull(newer.state().staged)
        world.settle()
        assertEquals(emptyList<String>(), world.bundles())
    }

    @Test
    fun aBuildOfAnotherChannelKeepsNothingOfTheFirst() {
        val world = World()
        world.channel = "redpill"
        val dogfood = world.app()
        dogfood.start()
        world.run(dogfood, "1.0.5-redpill.1", 900)
        world.channel = "stable"
        val store = world.app()
        assertNull(store.start())
        world.publish("1.0.1", 3)
        val state = world.check(store)
        assertEquals("the other channel's sequence is not this one's", "1.0.1", state.staged?.version)
        assertEquals("stable", state.channel)
    }

    @Test
    fun whatIsRefusedStagesNothing() {
        fun refused(why: String, prepare: World.() -> Unit) {
            val world = World()
            val app = world.app()
            app.start()
            world.prepare()
            val state = world.check(app)
            assertEquals(why, state.lastError)
            assertNull(state.staged)
            assertEquals(why, emptyList<String>(), world.bundles())
            assertEquals(world.time, state.lastCheckedAt)
        }
        val stable = "https://releases.pill.dev/channels/stable.json"
        refused("network") {}
        refused("unknown_key") { publish("1.0.1", 1, signer = TestSigner(2)) }
        refused("expired") { publish("1.0.1", 1, expires = time) }
        refused("bad_signature") {
            publish("1.0.1", 1)
            files[stable] = files[stable]!! + 10
        }
        refused("wrong_channel") {
            channel = "redpill"
            publish("1.0.1", 1)
            for (end in listOf("", ".sig")) files[stable + end] = files["https://releases.pill.dev/channels/redpill.json$end"]!!
        }
        val address = "https://releases.pill.dev/v1.0.1/pill-web-ui-v1.0.1.zip"
        refused("hash_mismatch") {
            publish("1.0.1", 1)
            files[address] = files[address]!!.clone().also { it[40] = (it[40] + 1).toByte() }
        }
        refused("size_mismatch") {
            publish("1.0.1", 1)
            files[address] = files[address]!!.dropLast(1).toByteArray()
        }
        refused("bad_url") { publish("1.0.1", 1, url = "https://evil.example/a.zip") }
        refused("bad_bundle") { publish("1.0.1", 1, bundle = bundle("1.0.2")) }
        refused("bad_bundle") { publish("1.0.1", 1, bundle = bundle("1.0.1", index = "<script src='https://evil.example/a.js'></script>")) }
        refused("bad_bundle") { publish("1.0.1", 1, bundle = zip("index.html" to "x", "pill-build.json" to """{"app_version":"1.0.1"}""")) }
        refused("bad_bundle") { publish("1.0.1", 1, bundle = "no zip".toByteArray()) }
    }

    @Test
    fun anOlderOrAnotherManifestAtTheSameSequenceIsRefused() {
        val world = World()
        val app = world.app()
        app.start()
        world.publish("1.0.2", 5)
        world.check(app)
        world.publish("1.0.3", 4)
        assertEquals("stale_seq", world.check(app).lastError)
        world.publish("1.0.3", 5)
        assertEquals("stale_seq", world.check(app).lastError)
        assertEquals("1.0.2", app.state().staged?.version)
        // The floor is kept across launches.
        val next = world.app()
        next.start()
        assertEquals("stale_seq", world.check(next).lastError)
        // A release taken back (an earlier version, later) is no longer offered.
        world.publish("1.0.1", 6)
        assertEquals("1.0.1", world.check(next).staged?.version)
        world.publish("1.0.0", 7)
        assertNull(world.check(next).staged)
        assertNull(next.state().lastError)
    }

    @Test
    fun aUiForANewerAppIsPassedOverQuietly() {
        val world = World()
        val app = world.app()
        app.start()
        world.publish("1.0.1", 1, floor = "1.0.1")
        assertNull(world.check(app).staged)
        assertNull(app.state().lastError)
        val newer = world.app(native = "1.0.1")
        newer.start()
        assertEquals("1.0.1", world.check(newer).staged?.version)
    }

    @Test
    fun aMirrorIsAskedWhenTheFirstAddressFails() {
        val world = World()
        val app = world.app()
        app.start()
        val mirror = "https://github.com/pill-tech/pill/releases/download/v1.0.1/pill-web-ui-v1.0.1.zip"
        world.publish("1.0.1", 1, mirror = mirror)
        world.files[mirror] = world.files.remove("https://releases.pill.dev/v1.0.1/pill-web-ui-v1.0.1.zip")!!
        assertEquals("1.0.1", world.check(app).staged?.version)
        // Staged already: not fetched again.
        world.asked.clear()
        world.check(app)
        assertEquals(listOf("https://releases.pill.dev/channels/stable.json", "https://releases.pill.dev/channels/stable.json.sig"), world.asked)
    }

    @Test
    fun theAppChecksByItselfOnlyOnceThePageStarted() {
        val world = World()
        val app = world.app()
        app.start()
        app.enteredForeground()
        world.settle()
        assertEquals(0, world.asked.size)
        assertTrue(app.confirmBoot())
        assertTrue(app.confirmBoot())
        assertEquals(1, world.timers.count { it.first == OtaManager.SETTLE_MS })
        world.fire(OtaManager.SETTLE_MS)
        world.settle()
        assertEquals(1, world.asked.size)
        world.time += OtaManager.CHECK_EVERY_S - 1
        app.enteredForeground()
        world.settle()
        assertEquals(1, world.asked.size)
        world.time += 1
        app.enteredForeground()
        world.settle()
        assertEquals(2, world.asked.size)
    }

    @Test
    fun backToTheAppsOwnUi() {
        val world = World()
        val app = world.app()
        app.start()
        assertFalse(app.rollbackToBundled())
        world.run(app, "1.0.1", 1)
        assertTrue(app.rollbackToBundled())
        assertEquals("1.0.0+abc", app.state().activeVersion)
        assertNull(world.app().start())
        assertEquals("offered again: it was not broken", "1.0.1", world.check(app).staged?.version)
    }

    @Test
    fun aStateThatDoesNotReadStartsAfresh() {
        val world = World()
        val app = world.app()
        app.start()
        world.run(app, "1.0.1", 1)
        File(world.folder, "state.json").writeText("{")
        assertNull(world.app().start())
    }

    @Test
    fun aStateFromAnotherVersionOfTheAppKeepsWhatItTook() {
        val world = World()
        val app = world.app()
        app.start()
        world.run(app, "1.0.1", 5)
        val file = File(world.folder, "state.json")
        val said = JSONObject(file.readText())
        // Fields it does not know, some it does left out, and a bundle that does not read.
        said.put("later", JSONObject().put("a", 1))
        for (gone in listOf("nativeBuildFingerprint", "bootPending", "previous")) said.remove(gone)
        said.put("staged", JSONObject().put("version", "1.0.9"))
        file.writeText(said.toString())
        val next = world.app()
        assertNotNull(next.start())
        assertNull(next.state().staged)
        world.publish("1.0.2", 4)
        assertEquals("stale_seq", world.check(next).lastError)
        // A waiting bundle whose version no longer reads is dropped, not offered.
        said.put("staged", OtaRecord("x", "", "a".repeat(64), "a".repeat(12), 5).json())
        file.writeText(said.toString())
        val last = world.app()
        last.start()
        assertNull(last.state().staged)
    }

    @Test
    fun anOlderAppPutOverThisOneDropsAUiThatNeedsTheNewer() {
        val world = World()
        val app = world.app(native = "1.2.0")
        app.start()
        world.publish("1.0.1", 1, floor = "1.2.0")
        world.check(app)
        assertNotNull(app.applyStaged())
        assertTrue(app.confirmBoot())
        assertNotNull(world.app(native = "1.2.0").start())
        val older = world.app(native = "1.1.9")
        assertNull(older.start())
        assertEquals("1.0.0+abc", older.state().activeVersion)
    }

    @Test
    fun aBuildWithNoUpdatesDoesNothing() {
        val world = World()
        val app = world.app(root = null)
        assertNull(app.start())
        assertFalse(app.confirmBoot())
        assertNull(app.applyStaged())
        assertFalse(app.rollbackToBundled())
        app.enteredForeground()
        val state = world.check(app)
        assertFalse(state.enabled)
        val json = state.writeTo(JSONObject())
        assertTrue(json.isNull("channel"))
        assertEquals(
            setOf("enabled", "channel", "nativeVersion", "bundledVersion", "activeVersion", "usingOta", "checking", "staged", "lastCheckedAt", "lastError", "rolledBackFrom"),
            json.keys().asSequence().toSet(),
        )
        assertEquals(0, world.asked.size)
        assertFalse(world.folder.exists())
        // The app's own UI that does not say its version could never tell what is newer.
        val unversioned = world.app(bundled = "")
        unversioned.start()
        assertEquals("bundled_version_unknown", world.check(unversioned).lastError)
    }
}
