// The loopback media proxy: a tiny HTTP/1.1 server on 127.0.0.1 that gives the player (`AVPlayer` behind `<video>`)
// a real byte-range URL for a file the page streams over pill.link. The page holds the bytes; the player asks
// `GET /m/<streamId>?t=<token>` with a `Range`; the server turns each request into a `range` op on one binary
// WebSocket (`/bridge?t=<token>`) the page keeps open, and writes the chunks the page sends back as a
// `206 Partial Content` body. A player that hangs up (a seek, a scrub, a teardown) is told to the page at once as
// `cancel`, so no relay bytes are fetched for nobody.
//
// The media-proxy contract (ops, frames, headers, limits) is shared byte for byte with the Android
// (`LoopbackMediaProxy.kt`) and desktop (`desktop/src/media_proxy.rs`) shells.
//
// Hard rules: bound to 127.0.0.1 only; every request and the WebSocket upgrade carry the per-process 256-bit token
// (`?t=`), checked in constant time, else 403; nothing logs the token, a URL, or a byte of media.
//
// The engine (`MediaProxyEngine`) is free of Network.framework and runs on one serial queue over a small transport
// protocol, so it is tested on Linux too; `LoopbackMediaProxy` puts it behind an `NWListener` on Apple platforms.

import Foundation
#if canImport(CryptoKit)
import CryptoKit
#else
import Crypto
#endif
#if canImport(Network)
import Network
#endif

// MARK: - Range

/// What a `Range` header asks of a stream of `size` bytes.
public enum MediaRange: Equatable {
    /// No range (or a unit other than `bytes`): the whole stream, `200`.
    case full
    /// One inclusive range, already clamped to the stream: `206`.
    case partial(start: UInt64, end: UInt64)
    /// `416`, with `Content-Range: bytes */<size>`.
    case unsatisfiable

    /// Reads `bytes=a-b`, `bytes=a-` and `bytes=-n`. Only the first range of a list is served; a malformed one is
    /// unsatisfiable, and so is every range of an empty stream.
    public static func parse(_ header: String, size: UInt64) -> MediaRange {
        let value = header.trimmingCharacters(in: .whitespaces)
        guard value.utf8.count >= 6, value.prefix(6).lowercased() == "bytes=" else { return .full }
        let list = value.dropFirst(6)
        let first = list.split(separator: ",", maxSplits: 1, omittingEmptySubsequences: false).first.map(String.init) ?? ""
        let spec = first.trimmingCharacters(in: .whitespaces)
        guard size > 0, let dash = spec.firstIndex(of: "-") else { return .unsatisfiable }
        let a = String(spec[..<dash])
        let b = String(spec[spec.index(after: dash)...])
        if a.isEmpty {
            guard let n = digits(b), n > 0 else { return .unsatisfiable }
            return .partial(start: n >= size ? 0 : size - n, end: size - 1)
        }
        guard let start = digits(a), start < size else { return .unsatisfiable }
        if b.isEmpty { return .partial(start: start, end: size - 1) }
        guard let end = digits(b), start <= end else { return .unsatisfiable }
        return .partial(start: start, end: min(end, size - 1))
    }

    /// Decimal digits only, at most `Int64.max` (the other shells read the same bound).
    static func digits(_ text: String) -> UInt64? {
        guard !text.isEmpty, text.utf8.allSatisfy({ $0 >= 0x30 && $0 <= 0x39 }), let value = Int64(text) else { return nil }
        return UInt64(value)
    }
}

// MARK: - HTTP

/// A parsed request head: request line and headers (names lowercased).
struct HTTPRequestHead {
    let method: String
    let path: String
    let query: String
    let headers: [String: String]

    func header(_ name: String) -> String? { headers[name] }

    /// The raw value of the first `t` in the query (never percent-decoded: the token is hex).
    var token: String? {
        for pair in query.split(separator: "&", omittingEmptySubsequences: true) {
            if pair == "t" { return "" }
            if pair.hasPrefix("t=") { return String(pair.dropFirst(2)) }
        }
        return nil
    }

