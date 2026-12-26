// Unpacks a web UI bundle (`pill/scripts/pack-web-ui.py`), after its size and SHA-256 matched the signed manifest. It
// still trusts nothing the archive says: names stay inside the folder, no links, no file twice, everything capped. A zip
// of the plain kind alone: one volume, stored or deflated entries, no encryption, no zip64. `OtaZip.kt` is Android's.

import Foundation
#if canImport(zlib)
import zlib
#else
import CZlib
#endif

public enum OtaZip {
    public struct Limits {
        public var entries = 5_000
        public var entryBytes = 50 << 20
        public var totalBytes = 150 << 20

        public init() {}
    }

    private struct Entry {
        let name: String
        let isDirectory: Bool
        let method: UInt16
        let crc: UInt32
        let packed: Int
        let size: Int
        let offset: Int
    }

    private static func bad(_ why: String) -> OtaError { OtaError(.badBundle, why) }

    /// Writes the archive's files into `folder`, which is made and must not be there yet. A failure leaves what it had
    /// written: the caller deletes the folder.
    public static func extract(_ archive: URL, into folder: URL, limits: Limits = Limits()) throws {
        let zip = try Data(contentsOf: archive, options: .mappedIfSafe)
        let (entries, directory) = try readDirectory(zip, limits: limits)
        let files = FileManager.default
        try files.createDirectory(at: folder, withIntermediateDirectories: true)
        guard try files.contentsOfDirectory(atPath: folder.path).isEmpty else { throw bad("the folder to unpack into is not empty") }
        for entry in entries {
            let target = folder.appendingPathComponent(entry.name, isDirectory: entry.isDirectory)
            if entry.isDirectory {
                try files.createDirectory(at: target, withIntermediateDirectories: true)
                continue
            }
            try files.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
            // Made here or not at all: two names can be one file where the disk ignores case.
            let made = open(target.path, O_WRONLY | O_CREAT | O_EXCL, 0o644)
            guard made >= 0 else { throw bad("\(entry.name) could not be made") }
            let out = FileHandle(fileDescriptor: made, closeOnDealloc: true)
            defer { try? out.close() }
            try unpack(entry, of: zip, before: directory, into: out)
            // On the disk before `state.json` names the bundle: a power cut leaves no half-written file in one said to be whole.
            try out.synchronize()
        }
    }

    private static func u16(_ zip: Data, _ at: Int) -> UInt16 {
        UInt16(zip[zip.startIndex + at]) | UInt16(zip[zip.startIndex + at + 1]) << 8
    }

    private static func u32(_ zip: Data, _ at: Int) -> UInt32 {
        UInt32(u16(zip, at)) | UInt32(u16(zip, at + 2)) << 16
    }

    private static func bytes(_ zip: Data, _ from: Int, _ count: Int) -> Data {
        zip.subdata(in: (zip.startIndex + from)..<(zip.startIndex + from + count))
    }

    /// Every entry, checked, and where the central directory starts.
    private static func readDirectory(_ zip: Data, limits: Limits) throws -> ([Entry], Int) {
        // The end record is the file's last 22 bytes: an archive with a comment is not one of ours.
        let end = zip.count - 22
        guard end >= 0, u32(zip, end) == 0x0605_4b50, u16(zip, end + 20) == 0 else { throw bad("not a zip archive") }
        let count = Int(u16(zip, end + 10))
        let size = Int(u32(zip, end + 12))
        let start = Int(u32(zip, end + 16))
        guard u16(zip, end + 4) == 0, u16(zip, end + 6) == 0, Int(u16(zip, end + 8)) == count, start + size == end else { throw bad("the zip's directory is not where it says") }
        guard count > 0, count <= limits.entries else { throw bad("\(count) entries") }
        // Room for every name at its longest, and more: a directory past it is not one of ours.
        guard size <= 16 << 20 else { throw bad("the zip's directory is too large") }

        var entries: [Entry] = []
        var seen: Set<String> = []
        var total = 0
        var at = start
        for _ in 0..<count {
            guard at + 46 <= end, u32(zip, at) == 0x0201_4b50 else { throw bad("the zip's directory is cut short") }
            let flags = u16(zip, at + 8)
            let nameLength = Int(u16(zip, at + 28))
            let next = at + 46 + nameLength + Int(u16(zip, at + 30)) + Int(u16(zip, at + 32))
            guard next <= end else { throw bad("the zip's directory is cut short") }
            let raw = bytes(zip, at + 46, nameLength)
            let said = String(decoding: raw, as: UTF8.self)
            guard Data(said.utf8) == raw else { throw bad("a name that is not UTF-8") }
            let isDirectory = raw.last == 0x2f
            let name = isDirectory ? String(decoding: raw.dropLast(), as: UTF8.self) : said
            guard isPlainName(name) else { throw bad("a name that leaves the folder") }
            guard seen.insert(name).inserted else { throw bad("\(name) is there twice") }
            // The Unix mode's type, where there is one: a plain file or a folder, never a link or a device.
            let type = u32(zip, at + 38) >> 16 & 0o170000
            guard type == 0 || type == (isDirectory ? 0o040000 : 0o100000) else { throw bad("\(name) is not a plain file") }
            let entry = Entry(
                name: name, isDirectory: isDirectory, method: u16(zip, at + 10), crc: u32(zip, at + 16),
                packed: Int(u32(zip, at + 20)), size: Int(u32(zip, at + 24)), offset: Int(u32(zip, at + 42))
            )
            guard flags & 0x2041 == 0 else { throw bad("\(name) is encrypted") }
            guard entry.method == 0 || entry.method == 8 else { throw bad("\(name) is packed in a way that is not taken") }
            guard !isDirectory || entry.size == 0 else { throw bad("a folder with contents of its own") }
            guard entry.size <= limits.entryBytes else { throw bad("\(name) is too large") }
            total += entry.size
            guard total <= limits.totalBytes else { throw bad("too large unpacked") }
            entries.append(entry)
            at = next
        }
        guard at == end else { throw bad("bytes after the zip's directory") }
        return (entries, start)
    }

