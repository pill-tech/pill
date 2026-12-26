package dev.pill.app

import com.google.crypto.tink.subtle.Ed25519Verify
import java.math.BigInteger
import java.security.GeneralSecurityException
import java.security.KeyFactory
import java.security.MessageDigest
import java.security.Signature
import java.security.spec.X509EncodedKeySpec
import java.util.Base64

/*
 * The in-app UI update's check, on the device: a release manifest is taken only when the release root this build pins
 * signed its exact bytes. It is the same check, in the same order, as `pill/crates/release` (`trust.rs`, `root.rs`,
 * `sshsig.rs`, `webauthn.rs`, `version.rs`), which is the reference; `OtaVerifier.swift` is iOS's. Wiki:
 * architecture/mobile-app/signed-ui-ota.
 *
 * Pure: no network, no files, no clock of its own. Signatures are read as bytes: their layout is checked byte for byte.
 */

/** Why an update was refused, by the codes `pill_release::Error::code` gives, and the app's own few. */
internal class OtaException(val code: Code, detail: String) : Exception(detail) {
    enum class Code(val text: String) {
        MALFORMED("malformed"),
        BAD_SIGNATURE("bad_signature"),
        UNKNOWN_KEY("unknown_key"),
        REVOKED_KEY("revoked_key"),
        EXPIRED("expired"),
        STALE_SEQ("stale_seq"),
        WRONG_CHANNEL("wrong_channel"),
        NEEDS_NEWER_ROOT("needs_newer_root"),
        HASH_MISMATCH("hash_mismatch"),
        SIZE_MISMATCH("size_mismatch"),
        IO("io"),

        // The app's own.
        NETWORK("network"),
        BAD_URL("bad_url"),
        BAD_BUNDLE("bad_bundle"),
        BUNDLED_VERSION_UNKNOWN("bundled_version_unknown"),
    }
}

private fun malformed(detail: String) = OtaException(OtaException.Code.MALFORMED, detail)
private fun refused(detail: String) = OtaException(OtaException.Code.BAD_SIGNATURE, detail)

/** A version as releases name them, read and ordered as `version.rs` does. */
internal data class OtaVersion(val major: ULong, val minor: ULong, val patch: ULong, val pre: List<String>) : Comparable<OtaVersion> {
    override fun compareTo(other: OtaVersion): Int {
        val core = compareValuesBy(this, other, OtaVersion::major, OtaVersion::minor, OtaVersion::patch)
        if (core != 0) return core
        // A pre-release is below its release.
        if (pre.isEmpty() || other.pre.isEmpty()) return pre.isEmpty().compareTo(other.pre.isEmpty())
        for ((a, b) in pre.zip(other.pre)) {
            val (m, n) = a.toULongOrNull() to b.toULongOrNull()
            val order = when {
                m != null && n != null -> m.compareTo(n)
                m != null -> -1
                n != null -> 1
                else -> a.compareTo(b)
            }
            if (order != 0) return order
        }
        return pre.size.compareTo(other.pre.size)
    }

    /** Whether an app of this version runs what asks for [floor]: `MAJOR.MINOR.PATCH` alone. */
    fun meets(floor: OtaVersion): Boolean = copy(pre = emptyList()) >= floor.copy(pre = emptyList())

    /** As a release's files are named by it. */
    override fun toString(): String = "$major.$minor.$patch" + if (pre.isEmpty()) "" else "-" + pre.joinToString(".")