    /// `head` is everything before the blank line.
    static func parse(_ head: [UInt8]) -> HTTPRequestHead? {
        let text = String(decoding: head, as: UTF8.self)
        var lines = text.components(separatedBy: "\r\n")
        guard !lines.isEmpty else { return nil }
        let requestLine = lines.removeFirst()
        let parts = requestLine.split(separator: " ", omittingEmptySubsequences: false)
        guard parts.count == 3, !parts[0].isEmpty, parts[1].hasPrefix("/"), parts[2].hasPrefix("HTTP/1.") else { return nil }
        let target = String(parts[1])
        let path: String
        let query: String
        if let mark = target.firstIndex(of: "?") {
            path = String(target[..<mark])
            query = String(target[target.index(after: mark)...])
        } else {
            path = target
            query = ""
        }
        var headers: [String: String] = [:]
        for line in lines where !line.isEmpty {
            guard let colon = line.firstIndex(of: ":") else { return nil }
            let name = line[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
            guard !name.isEmpty else { return nil }
            let value = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            if let earlier = headers[name] {
                headers[name] = earlier + ", " + value
            } else {
                headers[name] = value
            }
        }
        return HTTPRequestHead(method: String(parts[0]), path: path, query: query, headers: headers)
    }

    /// A comma-separated header as lowercased tokens (`Connection: keep-alive, Upgrade`).
    static func tokens(_ value: String?) -> [String] {
        (value ?? "").split(separator: ",").map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
    }
}

enum HTTPResponse {
    static func reason(_ status: Int) -> String {
        switch status {
        case 200: return "OK"
        case 206: return "Partial Content"
        case 400: return "Bad Request"
        case 403: return "Forbidden"
        case 404: return "Not Found"
        case 405: return "Method Not Allowed"
        case 416: return "Range Not Satisfiable"
        case 431: return "Request Header Fields Too Large"
        case 500: return "Internal Server Error"
        case 502: return "Bad Gateway"
        case 503: return "Service Unavailable"
        case 504: return "Gateway Timeout"
        default: return "Error"
        }
    }

    /// A bodiless answer that ends the connection.
    static func simple(_ status: Int, extra: [(String, String)] = []) -> Data {
        var text = "HTTP/1.1 \(status) \(reason(status))\r\n"
        for (name, value) in extra { text += "\(name): \(value)\r\n" }
        text += "Content-Length: 0\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
        return Data(text.utf8)
    }

    static func unsatisfiable(size: UInt64) -> Data {
        simple(416, extra: [("Content-Range", "bytes */\(size)")])
    }

    /// The head of a media answer: `200` (the whole stream, or HEAD) or `206` (with `Content-Range`).
    static func media(status: Int, mime: String, length: UInt64, range: (start: UInt64, end: UInt64, size: UInt64)?) -> Data {
        var text = "HTTP/1.1 \(status) \(reason(status))\r\n"
        text += "Content-Type: \(mime)\r\n"
        text += "Content-Length: \(length)\r\n"
        if let range { text += "Content-Range: bytes \(range.start)-\(range.end)/\(range.size)\r\n" }
        text += "Accept-Ranges: bytes\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox\r\nConnection: close\r\n\r\n"
        return Data(text.utf8)
    }
}

// MARK: - WebSocket (RFC 6455, server side)

public enum WebSocket {
    static let guid = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"

    /// `Sec-WebSocket-Accept` for a client's `Sec-WebSocket-Key`.
    public static func acceptKey(_ key: String) -> String {
        let digest = Insecure.SHA1.hash(data: Data((key.trimmingCharacters(in: .whitespaces) + guid).utf8))
        return Data(digest).base64EncodedString()
    }

    public static let text: UInt8 = 0x1
    public static let binary: UInt8 = 0x2
    public static let close: UInt8 = 0x8
    public static let ping: UInt8 = 0x9
    public static let pong: UInt8 = 0xA

    /// One whole frame (FIN set). Unmasked as a server sends; `mask` (4 bytes) as a client must.
    public static func frame(opcode: UInt8, payload: Data, mask: [UInt8]? = nil, fin: Bool = true) -> Data {
        var out = Data()
        out.append((fin ? 0x80 : 0) | opcode)
        let maskBit: UInt8 = mask == nil ? 0 : 0x80
        let count = payload.count
        if count < 126 {
            out.append(maskBit | UInt8(count))
        } else if count <= 0xFFFF {
            out.append(maskBit | 126)
            out.append(UInt8(count >> 8))
            out.append(UInt8(count & 0xFF))
        } else {
            out.append(maskBit | 127)
            for shift in stride(from: 56, through: 0, by: -8) { out.append(UInt8((UInt64(count) >> UInt64(shift)) & 0xFF)) }
        }
        if let mask {
            out.append(contentsOf: mask)
            var index = 0
            for byte in payload {
                out.append(byte ^ mask[index & 3])
                index += 1
            }
        } else {
            out.append(payload)
        }
        return out
    }

    /// A close frame with its 2-byte status code.
    public static func closeFrame(_ code: UInt16) -> Data {
        frame(opcode: close, payload: Data([UInt8(code >> 8), UInt8(code & 0xFF)]))
    }
}

/// Reads client frames out of a byte stream and assembles messages.
public struct WebSocketDecoder {
    public enum Event: Equatable {
        case text(Data)
        case binary(Data)
        case ping(Data)
        case pong(Data)
        case close(Data)
        /// The connection must be closed with this status code (1002 protocol error, 1009 too big).
        case failure(UInt16)
    }

    private var buffer: [UInt8] = []
    private var offset = 0
    private var fragmentOpcode: UInt8?
    private var fragment: [UInt8] = []
    let maxMessage: Int

    public init(maxMessage: Int) { self.maxMessage = maxMessage }

