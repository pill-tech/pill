package dev.pill.app

import java.io.File
import java.io.FileOutputStream
import java.io.OutputStream
import java.io.RandomAccessFile
import java.util.zip.CRC32
import java.util.zip.DataFormatException
import java.util.zip.Inflater

/**
 * Unpacks a web UI bundle (`pill/scripts/pack-web-ui.py`), after its size and SHA-256 matched the signed manifest. It still
 * trusts nothing the archive says: names stay inside the folder, no links, no file twice, everything capped. A zip of the
 * plain kind alone: one volume, stored or deflated entries, no encryption, no zip64. `OtaZip.swift` is iOS's.
 *
 * It reads the archive's directory itself: `ZipInputStream` and `ZipFile` never say an entry is a link.
 */
internal object OtaZip {
    class Limits(val entries: Int = 5_000, val entryBytes: Long = 50L shl 20, val totalBytes: Long = 150L shl 20)

    private class Entry(val name: String, val isDirectory: Boolean, val method: Int, val crc: Long, val packed: Long, val size: Long, val offset: Long)

    private fun bad(why: String) = OtaException(OtaException.Code.BAD_BUNDLE, why)

    private fun ByteArray.u16(at: Int): Int = (this[at].toInt() and 0xff) or ((this[at + 1].toInt() and 0xff) shl 8)
    private fun ByteArray.u32(at: Int): Long = u16(at).toLong() or (u16(at + 2).toLong() shl 16)

    private fun RandomAccessFile.read(from: Long, count: Int): ByteArray = ByteArray(count).also {
        seek(from)
        readFully(it)
    }

    /**
     * Writes the archive's files into [folder], which is made and must hold nothing yet. A failure leaves what it had
     * written: the caller deletes the folder.
     */
    fun extract(archive: File, folder: File, limits: Limits = Limits()) {
        RandomAccessFile(archive, "r").use { zip ->
            val (entries, directory) = readDirectory(zip, limits)
            folder.mkdirs()
            if (folder.list()?.isEmpty() != true) throw bad("the folder to unpack into is not an empty one")
            for (entry in entries) {
                val target = File(folder, entry.name)
                val parent = if (entry.isDirectory) target else target.parentFile!!
                if (!parent.isDirectory && !parent.mkdirs()) throw bad("${entry.name} could not be made")
                if (entry.isDirectory) continue
                // Two names can be one file where the disk ignores case.
                if (!target.createNewFile()) throw bad("${entry.name} could not be made")
                FileOutputStream(target).use {
                    unpack(entry, zip, directory, it)
                    // On the disk before `state.json` names the bundle: a power cut leaves no half-written file in one said to be
                    // whole.
                    it.fd.sync()
                }
            }
        }
    }

    /** Every entry, checked, and where the central directory starts. */
    private fun readDirectory(zip: RandomAccessFile, limits: Limits): Pair<List<Entry>, Long> {
        // The end record is the file's last 22 bytes: an archive with a comment is not one of ours.
        val end = zip.length() - 22
        if (end < 0) throw bad("not a zip archive")
        val tail = zip.read(end, 22)
        if (tail.u32(0) != 0x06054b50L || tail.u16(20) != 0) throw bad("not a zip archive")
        val count = tail.u16(10)
        val size = tail.u32(12)
        val start = tail.u32(16)
        if (tail.u16(4) != 0 || tail.u16(6) != 0 || tail.u16(8) != count || start + size != end) throw bad("the zip's directory is not where it says")
        if (count == 0 || count > limits.entries) throw bad("$count entries")
        // Room for every name at its longest, and more: a directory past it is not one of ours.
        if (size > 16L shl 20) throw bad("the zip's directory is too large")
        val directory = zip.read(start, size.toInt())

        val entries = ArrayList<Entry>(count)
        val seen = HashSet<String>()
        var total = 0L
        var at = 0
        repeat(count) {
            if (at + 46 > directory.size || directory.u32(at) != 0x02014b50L) throw bad("the zip's directory is cut short")
            val flags = directory.u16(at + 8)
            val nameLength = directory.u16(at + 28)
            val next = at + 46 + nameLength + directory.u16(at + 30) + directory.u16(at + 32)
            if (next > directory.size) throw bad("the zip's directory is cut short")
            val said = OtaBytes.utf8(directory.copyOfRange(at + 46, at + 46 + nameLength)) ?: throw bad("a name that is not UTF-8")
            val isDirectory = said.endsWith('/')
            val name = if (isDirectory) said.dropLast(1) else said
            if (!isPlainName(name)) throw bad("a name that leaves the folder")
            if (!seen.add(name)) throw bad("$name is there twice")
            // The Unix mode's type, where there is one: a plain file or a folder, never a link or a device.
            val type = (directory.u32(at + 38) ushr 16).toInt() and 0xf000
            if (type != 0 && type != (if (isDirectory) 0x4000 else 0x8000)) throw bad("$name is not a plain file")
            val entry = Entry(name, isDirectory, directory.u16(at + 10), directory.u32(at + 16), directory.u32(at + 20), directory.u32(at + 24), directory.u32(at + 42))
            if (flags and 0x2041 != 0) throw bad("$name is encrypted")
            if (entry.method != 0 && entry.method != 8) throw bad("$name is packed in a way that is not taken")
            if (isDirectory && entry.size != 0L) throw bad("a folder with contents of its own")
            if (entry.size > limits.entryBytes) throw bad("$name is too large")
            total += entry.size
            if (total > limits.totalBytes) throw bad("too large unpacked")
            entries += entry
            at = next
        }
        if (at != directory.size) throw bad("bytes after the zip's directory")
        return entries to start
    }