    companion object {
        private fun digits(text: String) = text.isNotEmpty() && text.all { it in '0'..'9' }

        private fun identifiers(text: String): List<String>? = text.split('.').takeIf { ids ->
            ids.all { id -> id.isNotEmpty() && id.all { it in '0'..'9' || it in 'A'..'Z' || it in 'a'..'z' || it == '-' } }
        }

        /** `MAJOR.MINOR.PATCH`, an optional leading `v`, `-pre` and `+build` (checked, then dropped); null for anything else. */
        fun parse(given: String): OtaVersion? {
            var text = given.trim().removePrefix("v")
            val plus = text.indexOf('+')
            if (plus >= 0) {
                identifiers(text.substring(plus + 1)) ?: return null
                text = text.substring(0, plus)
            }
            var pre = emptyList<String>()
            val dash = text.indexOf('-')
            if (dash >= 0) {
                pre = identifiers(text.substring(dash + 1)) ?: return null
                if (pre.any { it.length > 1 && it[0] == '0' && digits(it) }) return null
                text = text.substring(0, dash)
            }
            val parts = text.split('.')
            return if (parts.size == 3) of(parts, pre) else null
        }

        /** A release's least app version: exactly `MAJOR.MINOR.PATCH`, with nothing around it. */
        fun parseFloor(text: String): OtaVersion? = text.takeIf { it.all { c -> c in '0'..'9' || c == '.' } }?.let(::parse)

        /**
         * The installed app's own version, `MAJOR.MINOR.PATCH` alone: a store version may leave out its last parts
         * (`1.0`), and a pre-release suffix does not count.
         */
        fun parseNative(text: String): OtaVersion? {
            val parts = text.trim().takeWhile { it != '-' && it != '+' }.split('.')
            return if (parts.size <= 3) of(parts + List(3 - parts.size) { "0" }, emptyList()) else null
        }

        private fun of(parts: List<String>, pre: List<String>): OtaVersion? {
            val n = parts.mapNotNull { part -> part.takeIf(::digits)?.toULongOrNull() }
            return if (n.size == 3) OtaVersion(n[0], n[1], n[2], pre) else null
        }
    }
}

internal object OtaBytes {
    fun sha256(vararg parts: ByteArray): ByteArray = MessageDigest.getInstance("SHA-256").apply { parts.forEach(::update) }.digest()

    fun hex(bytes: ByteArray): String = bytes.joinToString("") { "%02x".format(it.toInt() and 0xff) }

    fun isSha256(text: String): Boolean = text.length == 64 && text.all { it in '0'..'9' || it in 'a'..'f' }

    /** Standard base64 in its one encoding: padded, no stray bits, nothing else in it. */
    fun base64(text: String): ByteArray? =
        runCatching { Base64.getDecoder().decode(text) }.getOrNull()?.takeIf { Base64.getEncoder().encodeToString(it) == text }

    /** The same, unpadded and of the URL alphabet. */
    fun base64Url(text: String): ByteArray? =
        runCatching { Base64.getUrlDecoder().decode(text) }.getOrNull()?.takeIf { base64UrlOf(it) == text }

    fun base64UrlOf(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

    /** `SHA256:…`, as `ssh-keygen -l` shows a key. */
    fun fingerprint(vararg parts: ByteArray): String = "SHA256:" + Base64.getEncoder().withoutPadding().encodeToString(sha256(*parts))

    fun sshString(bytes: ByteArray): ByteArray {
        val n = bytes.size
        return byteArrayOf((n ushr 24).toByte(), (n ushr 16).toByte(), (n ushr 8).toByte(), n.toByte()) + bytes
    }

    fun isSpace(c: Char): Boolean = c == ' ' || c in '\t'..'\r'

    /** The text, when the bytes are UTF-8. */
    fun utf8(bytes: ByteArray): String? = String(bytes, Charsets.UTF_8).takeIf { it.toByteArray(Charsets.UTF_8).contentEquals(bytes) }
}

/** Reads SSH's wire form. */
private class SshReader(private val bytes: ByteArray) {
    private var at = 0

    val isAtEnd: Boolean get() = at == bytes.size

    fun take(n: Long): ByteArray {
        if (n > bytes.size - at) throw malformed("cut short")
        return bytes.copyOfRange(at, at + n.toInt()).also { at += n.toInt() }
    }

    fun u32(): Long = take(4).fold(0L) { n, b -> n shl 8 or (b.toLong() and 0xff) }

    fun string(): ByteArray = take(u32())

    fun text(): String = OtaBytes.utf8(string()) ?: throw malformed("not text")
}

/** A release key a root names, of one of the three kinds releases are signed with. */
internal sealed class OtaKey(val kind: String) {
    /** What a root revokes, and what makes two keys one: it covers all a key is. */
    abstract val fingerprint: String

    override fun equals(other: Any?): Boolean = other is OtaKey && other.fingerprint == fingerprint
    override fun hashCode(): Int = fingerprint.hashCode()

    class Ed25519(val key: ByteArray) : OtaKey(ED25519) {
        override val fingerprint = OtaBytes.fingerprint(OtaBytes.sshString(kind.toByteArray()), OtaBytes.sshString(key))
    }