    public mutating func append(_ data: Data) {
        if offset > 0 && offset == buffer.count {
            buffer.removeAll(keepingCapacity: true)
            offset = 0
        } else if offset > 1 << 20 {
            buffer.removeFirst(offset)
            offset = 0
        }
        buffer.append(contentsOf: data)
    }

    /// The next event, or nil until more bytes come.
    public mutating func next() -> Event? {
        while true {
            let available = buffer.count - offset
            guard available >= 2 else { return nil }
            let b0 = buffer[offset]
            let b1 = buffer[offset + 1]
            guard b0 & 0x70 == 0 else { return .failure(1002) }
            let fin = b0 & 0x80 != 0
            let opcode = b0 & 0x0F
            guard b1 & 0x80 != 0 else { return .failure(1002) }
            var length = UInt64(b1 & 0x7F)
            var header = 2
            if length == 126 {
                guard available >= 4 else { return nil }
                length = UInt64(buffer[offset + 2]) << 8 | UInt64(buffer[offset + 3])
                header = 4
            } else if length == 127 {
                guard available >= 10 else { return nil }
                length = 0
                for i in 0..<8 { length = length << 8 | UInt64(buffer[offset + 2 + i]) }
                guard length >> 63 == 0 else { return .failure(1002) }
                header = 10
            }
            switch opcode {
            case 0x0, 0x1, 0x2, 0x8, 0x9, 0xA: break
            default: return .failure(1002)
            }
            if opcode >= 0x8 {
                guard fin, length <= 125 else { return .failure(1002) }
            } else {
                if opcode == 0x0 {
                    guard fragmentOpcode != nil else { return .failure(1002) }
                } else {
                    guard fragmentOpcode == nil else { return .failure(1002) }
                }
                let assembled = UInt64(opcode == 0x0 ? fragment.count : 0)
                guard length <= UInt64(maxMessage), assembled + length <= UInt64(maxMessage) else { return .failure(1009) }
            }
            let total = header + 4 + Int(length)
            guard available >= total else { return nil }
            let maskAt = offset + header
            let mask = (buffer[maskAt], buffer[maskAt + 1], buffer[maskAt + 2], buffer[maskAt + 3])
            var payload = [UInt8](repeating: 0, count: Int(length))
            let start = maskAt + 4
            buffer.withUnsafeBufferPointer { source in
                payload.withUnsafeMutableBufferPointer { target in
                    var i = 0
                    let n = target.count
                    while i < n {
                        let m: UInt8
                        switch i & 3 {
                        case 0: m = mask.0
                        case 1: m = mask.1
                        case 2: m = mask.2
                        default: m = mask.3
                        }
                        target[i] = source[start + i] ^ m
                        i += 1
                    }
                }
            }
            offset += total
            switch opcode {
            case 0x8: return .close(Data(payload))
            case 0x9: return .ping(Data(payload))
            case 0xA: return .pong(Data(payload))
            case 0x0:
                fragment.append(contentsOf: payload)
                if fin {
                    let whole = Data(fragment)
                    let kind = fragmentOpcode
                    fragment = []
                    fragmentOpcode = nil
                    return kind == 0x1 ? .text(whole) : .binary(whole)
                }
            default:
                if fin { return opcode == 0x1 ? .text(Data(payload)) : .binary(Data(payload)) }
                fragmentOpcode = opcode
                fragment = payload
            }
        }
    }
}

// MARK: - Token

public enum MediaProxyToken {
    /// 32 bytes from the system's CSPRNG (`SystemRandomNumberGenerator`: arc4random on Apple, getrandom on Linux) as
    /// 64 lowercase hex characters.
    public static func generate() -> String {
        var generator = SystemRandomNumberGenerator()
        var text = ""
        for _ in 0..<4 {
            let word = generator.next()
            for shift in stride(from: 56, through: 0, by: -8) {
                let byte = UInt8((word >> UInt64(shift)) & 0xFF)
                text += String(byte >> 4, radix: 16) + String(byte & 0xF, radix: 16)
            }
        }
        return text
    }

    /// Constant time over the expected token's length, whatever is given.
    static func matches(_ given: String?, expected: [UInt8]) -> Bool {
        let bytes = Array((given ?? "").utf8)
        var diff = bytes.count ^ expected.count
        for i in 0..<expected.count {
            diff |= Int(expected[i] ^ (i < bytes.count ? bytes[i] : 0))
        }
        return diff == 0
    }
}

// MARK: - Engine

/// One TCP connection as the engine sees it. Every call into it, and every completion out of it, is on the
/// engine's queue.
public protocol MediaProxyConnection: AnyObject {
    /// Writes in order; `completion(false)` when the connection failed.
    func write(_ data: Data, completion: @escaping (Bool) -> Void)
    /// Ends a finished answer: closes once everything written is flushed. A peer that stops reading is cut off only
    /// after a long spell with no progress at all, never while it still reads.
    func close()
    /// Cuts the connection now, dropping anything not yet sent: a player that left, a stalled or failed answer, a
    /// head that never came, a replaced bridge.
    func abort()
    /// Reading had been paused (`received` returned false while open): read again.
    func resumeReading()
}

/// The proxy's state machine. Not thread-safe: every method runs on `queue`.
public final class MediaProxyEngine {
    public struct Config {
        public var maxStreams = 64
        public var maxActiveRequests = 16
        public var maxConnections = 64
        public var maxHeaderBytes = 16384
        public var headerTimeout: TimeInterval = 10
        public var maxMessage = 16 << 20
        public var highWater = 4 << 20
        public var stallTimeout: TimeInterval = 2
        public init() {}
    }