    /// Relative, with no empty, `.` or `..` part, no backslash and no control character. Read as bytes, as the disk reads
    /// it: Swift takes a `/` with a combining mark after it for one character, and that is no `/`.
    static func isPlainName(_ name: String) -> Bool {
        guard !name.isEmpty, name.utf8.count <= 1024, !name.utf8.contains(where: { $0 == 0x5c || $0 < 0x20 || $0 == 0x7f }) else { return false }
        return name.utf8.split(separator: 0x2f, omittingEmptySubsequences: false).allSatisfy { part in
            !part.isEmpty && !part.elementsEqual(".".utf8) && !part.elementsEqual("..".utf8)
        }
    }

    private static func unpack(_ entry: Entry, of zip: Data, before directory: Int, into out: FileHandle) throws {
        guard entry.offset + 30 <= directory, u32(zip, entry.offset) == 0x0403_4b50 else { throw bad("\(entry.name) is not where the zip says") }
        let nameLength = Int(u16(zip, entry.offset + 26))
        let start = entry.offset + 30 + nameLength + Int(u16(zip, entry.offset + 28))
        guard start + entry.packed <= directory, bytes(zip, entry.offset + 30, nameLength) == Data(entry.name.utf8), u16(zip, entry.offset + 8) == entry.method else {
            throw bad("\(entry.name) is not what the zip's directory says")
        }
        let packed = zip[(zip.startIndex + start)..<(zip.startIndex + start + entry.packed)]
        var crc = crc32(0, nil, 0)
        var written = 0
        func write(_ piece: Data) throws {
            written += piece.count
            guard written <= entry.size else { throw bad("\(entry.name) is larger than the zip says") }
            crc = piece.withUnsafeBytes { crc32(crc, $0.bindMemory(to: UInt8.self).baseAddress, uInt(piece.count)) }
            try out.write(contentsOf: piece)
        }
        if entry.method == 0 {
            if !packed.isEmpty { try write(packed) }
        } else {
            try inflate(packed, name: entry.name, write)
        }
        guard written == entry.size, UInt32(truncatingIfNeeded: crc) == entry.crc else { throw bad("\(entry.name) does not match its checksum") }
    }

    /// Raw deflate, a piece at a time: what comes out is counted before it is kept.
    private static func inflate(_ packed: Data, name: String, _ write: (Data) throws -> Void) throws {
        guard !packed.isEmpty else { throw bad("\(name) is cut short") }
        var stream = z_stream()
        guard inflateInit2_(&stream, -MAX_WBITS, ZLIB_VERSION, Int32(MemoryLayout<z_stream>.size)) == Z_OK else { throw OtaError(.io, "zlib did not start") }
        defer { inflateEnd(&stream) }
        var buffer = [UInt8](repeating: 0, count: 64 << 10)
        try packed.withUnsafeBytes { (input: UnsafeRawBufferPointer) in
            stream.next_in = UnsafeMutablePointer(mutating: input.bindMemory(to: UInt8.self).baseAddress)
            stream.avail_in = uInt(input.count)
            while true {
                let (status, count) = buffer.withUnsafeMutableBufferPointer { out -> (Int32, Int) in
                    stream.next_out = out.baseAddress
                    stream.avail_out = uInt(out.count)
                    let status = zlibInflate(&stream)
                    return (status, out.count - Int(stream.avail_out))
                }
                if count > 0 { try write(Data(buffer[0..<count])) }
                if status == Z_STREAM_END { break }
                guard status == Z_OK, count > 0 || stream.avail_in > 0 else { throw bad("\(name) does not unpack") }
            }
            guard stream.avail_in == 0 else { throw bad("\(name) has bytes after its end") }
        }
    }
}