    /** A YubiKey's, with its FIDO application. */
    class SkEd25519(val key: ByteArray, val application: String) : OtaKey(SK_ED25519) {
        override val fingerprint =
            OtaBytes.fingerprint(OtaBytes.sshString(kind.toByteArray()), OtaBytes.sshString(key), OtaBytes.sshString(application.toByteArray()))
    }

    class WebAuthn(val rpId: String, val spki: ByteArray) : OtaKey(WEBAUTHN) {
        override val fingerprint = OtaBytes.fingerprint(kind.toByteArray(), NUL, rpId.toByteArray(), NUL, spki)
    }

    companion object {
        const val ED25519 = "ssh-ed25519"
        const val SK_ED25519 = "sk-ssh-ed25519@openssh.com"
        const val WEBAUTHN = "webauthn-es256"
        val NUL = byteArrayOf(0)

        /** A root's line. */
        fun parse(line: String): OtaKey {
            val words = line.split(' ', '\t', '\n', '\u000b', '\u000c', '\r').filter { it.isNotEmpty() }
            val kind = words.firstOrNull() ?: throw malformed("an empty key")
            if (kind == WEBAUTHN) {
                // One way of writing it alone: single spaces, nothing around.
                val exact = line.split(' ')
                if (exact.size !in 3..4 || exact[0] != kind) throw malformed("not a WebAuthn key's line")
                if (!OtaWebAuthn.validRpId(exact[1])) throw malformed("a WebAuthn key's rp_id is not a lowercase host name")
                val spki = OtaBytes.base64(exact[2]) ?: throw malformed("a WebAuthn key's base64")
                OtaWebAuthn.checkSpki(spki)
                if (exact.size == 4 && OtaBytes.base64Url(exact[3])?.size !in 1..1024) throw malformed("a WebAuthn key's credential id")
                return WebAuthn(exact[1], spki)
            }
            val blob = words.getOrNull(1)?.let(OtaBytes::base64) ?: throw malformed("a public key's base64")
            return parse(blob).also { if (it.kind != kind) throw malformed("a key said to be another kind") }
        }

        fun parse(blob: ByteArray): OtaKey {
            val r = SshReader(blob)
            val kind = r.text()
            if (kind != ED25519 && kind != SK_ED25519) throw malformed("a kind of key that is not taken")
            val raw = r.string()
            if (raw.size != 32) throw malformed("an Ed25519 key that is not 32 bytes")
            val key = if (kind == ED25519) Ed25519(raw) else SkEd25519(raw, r.text())
            if (!r.isAtEnd) throw malformed("bytes after a public key")
            return key
        }
    }
}

/** A whole number, 0 to 2^53 - 1 (past that a double no longer tells two apart); null for anything else. */
private fun whole(value: Any?): Long? =
    (value as? Double)?.takeIf { it >= 0 && it <= 9_007_199_254_740_991.0 && it == Math.floor(it) }?.toLong()

private fun flag(fields: Map<*, *>, name: String): Boolean {
    if (name !in fields) return false
    return fields[name] as? Boolean ?: throw malformed("`$name` is not true or false")
}

/** Text, or null when it is left out (or null). */
private fun textOrNull(value: Any?): String? = value?.let { it as? String ?: throw malformed("a field that is not text") }

private fun jsonObject(bytes: ByteArray, what: String): Map<*, *> {
    val text = OtaBytes.utf8(bytes) ?: throw malformed("$what is not UTF-8")
    val value = try {
        StrictJson.parse(text, uniqueKeys = true)
    } catch (_: StrictJson.Malformed) {
        null
    }
    return value as? Map<*, *> ?: throw malformed("$what is not a JSON object")
}

/** `root.json`: the keys a channel's releases are signed with. Baked into the build, one channel's alone. */
internal class OtaRoot private constructor(
    val version: Long,
    val threshold: Long,
    val keys: List<Key>,
    val revoked: Set<String>,
    /** Test keys': never what an app trusts. */
    val isTest: Boolean,
) {
    class Key(val id: String, val key: OtaKey, val requireUv: Boolean)

    /** Stops unless at least [threshold] of this root's keys signed [message] under [namespace], none of them revoked. */
    fun check(message: ByteArray, namespace: String, signatures: List<ByteArray>) {
        val signed = HashSet<String>()
        var last: OtaException? = null
        for (armored in signatures) {
            try {
                val signature = OtaSignature.parse(armored)
                val print = signature.key.fingerprint
                if (print in revoked) throw OtaException(OtaException.Code.REVOKED_KEY, print)
                val key = keys.firstOrNull { it.key == signature.key } ?: throw OtaException(OtaException.Code.UNKNOWN_KEY, print)
                signature.verify(message, namespace, key.requireUv)
                signed += key.id
            } catch (e: OtaException) {
                last = e
            }
        }
        if (signed.size < threshold) throw last ?: refused("${signed.size} of $threshold signatures needed")
    }

    companion object {
        fun parse(bytes: ByteArray): OtaRoot {
            val root = jsonObject(bytes, "root.json")
            if (whole(root["schema"]) != 1L) throw malformed("a root of another shape")
            val version = whole(root["root_version"]) ?: throw malformed("root.json lacks root_version")
            val threshold = whole(root["threshold"]) ?: throw malformed("root.json lacks threshold")
            val keys = (root["keys"] as? List<*> ?: throw malformed("root.json lacks keys")).map { line ->
                val said = line as? Map<*, *>
                val id = said?.get("id") as? String
                val key = said?.get("key") as? String
                if (said == null || id == null || key == null) throw malformed("a root's key lacks a field")
                Key(id, OtaKey.parse(key), flag(said, "require_uv"))
            }
            if (threshold < 1 || threshold > keys.size) throw malformed("a threshold no signatures could meet")
            // One key named twice would count twice towards the threshold.
            if (keys.map { it.id }.toSet().size != keys.size || keys.map { it.key.fingerprint }.toSet().size != keys.size) throw malformed("a key named twice")
            val revoked = if ("revoked" in root) root["revoked"] as? List<*> ?: throw malformed("a root's revoked list") else emptyList<Any?>()
            return OtaRoot(version, threshold, keys, revoked.map { it as? String ?: throw malformed("a root's revoked list") }.toSet(), flag(root, "test"))
        }
    }
}

/** An armored signature of either kind, told by its first line. */
internal sealed interface OtaSignature {
    val key: OtaKey