    private enum Phase {
        case head([UInt8])
        case media(UInt32?)
        case bridge
    }

    private final class Conn {
        let io: MediaProxyConnection
        var phase: Phase
        var pending = 0
        init(io: MediaProxyConnection, phase: Phase) {
            self.io = io
            self.phase = phase
        }
    }

    private struct Stream {
        var size: UInt64
        var mime: String
    }

    private final class Request {
        let conn: Int
        let streamId: String
        let status: Int
        let mime: String
        let start: UInt64
        let end: UInt64
        let size: UInt64
        var delivered: UInt64 = 0
        var headersSent = false
        var expected: UInt64 { end - start + 1 }
        init(conn: Int, streamId: String, status: Int, mime: String, start: UInt64, end: UInt64, size: UInt64) {
            self.conn = conn
            self.streamId = streamId
            self.status = status
            self.mime = mime
            self.start = start
            self.end = end
            self.size = size
        }
    }

    public let config: Config
    let queue: DispatchQueue
    private let token: [UInt8]
    private var conns: [Int: Conn] = [:]
    private var nextConn = 1
    private var streams: [String: Stream] = [:]
    private var streamOrder: [String] = []
    private var requests: [UInt32: Request] = [:]
    private var nextReq: UInt32 = 1
    private var bridge: Int?
    private var decoder: WebSocketDecoder
    private var bridgePaused = false
    private var stalledOn: UInt32?
    private var stallGeneration = 0
    private var processing = false

    public init(token: String, config: Config = Config(), queue: DispatchQueue) {
        self.token = Array(token.utf8)
        self.config = config
        self.queue = queue
        decoder = WebSocketDecoder(maxMessage: config.maxMessage)
    }

    // Seen by tests.
    var connectionCount: Int { conns.count }
    var activeRequestCount: Int { requests.count }
    var registeredStreams: [String] { streamOrder }
    var hasBridge: Bool { bridge != nil }

    /// A new connection: its id, or nil when the server is full (close it).
    public func accept(_ io: MediaProxyConnection) -> Int? {
        guard conns.count < config.maxConnections else { return nil }
        let id = nextConn
        nextConn += 1
        conns[id] = Conn(io: io, phase: .head([]))
        queue.asyncAfter(deadline: .now() + config.headerTimeout) { [weak self] in
            guard let self, let conn = self.conns[id], case .head = conn.phase else { return }
            self.drop(id, abort: true)
        }
        return id
    }

    /// Bytes read from a connection. False: do not read again until `resumeReading` (or the connection is closing).
    public func received(_ id: Int, _ data: Data) -> Bool {
        guard let conn = conns[id] else { return false }
        switch conn.phase {
        case .head(var buffer):
            let searchFrom = max(0, buffer.count - 3)
            buffer.append(contentsOf: data)
            guard let end = Self.headEnd(buffer, from: searchFrom) else {
                if buffer.count > config.maxHeaderBytes {
                    respond(id, HTTPResponse.simple(431))
                    return false
                }
                conn.phase = .head(buffer)
                return true
            }
            guard end <= config.maxHeaderBytes else {
                respond(id, HTTPResponse.simple(431))
                return false
            }
            conn.phase = .media(nil)
            return route(id, conn, head: Array(buffer[..<end]), rest: Array(buffer[(end + 4)...]))
        case .media:
            // Nothing more is read from a player; reading only tells us when it hangs up.
            return true
        case .bridge:
            decoder.append(data)
            processBridge()
            return bridge == id && !bridgePaused
        }
    }

    /// The peer hung up or the connection failed.
    public func closed(_ id: Int) {
        guard let conn = conns.removeValue(forKey: id) else { return }
        conn.io.abort()
        switch conn.phase {
        case .media(let reqId?):
            if requests.removeValue(forKey: reqId) != nil {
                sendBridgeText("{\"op\":\"cancel\",\"reqId\":\(reqId)}")
                if stalledOn == reqId { resumeBridge() }
            }
        case .bridge:
            if bridge == id { bridgeGone() }
        default:
            break
        }
    }

    // MARK: Routing

    private static func headEnd(_ buffer: [UInt8], from: Int) -> Int? {
        guard buffer.count >= 4 else { return nil }
        var i = from
        while i + 3 < buffer.count {
            if buffer[i] == 13 && buffer[i + 1] == 10 && buffer[i + 2] == 13 && buffer[i + 3] == 10 { return i }
            i += 1
        }
        return nil
    }