/// zlib's own `inflate`, from outside the type whose method shares its name.
private func zlibInflate(_ stream: UnsafeMutablePointer<z_stream>) -> Int32 {
    inflate(stream, Z_NO_FLUSH)
}

/// A web UI bundle, unpacked: whole, of the version its release says, and loading nothing from elsewhere.
public enum OtaBundle {
    // `foreignCode` in `scripts/sync-web.mjs` and `foreign_code` in `pill/scripts/pack-web-ui.py`, the same patterns letter for
    // letter: `ota-page-vectors.json` holds them all alike.
    private static let tag = try! NSRegularExpression(pattern: #"<([a-zA-Z][^\t\n\f\r />]*)"#)
    private static let attribute = try! NSRegularExpression(
        pattern: #"[\t\n\f\r /]*(=?[^\t\n\f\r />=]*)(?:[\t\n\f\r ]*=[\t\n\f\r ]*(?:"([^"]*)"|'([^']*)'|([^\t\n\f\r >]*)))?"#
    )
    private static let ownPath = try! NSRegularExpression(pattern: #"\A(?:(?:\.{0,2}/)?[A-Za-z0-9._@~+-]+(?:/[A-Za-z0-9._@~+-]+)*)\z"#)

    /// Why a page may run code or styles that are not the app's own files; nil when it cannot. Every `<` before a letter is
    /// read as a tag, in a comment or a script's text too, and an address is taken only as a plain path, so none needs
    /// decoding as a browser would (entities, backslashes, spaces, a scheme).
    static func foreignCode(_ html: String) -> String? {
        let page = html as NSString
        func group(_ match: NSTextCheckingResult, _ i: Int) -> String? {
            let range = match.range(at: i)
            return range.location == NSNotFound ? nil : page.substring(with: range)
        }
        for found in tag.matches(in: html, range: NSRange(location: 0, length: page.length)) {
            let name = (group(found, 1) ?? "").lowercased()
            if ["base", "iframe", "frame", "object", "embed"].contains(name) { return "holds a <\(name)>" }
            var at = NSMaxRange(found.range)
            var own = false
            while at < page.length, page.character(at: at) != 0x3e {
                guard let read = attribute.firstMatch(in: html, options: .anchored, range: NSRange(location: at, length: page.length - at)), read.range.length > 0 else {
                    return "does not read"
                }
                at = NSMaxRange(read.range)
                let said = (group(read, 1) ?? "").lowercased()
                let value = group(read, 2) ?? group(read, 3) ?? group(read, 4) ?? ""
                if said.hasPrefix("on") { return "holds a handler of its own" }
                if (name == "script" && ["src", "href", "xlink:href"].contains(said)) || (name == "link" && said == "href") {
                    guard ownPath.firstMatch(in: value, range: NSRange(location: 0, length: (value as NSString).length)) != nil else { return "loads what may be from another origin" }
                    own = true
                }
            }
            if name == "script", !own { return "holds a script of its own" }
        }
        return nil
    }

    public static func check(_ folder: URL, version: OtaVersion) throws {
        func bad(_ why: String) -> OtaError { OtaError(.badBundle, why) }
        guard let html = try? Data(contentsOf: folder.appendingPathComponent("index.html")), !html.isEmpty else { throw bad("no index.html") }
        let text = String(decoding: html, as: UTF8.self)
        // A browser takes a UTF-16 page as one, whose tags would not be read here.
        guard Data(text.utf8) == html else { throw bad("index.html is not UTF-8") }
        if let foreign = foreignCode(text) { throw bad("index.html \(foreign)") }
        guard let assets = try? FileManager.default.contentsOfDirectory(atPath: folder.appendingPathComponent("assets").path), !assets.isEmpty else { throw bad("no assets") }
        guard let said = try? self.version(ofStamp: Data(contentsOf: folder.appendingPathComponent("pill-build.json"))), said == version else {
            throw bad("pill-build.json is not of the release's version")
        }
    }

    /// The version in a `pill-build.json` (`app_version`, its `+<commit>` dropped); nil when it says none.
    static func version(ofStamp data: Data) -> OtaVersion? {
        versionText(ofStamp: data).flatMap(OtaVersion.parse)
    }

    /// The same as it is written.
    public static func versionText(ofStamp data: Data) -> String? {
        guard case .object(let stamp)? = StrictJSON.parse(data) else { return nil }
        return stamp["app_version"]?.string
    }
}