    /** Whether its own key made it, over [message] under [namespace]. Whether that key is trusted is [OtaRoot.check]'s. */
    fun verify(message: ByteArray, namespace: String, requireUv: Boolean)

    companion object {
        /** One char a byte, so text is compared and cut as bytes. */
        internal fun chars(bytes: ByteArray): String = String(bytes, Charsets.ISO_8859_1)

        fun parse(armored: ByteArray): OtaSignature =
            chars(armored).let { if (it.startsWith(OtaWebAuthn.BEGIN)) OtaWebAuthn.parse(it) else SshSignature.parse(it) }

        /**
         * The armored signatures in a `.sig` file, each exactly as its bytes are there; what is around them, and one not
         * closed, is left out.
         */
        fun split(file: ByteArray): List<ByteArray> {
            val text = chars(file)
            val kinds = listOf(SshSignature.BEGIN to SshSignature.END, OtaWebAuthn.BEGIN to OtaWebAuthn.END)
            val out = ArrayList<ByteArray>()
            var open: Pair<Int, String>? = null
            var at = 0
            while (at < text.length) {
                val next = text.indexOf('\n', at).let { if (it < 0) text.length else it + 1 }
                kinds.firstOrNull { text.startsWith(it.first, at) }?.let { open = at to it.second }
                val started = open
                if (started != null && text.startsWith(started.second, at)) {
                    out += file.copyOfRange(started.first, next)
                    open = null
                }
                at = next
            }
            return out
        }

        private const val USER_PRESENT = 0x01
        private const val USER_VERIFIED = 0x04

        /** The FIDO flags: a touch, and a PIN (or a fingerprint) where the key asks for one. */
        internal fun checkFlags(flags: Byte, requireUv: Boolean) {
            if (flags.toInt() and USER_PRESENT == 0) throw refused("the YubiKey was not touched for this signature")
            if (requireUv && flags.toInt() and USER_VERIFIED == 0) throw refused("the YubiKey's PIN was not given for this signature")
        }
    }
}

/** An SSH signature (OpenSSH's `PROTOCOL.sshsig`), by a plain Ed25519 key or a YubiKey's. */
internal class SshSignature private constructor(
    override val key: OtaKey,
    private val namespace: String,
    private val hash: String,
    private val signature: ByteArray,
    /** A YubiKey's flags, and its counter as it is signed over. */
    private val sk: Pair<Byte, ByteArray>?,
) : OtaSignature {
    override fun verify(message: ByteArray, namespace: String, requireUv: Boolean) {
        if (this.namespace != namespace) throw refused("signed for another use")
        val digest = MessageDigest.getInstance(if (hash == "sha256") "SHA-256" else "SHA-512").digest(message)
        val signed = MAGIC + OtaBytes.sshString(namespace.toByteArray()) + OtaBytes.sshString(ByteArray(0)) +
            OtaBytes.sshString(hash.toByteArray()) + OtaBytes.sshString(digest)
        val (raw, over) = when (key) {
            is OtaKey.Ed25519 -> key.key to signed
            is OtaKey.SkEd25519 -> {
                val (flags, counter) = sk ?: throw malformed("a signature whose shape is not its key's")
                OtaSignature.checkFlags(flags, requireUv)
                key.key to OtaBytes.sha256(key.application.toByteArray()) + flags + counter + OtaBytes.sha256(signed)
            }
            is OtaKey.WebAuthn -> throw malformed("a signature whose shape is not its key's")
        }
        // The reference also refuses small-order points (`verify_strict`); no key a root names is one.
        try {
            Ed25519Verify(raw).verify(signature, over)
        } catch (_: GeneralSecurityException) {
            throw refused("the signature does not match")
        }
    }

    companion object {
        const val BEGIN = "-----BEGIN SSH SIGNATURE-----"
        const val END = "-----END SSH SIGNATURE-----"
        private val MAGIC = "SSHSIG".toByteArray()

        fun parse(armored: String): SshSignature {
            val text = armored.trim(OtaBytes::isSpace)
            if (text.length < BEGIN.length + END.length || !text.startsWith(BEGIN) || !text.endsWith(END)) throw malformed("not an SSH signature")
            val blob = OtaBytes.base64(text.substring(BEGIN.length, text.length - END.length).filterNot(OtaBytes::isSpace)) ?: throw malformed("a signature's base64")
            val r = SshReader(blob)
            if (!r.take(6).contentEquals(MAGIC)) throw malformed("an SSH signature without its SSHSIG mark")
            if (r.u32() != 1L) throw malformed("an SSH signature of a version other than 1")
            val key = OtaKey.parse(r.string())
            val namespace = r.text()
            // Signed over as empty: anything here is outside the signature.
            if (r.string().isNotEmpty()) throw malformed("an SSH signature with its reserved field filled")
            val hash = r.text()
            if (hash != "sha256" && hash != "sha512") throw malformed("a hash that is not taken")
            val s = SshReader(r.string())
            if (!s.string().contentEquals(key.kind.toByteArray())) throw malformed("a signature whose kind is not its key's")
            val signature = s.string()
            val sk = if (key is OtaKey.SkEd25519) s.take(1)[0] to s.take(4) else null
            if (!r.isAtEnd || !s.isAtEnd) throw malformed("bytes after a signature")
            return SshSignature(key, namespace, hash, signature, sk)
        }
    }
}

/**
 * A YubiKey's ES256 signature made in a browser (`webauthn.rs`). What it signs is `authenticatorData ||
 * SHA256(clientDataJSON)`; the message is bound to it by the challenge in `clientDataJSON`.
 */
internal class OtaWebAuthn private constructor(
    private val namespace: String,
    private val rpId: String,
    private val spki: ByteArray,
    private val authenticatorData: ByteArray,
    private val clientData: ByteArray,
    private val signature: ByteArray,
) : OtaSignature {
    override val key: OtaKey = OtaKey.WebAuthn(rpId, spki)

    override fun verify(message: ByteArray, namespace: String, requireUv: Boolean) {
        if (this.namespace != namespace) throw refused("signed for another use")
        if (authenticatorData.size < 37) throw refused("authenticatorData is cut short")
        if (!authenticatorData.copyOf(32).contentEquals(OtaBytes.sha256(rpId.toByteArray()))) throw refused("authenticatorData is another site's")
        OtaSignature.checkFlags(authenticatorData[32], requireUv)
        checkClientData(challenge(namespace, message))
        val der = lowS(signature) ?: throw refused("not a DER ECDSA signature in its one encoding")
        val good = try {
            Signature.getInstance("SHA256withECDSA").run {
                initVerify(KeyFactory.getInstance("EC").generatePublic(X509EncodedKeySpec(spki)))
                update(authenticatorData)
                update(OtaBytes.sha256(clientData))
                verify(der)
            }
        } catch (_: GeneralSecurityException) {
            false
        }
        if (!good) throw refused("the signature does not match")
    }

    private fun checkClientData(challenge: String) {
        val said = try {
            jsonObject(clientData, "clientDataJSON")
        } catch (_: OtaException) {
            throw refused("clientDataJSON does not read")
        }
        if (said["type"] != "webauthn.get") throw refused("clientDataJSON is not a `webauthn.get`")
        if (said["origin"] != "https://$rpId") throw refused("it was not made on https://$rpId")
        if (said["challenge"] != challenge) throw refused("it was made for something else (another challenge)")
        if ("crossOrigin" in said && said["crossOrigin"] != false) throw refused("it was made in a page framed by another site")
    }

    companion object {
        const val BEGIN = "-----BEGIN PILL WEBAUTHN SIGNATURE-----"
        const val END = "-----END PILL WEBAUTHN SIGNATURE-----"
        private const val PART_MAX = 4096
        private val CHALLENGE_DOMAIN = "pill-webauthn-v1\u0000".toByteArray()

        /** A P-256 key's SubjectPublicKeyInfo, all but its point (`04 || X || Y`). */
        private val SPKI_PREFIX = "3059301306072a8648ce3d020106082a8648ce3d030107034200".chunked(2).map { it.toInt(16).toByte() }.toByteArray()
        private val P = BigInteger("ffffffff00000001000000000000000000000000ffffffffffffffffffffffff", 16)
        private val B = BigInteger("5ac635d8aa3a93e7b3ebbd55769886bc651d06b0cc53b0f63bce3c3e27d2604b", 16)
        private val N = BigInteger("ffffffff00000000ffffffffffffffffbce6faada7179e84f3b9cac2fc632551", 16)

        /** Lowercase ASCII letters, digits, `.` and `-`, neither first nor last a mark. */
        fun validRpId(text: String): Boolean {
            fun word(c: Char) = c in 'a'..'z' || c in '0'..'9'
            return text.length in 1..253 && word(text.first()) && word(text.last()) && text.all { word(it) || it == '.' || it == '-' }
        }

        /** Stops unless the SPKI is exactly an uncompressed P-256 key's, its point on the curve. */
        fun checkSpki(spki: ByteArray) {
            val shaped = spki.size == 91 && spki.copyOf(26).contentEquals(SPKI_PREFIX) && spki[26].toInt() == 0x04
            if (shaped) {
                val x = BigInteger(1, spki.copyOfRange(27, 59))
                val y = BigInteger(1, spki.copyOfRange(59, 91))
                val right = x.pow(3).subtract(x.multiply(BigInteger.valueOf(3))).add(B)
                if (x < P && y < P && y.pow(2).subtract(right).mod(P).signum() == 0) return
            }
            throw malformed("a WebAuthn key that is not an uncompressed P-256 key")
        }

        fun challenge(namespace: String, message: ByteArray): String =
            OtaBytes.base64UrlOf(OtaBytes.sha256(CHALLENGE_DOMAIN, namespace.toByteArray(), OtaKey.NUL, OtaBytes.sha256(message)))

        /** Only the one layout is taken: every line, in order, once, and nothing before or after. */
        fun parse(armored: String): OtaWebAuthn {
            fun not() = malformed("not a WebAuthn signature in its one layout")
            if (armored.length > 3 * PART_MAX * 4 / 3 + 1024) throw malformed("a WebAuthn signature too long to be one")
            val lines = armored.split('\n')
            if (lines.size != 11 || lines[0] != BEGIN || lines[1] != "v=1" || lines[2] != "alg=ES256" || lines[9] != END || lines[10] != "") throw not()
            fun value(at: Int, name: String) = if (lines[at].startsWith(name)) lines[at].substring(name.length) else throw not()
            fun part(at: Int, name: String) = OtaBytes.base64Url(value(at, name))?.takeIf { it.size in 1..PART_MAX } ?: throw malformed("a WebAuthn signature's `$name`")
            val namespace = value(3, "ns=")
            val rpId = value(4, "rp=")
            if (namespace.isEmpty() || !namespace.all { it in '!'..'~' } || !validRpId(rpId)) throw not()
            val spki = OtaBytes.base64(value(5, "pub=")) ?: throw malformed("a WebAuthn signature's key")
            checkSpki(spki)
            return OtaWebAuthn(namespace, rpId, spki, part(6, "auth="), part(7, "client="), part(8, "sig="))
        }

        /** A DER signature in its one encoding, `s` made the lower of its two forms, as DER; null for anything else. */
        internal fun lowS(der: ByteArray): ByteArray? {
            // Two integers of at most 33 bytes: every length is one byte.
            if (der.size !in 8..72 || der[0].toInt() != 0x30 || der[1].toInt() != der.size - 2) return null
            var at = 2
            fun integer(): BigInteger? {
                if (at + 2 > der.size || der[at].toInt() != 0x02) return null
                val n = der[at + 1].toInt()
                if (n !in 1..33 || at + 2 + n > der.size) return null
                val bytes = der.copyOfRange(at + 2, at + 2 + n)
                at += 2 + n
                val value = BigInteger(bytes)
                return value.takeIf { it.signum() > 0 && it < N && it.toByteArray().contentEquals(bytes) }
            }
            val r = integer() ?: return null
            val s = integer() ?: return null
            if (at != der.size) return null
            val low = if (s > N.shiftRight(1)) N.subtract(s) else s
            val body = listOf(r, low).fold(ByteArray(0)) { out, i -> i.toByteArray().let { out + 0x02 + it.size.toByte() + it } }
            return byteArrayOf(0x30, body.size.toByte()) + body
        }
    }
}

/** What the app reads of a release manifest (`manifest.rs`), once its signature is checked. */
internal class OtaManifest private constructor(
    val channel: String,
    val versionText: String,
    val version: OtaVersion,
    val seq: Long,
    val publishedAt: Long,
    val expiresAt: Long,
    val rootVersion: Long,
    val commit: String,
    val minNativeVersion: OtaVersion?,
    val notes: String,
    val artifacts: List<Artifact>,
) {
    data class Artifact(
        val name: String,
        val os: String,
        val arch: String,
        val kind: String,
        val sha256: String,
        val size: Long,
        val url: String,
        val mirrors: List<String>,
    )

    /** This release's web UI, for any device. */
    val webUi: Artifact? get() = artifacts.firstOrNull { it.kind == "web-ui" && it.os == "any" && it.arch == "any" && it.name == "pill-web-ui-v$version.zip" }

    /** The notes' first heading: a release's title (`whats_new.rs`, `render_release_markdown`). */
    val headline: String?
        get() = notes.lineSequence().firstOrNull { it.isNotEmpty() }?.takeIf { it.startsWith("## ") }?.substring(3)?.trim()?.ifEmpty { null }

    companion object {
        fun parse(bytes: ByteArray): OtaManifest {
            val m = jsonObject(bytes, "the manifest")
            if (whole(m["schema"]) != 1L) throw malformed("a manifest of another shape")
            fun text(of: Map<*, *>, name: String) = of[name] as? String ?: throw malformed("the manifest lacks $name")
            fun number(of: Map<*, *>, name: String) = whole(of[name]) ?: throw malformed("the manifest lacks $name")
            val versionText = text(m, "version")
            val artifacts = (m["artifacts"] as? List<*> ?: throw malformed("the manifest lacks artifacts")).map { item ->
                val a = item as? Map<*, *> ?: throw malformed("an artifact that is not one")
                val mirrors = if ("mirrors" in a) a["mirrors"] as? List<*> ?: throw malformed("an artifact's mirrors") else emptyList<Any?>()
                val artifact = Artifact(
                    text(a, "name"), text(a, "os"), text(a, "arch"), text(a, "kind"), text(a, "sha256"), number(a, "size"), text(a, "url"),
                    mirrors.map { it as? String ?: throw malformed("an artifact's mirrors") },
                )
                if (!OtaBytes.isSha256(artifact.sha256)) throw malformed("an artifact's SHA-256 is not 64 lowercase hex digits")
                if (artifact.name.isEmpty() || artifact.name.startsWith('.') || artifact.name.any { it in "/\\\"" }) throw malformed("an artifact's name is not a file's")
                artifact
            }
            return OtaManifest(
                channel = text(m, "channel"),
                versionText = versionText,
                version = OtaVersion.parse(versionText) ?: throw malformed("the manifest's version is not one"),
                seq = number(m, "manifest_seq"),
                publishedAt = number(m, "published_at"),
                expiresAt = number(m, "expires_at"),
                rootVersion = number(m, "root_version"),
                commit = textOrNull(m["commit"]) ?: "",
                minNativeVersion = textOrNull(m["min_native_version"])?.let { OtaVersion.parseFloor(it) ?: throw malformed("min_native_version is not a version") },
                notes = textOrNull(m["notes"]) ?: "",
                artifacts = artifacts,
            )
        }
    }
}

internal object OtaVerifier {
    /** What a release manifest is signed under: a signature made for anything else never passes for one. */
    const val NAMESPACE = "pill-release"