    private func route(_ id: Int, _ conn: Conn, head: [UInt8], rest: [UInt8]) -> Bool {
        guard let request = HTTPRequestHead.parse(head) else {
            respond(id, HTTPResponse.simple(400))
            return false
        }
        guard MediaProxyToken.matches(request.token, expected: token) else {
            respond(id, HTTPResponse.simple(403))
            return false
        }
        if request.path == "/bridge" { return upgrade(id, conn, request, rest: rest) }
        guard request.path.hasPrefix("/m/") else {
            respond(id, HTTPResponse.simple(404))
            return false
        }
        // Only the bytes a stream can be registered under (`[A-Za-z0-9_-]`): `String ==` (and a dictionary key) treats
        // canonically equivalent text as equal (U+212A KELVIN SIGN is "K"), so anything else is no stream at all.
        let streamId = String(request.path.dropFirst(3))
        guard Self.validStreamId(streamId) else {
            respond(id, HTTPResponse.simple(404))
            return false
        }
        guard request.method == "GET" || request.method == "HEAD" else {
            respond(id, HTTPResponse.simple(405, extra: [("Allow", "GET, HEAD")]))
            return false
        }
        guard let index = streams.index(forKey: streamId), Array(streams[index].key.utf8) == Array(streamId.utf8) else {
            respond(id, HTTPResponse.simple(404))
            return false
        }
        let registered = streams[index].key
        let stream = streams[index].value
        if request.method == "HEAD" {
            respond(id, HTTPResponse.media(status: 200, mime: stream.mime, length: stream.size, range: nil))
            return false
        }
        switch request.header("range").map({ MediaRange.parse($0, size: stream.size) }) ?? .full {
        case .unsatisfiable:
            respond(id, HTTPResponse.unsatisfiable(size: stream.size))
            return false
        case .full:
            if stream.size == 0 {
                respond(id, HTTPResponse.media(status: 200, mime: stream.mime, length: 0, range: nil))
                return false
            }
            return forward(id, conn, registered, stream, status: 200, start: 0, end: stream.size - 1)
        case let .partial(start, end):
            return forward(id, conn, registered, stream, status: 206, start: start, end: end)
        }
    }

    private func forward(_ id: Int, _ conn: Conn, _ streamId: String, _ stream: Stream, status: Int, start: UInt64, end: UInt64) -> Bool {
        guard bridge != nil, requests.count < config.maxActiveRequests else {
            respond(id, HTTPResponse.simple(503))
            return false
        }
        let reqId = nextReq
        nextReq = nextReq == UInt32.max ? 1 : nextReq + 1
        requests[reqId] = Request(conn: id, streamId: streamId, status: status, mime: stream.mime, start: start, end: end, size: stream.size)
        conn.phase = .media(reqId)
        sendBridgeText("{\"op\":\"range\",\"reqId\":\(reqId),\"streamId\":\"\(streamId)\",\"start\":\(start),\"end\":\(end)}")
        // The bridge is paused behind a player that does not read: a new range (the `moov` at the end, a seek) would
        // wait behind it until the stall timeout. Give up on the stalled one now, as the timeout would, and read on.
        if let stalled = stalledOn, stalled != reqId {
            fail(stalled, status: 502, cancel: true)
        }
        return true
    }

    private func upgrade(_ id: Int, _ conn: Conn, _ request: HTTPRequestHead, rest: [UInt8]) -> Bool {
        guard request.method == "GET",
              HTTPRequestHead.tokens(request.header("upgrade")).contains("websocket"),
              HTTPRequestHead.tokens(request.header("connection")).contains("upgrade"),
              request.header("sec-websocket-version") == "13",
              let key = request.header("sec-websocket-key"), !key.isEmpty
        else {
            respond(id, HTTPResponse.simple(400))
            return false
        }
        if let old = bridge, let oldConn = conns[old] {
            // A page that reconnects replaces its bridge; what the old one was serving is failed, registrations kept.
            write(old, WebSocket.closeFrame(1001))
            conns.removeValue(forKey: old)
            oldConn.io.abort()
            bridgeGone()
        }
        bridge = id
        conn.phase = .bridge
        decoder = WebSocketDecoder(maxMessage: config.maxMessage)
        bridgePaused = false
        stalledOn = nil
        let answer = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: \(WebSocket.acceptKey(key))\r\n\r\n"
        write(id, Data(answer.utf8))
        if !rest.isEmpty {
            decoder.append(Data(rest))
            processBridge()
        }
        return bridge == id && !bridgePaused
    }

    // MARK: Bridge