    /** Relative, with no empty, `.` or `..` part, no backslash and no control character. */
    fun isPlainName(name: String): Boolean =
        name.isNotEmpty() && name.toByteArray().size <= 1024 && name.none { it == '\\' || it < ' ' || it == '\u007f' } &&
            name.split('/').none { it.isEmpty() || it == "." || it == ".." }

    private fun unpack(entry: Entry, zip: RandomAccessFile, directory: Long, out: OutputStream) {
        if (entry.offset + 30 > directory) throw bad("${entry.name} is not where the zip says")
        val header = zip.read(entry.offset, 30)
        val name = entry.name.toByteArray()
        val start = entry.offset + 30 + header.u16(26) + header.u16(28)
        if (header.u32(0) != 0x04034b50L || header.u16(8) != entry.method || header.u16(26) != name.size || start + entry.packed > directory ||
            !zip.read(entry.offset + 30, name.size).contentEquals(name)
        ) {
            throw bad("${entry.name} is not what the zip's directory says")
        }
        val crc = CRC32()
        var written = 0L
        fun write(piece: ByteArray, count: Int) {
            written += count
            if (written > entry.size) throw bad("${entry.name} is larger than the zip says")
            crc.update(piece, 0, count)
            out.write(piece, 0, count)
        }
        zip.seek(start)
        var left = entry.packed
        val input = ByteArray(64 shl 10)
        fun next(): Int {
            val count = minOf(left, input.size.toLong()).toInt()
            zip.readFully(input, 0, count)
            left -= count
            return count
        }
        if (entry.method == 0) {
            while (left > 0) write(input, next())
        } else {
            val inflater = Inflater(true)
            try {
                val buffer = ByteArray(64 shl 10)
                while (!inflater.finished()) {
                    // What comes out is counted before it is kept.
                    val count = inflater.inflate(buffer)
                    if (count > 0) {
                        write(buffer, count)
                    } else if (!inflater.finished()) {
                        if (!inflater.needsInput() || left == 0L) throw bad("${entry.name} does not unpack")
                        inflater.setInput(input, 0, next())
                    }
                }
                if (left > 0 || inflater.remaining > 0) throw bad("${entry.name} has bytes after its end")
            } catch (_: DataFormatException) {
                throw bad("${entry.name} does not unpack")
            } finally {
                inflater.end()
            }
        }
        if (written != entry.size || crc.value != entry.crc) throw bad("${entry.name} does not match its checksum")
    }
}

/** A web UI bundle, unpacked: whole, of the version its release says, and loading nothing from elsewhere. */
internal object OtaBundle {
    // `foreignCode` in `scripts/sync-web.mjs` and `foreign_code` in `pill/scripts/pack-web-ui.py`, the same patterns letter for
    // letter: `ota-page-vectors.json` holds them all alike.
    private val TAG = Regex("""<([a-zA-Z][^\t\n\f\r />]*)""")
    private val ATTRIBUTE = Regex("""[\t\n\f\r /]*(=?[^\t\n\f\r />=]*)(?:[\t\n\f\r ]*=[\t\n\f\r ]*(?:"([^"]*)"|'([^']*)'|([^\t\n\f\r >]*)))?""")
    private val OWN_PATH = Regex("""(?:\.{0,2}/)?[A-Za-z0-9._@~+-]+(?:/[A-Za-z0-9._@~+-]+)*""")

    /**
     * Why a page may run code or styles that are not the app's own files; null when it cannot. Every `<` before a letter is
     * read as a tag, in a comment or a script's text too, and an address is taken only as a plain path, so none needs decoding
     * as a browser would (entities, backslashes, spaces, a scheme).
     */
    fun foreignCode(html: String): String? {
        for (found in TAG.findAll(html)) {
            val name = found.groupValues[1].lowercase()
            if (name in setOf("base", "iframe", "frame", "object", "embed")) return "holds a <$name>"
            var at = found.range.last + 1
            var own = false
            while (at < html.length && html[at] != '>') {
                val read = ATTRIBUTE.matchAt(html, at)?.takeIf { it.value.isNotEmpty() } ?: return "does not read"
                at = read.range.last + 1
                val said = read.groupValues[1].lowercase()
                // At most one of the three is there.
                val value = read.groupValues.drop(2).firstOrNull { it.isNotEmpty() }.orEmpty()
                if (said.startsWith("on")) return "holds a handler of its own"
                if (name == "script" && said in setOf("src", "href", "xlink:href") || name == "link" && said == "href") {
                    if (!OWN_PATH.matches(value)) return "loads what may be from another origin"
                    own = true
                }
            }
            if (name == "script" && !own) return "holds a script of its own"
        }
        return null
    }

    fun check(folder: File, version: OtaVersion) {
        fun bad(why: String) = OtaException(OtaException.Code.BAD_BUNDLE, why)
        val page = File(folder, "index.html").takeIf { it.isFile }?.readBytes() ?: ByteArray(0)
        if (page.isEmpty()) throw bad("no index.html")
        // A browser takes a UTF-16 page as one, whose tags would not be read here.
        val html = OtaBytes.utf8(page) ?: throw bad("index.html is not UTF-8")
        foreignCode(html)?.let { throw bad("index.html $it") }
        if (File(folder, "assets").list().isNullOrEmpty()) throw bad("no assets")
        val said = File(folder, "pill-build.json").takeIf { it.isFile }?.let { versionText(it.readText()) }?.let(OtaVersion::parse)
        if (said != version) throw bad("pill-build.json is not of the release's version")
    }

    /** The version a `pill-build.json` says (`app_version`), as it is written; null when it says none. */
    private fun versionText(stamp: String): String? = try {
        (StrictJson.parse(stamp) as? Map<*, *>)?.get("app_version") as? String
    } catch (_: StrictJson.Malformed) {
        null
    }
}