    /**
     * The manifest, and its bytes' SHA-256, when it may be taken: signed by [root], of [channel], of a root this build
     * holds, not past its expiry, and neither older than the newest one taken nor another at the same sequence.
     */
    fun verify(
        manifest: ByteArray,
        signature: ByteArray,
        root: OtaRoot,
        channel: String,
        now: Long,
        seenSeq: Long = 0,
        seenSha256: String = "",
    ): Pair<OtaManifest, String> {
        root.check(manifest, NAMESPACE, OtaSignature.split(signature))
        val said = OtaManifest.parse(manifest)
        if (said.channel != channel) throw OtaException(OtaException.Code.WRONG_CHANNEL, "the manifest is for another channel")
        if (said.rootVersion > root.version) throw OtaException(OtaException.Code.NEEDS_NEWER_ROOT, "the manifest needs root ${said.rootVersion}")
        if (now >= said.expiresAt) throw OtaException(OtaException.Code.EXPIRED, "the manifest expired at ${said.expiresAt}")
        val digest = OtaBytes.hex(OtaBytes.sha256(manifest))
        if (said.seq < seenSeq || said.seq == seenSeq && seenSeq != 0L && digest != seenSha256) {
            throw OtaException(OtaException.Code.STALE_SEQ, "sequence ${said.seq}, and $seenSeq was already taken")
        }
        return said to digest
    }