    private func processBridge() {
        guard !processing else { return }
        processing = true
        defer { processing = false }
        while let id = bridge, !bridgePaused, let event = decoder.next() {
            switch event {
            case .text(let data):
                handleText(data)
            case .binary(let data):
                handleChunk(data)
            case .ping(let payload):
                write(id, WebSocket.frame(opcode: WebSocket.pong, payload: payload))
            case .pong:
                break
            case .close(let payload):
                write(id, WebSocket.frame(opcode: WebSocket.close, payload: payload.count >= 2 ? payload.prefix(2) : Data()))
                closeBridge(id)
            case .failure(let code):
                write(id, WebSocket.closeFrame(code))
                closeBridge(id)
            }
        }
    }

    private func closeBridge(_ id: Int) {
        guard let conn = conns.removeValue(forKey: id) else { return }
        conn.io.close()
        if bridge == id { bridgeGone() }
    }

    /// The bridge is gone (closed, failed or replaced): everything it was serving fails; registrations stay.
    private func bridgeGone() {
        bridge = nil
        bridgePaused = false
        stalledOn = nil
        stallGeneration += 1
        for reqId in Array(requests.keys) { fail(reqId, status: 502, cancel: false) }
    }

    private func resumeBridge() {
        bridgePaused = false
        stalledOn = nil
        stallGeneration += 1
        guard !processing else { return }
        processBridge()
        if let id = bridge, !bridgePaused { conns[id]?.io.resumeReading() }
    }

    private func sendBridgeText(_ text: String) {
        guard let id = bridge else { return }
        write(id, WebSocket.frame(opcode: WebSocket.text, payload: Data(text.utf8)))
    }

    private func handleText(_ data: Data) {
        guard let object = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any], let op = object["op"] as? String else { return }
        switch op {
        case "register":
            guard let streamId = object["streamId"] as? String, Self.validStreamId(streamId),
                  let size = Self.integer(object["size"], max: (1 << 53) - 1) else { return }
            register(streamId, size: size, mime: Self.cleanMime(object["mime"]))
        case "unregister":
            guard let streamId = object["streamId"] as? String, Self.validStreamId(streamId), streams[streamId] != nil else { return }
            removeStream(streamId)
        case "end":
            // A whole answer is already done (`handleChunk`); an `end` before that is a short one: 502 if nothing was
            // sent, else the connection is cut so the player sees the body fall short.
            guard let reqId = Self.integer(object["reqId"], max: UInt64(UInt32.max)), requests[UInt32(reqId)] != nil else { return }
            fail(UInt32(reqId), status: 502, cancel: false, flush: true)
        case "error":
            guard let reqId = Self.integer(object["reqId"], max: UInt64(UInt32.max)), requests[UInt32(reqId)] != nil else { return }
            var status = 502
            if let given = Self.integer(object["status"], max: 999), given >= 400, given <= 599 { status = Int(given) }
            fail(UInt32(reqId), status: status, cancel: false, flush: true)
        default:
            break
        }
    }

    private func handleChunk(_ data: Data) {
        guard data.count >= 4 else { return }
        let base = data.startIndex
        let reqId = UInt32(data[base]) << 24 | UInt32(data[base + 1]) << 16 | UInt32(data[base + 2]) << 8 | UInt32(data[base + 3])
        guard let request = requests[reqId], let conn = conns[request.conn] else { return }
        let take = min(UInt64(data.count - 4), request.expected - request.delivered)
        guard take > 0 else { return }
        var out = Data()
        if !request.headersSent {
            request.headersSent = true
            let range = request.status == 206 ? (request.start, request.end, request.size) : nil
            out.append(HTTPResponse.media(status: request.status, mime: request.mime, length: request.expected, range: range))
        }
        out.append(data.subdata(in: (base + 4)..<(base + 4 + Int(take))))
        request.delivered += take
        write(request.conn, out)
        if request.delivered == request.expected {
            // Whole: flushed and closed; no need to wait for `end`.
            requests.removeValue(forKey: reqId)
            conns.removeValue(forKey: request.conn)
            conn.io.close()
            if stalledOn == reqId { resumeBridge() }
            return
        }
        if conn.pending > config.highWater {
            bridgePaused = true
            stalledOn = reqId
            stallGeneration += 1
            let generation = stallGeneration
            queue.asyncAfter(deadline: .now() + config.stallTimeout) { [weak self] in
                guard let self, self.stallGeneration == generation, let stalled = self.stalledOn else { return }
                // The player keeps the connection but does not read: cut it off rather than hold every other range.
                self.fail(stalled, status: 502, cancel: true)
                if self.bridgePaused { self.resumeBridge() }
            }
        }
    }

    private func register(_ streamId: String, size: UInt64, mime: String) {
        if streams[streamId] != nil {
            streamOrder.removeAll { $0 == streamId }
        } else {
            while streams.count >= config.maxStreams, let oldest = streamOrder.first { removeStream(oldest) }
        }
        streams[streamId] = Stream(size: size, mime: mime)
        streamOrder.append(streamId)
    }

    private func removeStream(_ streamId: String) {
        streams.removeValue(forKey: streamId)
        streamOrder.removeAll { $0 == streamId }
        for (reqId, request) in requests where request.streamId == streamId {
            fail(reqId, status: 502, cancel: true)
        }
    }

    /// Ends a request that will not complete: its status (no byte sent yet) or a cut connection (some sent). `flush`
    /// (the page's own `end` or `error`) lets what was already queued reach the player before the close; otherwise
    /// (stall, bridge gone, stream dropped) the connection is cut at once.
    private func fail(_ reqId: UInt32, status: Int, cancel: Bool, flush: Bool = false) {
        guard let request = requests.removeValue(forKey: reqId) else { return }
        if let conn = conns[request.conn] {
            if request.headersSent {
                conns.removeValue(forKey: request.conn)
                if flush { conn.io.close() } else { conn.io.abort() }
            } else {
                respond(request.conn, HTTPResponse.simple(status))
            }
        }
        if cancel { sendBridgeText("{\"op\":\"cancel\",\"reqId\":\(reqId)}") }
        if stalledOn == reqId { resumeBridge() }
    }

    // MARK: Writing

    private func write(_ id: Int, _ data: Data) {
        guard let conn = conns[id] else { return }
        let count = data.count
        conn.pending += count
        // Completions are handled on a later turn of the queue, never inside the write that caused them.
        conn.io.write(data) { [weak self] ok in
            guard let self else { return }
            self.queue.async { [weak self] in self?.written(id, count, ok) }
        }
    }

    private func written(_ id: Int, _ count: Int, _ ok: Bool) {
        guard let conn = conns[id] else { return }
        conn.pending -= count
        guard ok else {
            closed(id)
            return
        }
        if let stalled = stalledOn, let request = requests[stalled], request.conn == id, conn.pending <= config.highWater {
            resumeBridge()
        }
    }

    /// Writes a whole answer and closes.
    private func respond(_ id: Int, _ data: Data) {
        write(id, data)
        drop(id)
    }

    private func drop(_ id: Int, abort: Bool = false) {
        guard let conn = conns.removeValue(forKey: id) else { return }
        if abort { conn.io.abort() } else { conn.io.close() }
    }

    // MARK: Values

    static func validStreamId(_ id: String) -> Bool {
        let bytes = Array(id.utf8)
        guard !bytes.isEmpty, bytes.count <= 128 else { return false }
        return bytes.allSatisfy { ($0 >= 0x30 && $0 <= 0x39) || ($0 >= 0x41 && $0 <= 0x5A) || ($0 >= 0x61 && $0 <= 0x7A) || $0 == 0x2D || $0 == 0x5F }
    }

    static func cleanMime(_ value: Any?) -> String {
        guard let mime = value as? String else { return "application/octet-stream" }
        let bytes = Array(mime.utf8)
        guard !bytes.isEmpty, bytes.count <= 255, bytes.allSatisfy({ $0 >= 0x20 && $0 <= 0x7E }) else { return "application/octet-stream" }
        return mime
    }

    /// A JSON number that is a whole number in `0...max`.
    static func integer(_ value: Any?, max: UInt64) -> UInt64? {
        let double: Double
        if let number = value as? NSNumber {
            double = number.doubleValue
        } else if let int = value as? Int {
            double = Double(int)
        } else if let real = value as? Double {
            double = real
        } else {
            return nil
        }
        guard double.isFinite, double >= 0, double == double.rounded(), double <= Double(max) else { return nil }
        return UInt64(double)
    }
}

// MARK: - Network.framework server

#if canImport(Network)
/// The process's one loopback media proxy. Started on the first `info`, kept for the app's life; a listener the
/// system tore down (the app suspended long enough) is started again on the next `info`, on a new port with the
/// same token.
public final class LoopbackMediaProxy {
    public static let shared = LoopbackMediaProxy()

    public struct Info {
        public let port: UInt16
        public let token: String
    }

    public enum StartError: Error {
        case noPort
    }

    private let queue = DispatchQueue(label: "dev.pill.app.media-proxy")
    private let token: String
    private let engine: MediaProxyEngine
    private var listener: NWListener?
    private var port: UInt16?
    private var waiting: [(Result<Info, Error>) -> Void] = []

    public init(config: MediaProxyEngine.Config = MediaProxyEngine.Config()) {
        token = MediaProxyToken.generate()
        engine = MediaProxyEngine(token: token, config: config, queue: queue)
    }

    /// `{port, token}`, starting the listener if it is not up. The completion runs on the proxy's queue.
    public func info(_ completion: @escaping (Result<Info, Error>) -> Void) {
        queue.async {
            if let port = self.port {
                completion(.success(Info(port: port, token: self.token)))
                return
            }
            self.waiting.append(completion)
            if self.listener == nil { self.start() }
        }
    }