    sealed interface Offer {
        data object UpToDate : Offer

        /** This release's UI needs a newer app from the store: nothing to say, nothing to do. */
        data object NativeTooOld : Offer
        data object NoBundle : Offer
        data class Bundle(val artifact: OtaManifest.Artifact) : Offer
    }

    /** What a verified manifest offers this app: a newer UI than the one running and the one it shipped with. */
    fun offer(manifest: OtaManifest, running: OtaVersion, bundled: OtaVersion, native: OtaVersion?): Offer = when {
        manifest.version <= running || manifest.version <= bundled -> Offer.UpToDate
        manifest.minNativeVersion != null && native?.meets(manifest.minNativeVersion) != true -> Offer.NativeTooOld
        else -> manifest.webUi?.let(Offer::Bundle) ?: Offer.NoBundle
    }
}

/** Where an update may come from, as plain text: what does not match is never asked for. */
internal object OtaUrls {
    // Letters, digits and a few marks: nothing encoded, no query, no port, no sign-in.
    private val PLAIN_PATH = Regex("[0-9A-Za-z._/+~-]+")

    /** [testBase] is a unit test's own server; an app never passes one. */
    fun allowed(url: String, testBase: String? = null): Boolean {
        val prefixes = listOfNotNull("https://releases.pill.dev/", "https://github.com/pill-tech/pill/releases/download/", testBase?.let { "$it/" })
        val path = url.substring((prefixes.firstOrNull(url::startsWith) ?: return false).length)
        return PLAIN_PATH.matches(path) && path.split('/').none { it == ".." || it == "." }
    }

    /**
     * A redirect stays among the same places, but GitHub hands a release's file to its own file host. What comes from
     * there is still held to the size and SHA-256 the signed manifest gives.
     */
    fun redirectAllowed(from: String, to: String, testBase: String? = null): Boolean =
        allowed(to, testBase) || from.startsWith("https://github.com/") &&
            (to.startsWith("https://release-assets.githubusercontent.com/") || to.startsWith("https://objects.githubusercontent.com/"))
}