    private func start() {
        let parameters = NWParameters.tcp
        // 127.0.0.1 only, never a LAN address: nothing but this device reaches it. `adopt` checks each peer is loopback too,
        // and the engine answers nobody without the token. Not `acceptLocalOnly` as well: with it iOS drops every loopback
        // connection before the handler hears of it (iOS 26.5 simulator, 27.2 SDK; macOS lets them through).
        parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: .any)
        let listener: NWListener
        do {
            listener = try NWListener(using: parameters)
        } catch {
            finish(.failure(error))
            return
        }
        self.listener = listener
        listener.newConnectionHandler = { [weak self] connection in self?.adopt(connection) }
        listener.stateUpdateHandler = { [weak self, weak listener] state in
            guard let self, let listener, self.listener === listener else { return }
            switch state {
            case .ready:
                guard let port = listener.port?.rawValue, port != 0 else {
                    self.stop(listener, .failure(StartError.noPort))
                    return
                }
                self.port = port
                self.finish(.success(Info(port: port, token: self.token)))
            case .failed(let error), .waiting(let error):
                self.stop(listener, .failure(error))
            case .cancelled:
                self.listener = nil
                self.port = nil
            default:
                break
            }
        }
        listener.start(queue: queue)
    }

    private func stop(_ listener: NWListener, _ result: Result<Info, Error>) {
        self.listener = nil
        port = nil
        listener.cancel()
        finish(result)
    }

    private func finish(_ result: Result<Info, Error>) {
        let waiters = waiting
        waiting = []
        for waiter in waiters { waiter(result) }
    }

    private func adopt(_ connection: NWConnection) {
        guard Self.isLoopback(connection.endpoint) else {
            connection.cancel()
            return
        }
        let io = NWProxyConnection(connection, queue: queue)
        guard let id = engine.accept(io) else {
            connection.cancel()
            return
        }
        io.attach(engine, id: id)
        connection.stateUpdateHandler = { [weak io, engine] state in
            switch state {
            case .ready:
                io?.receiveNext()
            case .failed, .cancelled:
                engine.closed(id)
                io?.detach()
            default:
                break
            }
        }
        connection.start(queue: queue)
    }

    private static func isLoopback(_ endpoint: NWEndpoint) -> Bool {
        guard case let .hostPort(host, _) = endpoint else { return false }
        switch host {
        case .ipv4(let address): return address.isLoopback
        case .ipv6(let address): return address.isLoopback
        default: return false
        }
    }
}

/// An `NWConnection` as the engine's transport; everything on the proxy's queue.
final class NWProxyConnection: MediaProxyConnection {
    private let connection: NWConnection
    private let queue: DispatchQueue
    private weak var engine: MediaProxyEngine?
    private var id = 0
    private var receiving = false
    private var closing = false
    private var cancelled = false
    /// Bumped on every send that completes: a graceful close is cut off only after `quietLimit` with none.
    private var progress = 0
    static let quietLimit: TimeInterval = 15

    init(_ connection: NWConnection, queue: DispatchQueue) {
        self.connection = connection
        self.queue = queue
    }

    func attach(_ engine: MediaProxyEngine, id: Int) {
        self.engine = engine
        self.id = id
    }

    /// The connection failed or was cancelled: no more state, and cancelled here if it is not yet (a connection that
    /// failed mid graceful flush still owes Network.framework its explicit `cancel()`).
    func detach() {
        closing = true
        connection.stateUpdateHandler = nil
        cancel()
    }

    func write(_ data: Data, completion: @escaping (Bool) -> Void) {
        // Held strongly until the send completes: a closing connection's progress is still counted.
        connection.send(content: data, completion: .contentProcessed { error in
            self.progress += 1
            completion(error == nil)
        })
    }

    func close() {
        guard !closing else { return }
        closing = true
        // Ends once everything before it went out (a slow reader still gets the whole answer), then the connection is
        // done. Only a peer that takes nothing at all for `quietLimit` is cut off.
        connection.send(content: nil, contentContext: .finalMessage, isComplete: true, completion: .contentProcessed { _ in self.cancel() })
        watchQuiet(since: progress)
    }

    func abort() {
        closing = true
        cancel()
    }

    private func cancel() {
        guard !cancelled else { return }
        cancelled = true
        connection.cancel()
    }

    private func watchQuiet(since: Int) {
        queue.asyncAfter(deadline: .now() + Self.quietLimit) {
            guard !self.cancelled else { return }
            if self.progress == since {
                self.cancel()
            } else {
                self.watchQuiet(since: self.progress)
            }
        }
    }

    func resumeReading() {
        receiveNext()
    }

    func receiveNext() {
        guard !receiving, !closing else { return }
        receiving = true
        connection.receive(minimumIncompleteLength: 1, maximumLength: 256 * 1024) { [weak self] data, _, isComplete, error in
            guard let self else { return }
            self.receiving = false
            guard let engine = self.engine else { return }
            var more = true
            if let data, !data.isEmpty { more = engine.received(self.id, data) }
            if isComplete || error != nil {
                engine.closed(self.id)
                return
            }
            if more { self.receiveNext() }
        }
    }
}
#endif
