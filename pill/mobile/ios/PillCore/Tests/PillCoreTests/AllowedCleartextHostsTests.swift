import XCTest
@testable import PillCore

/// The same table as Android's `AllowedCleartextHostsTest.kt`.
final class AllowedCleartextHostsTests: XCTestCase {
    private func yes(_ hosts: String...) { hosts.forEach { XCTAssertTrue(AllowedCleartextHosts.isAllowed($0), $0) } }
    private func no(_ hosts: String?...) { hosts.forEach { XCTAssertFalse(AllowedCleartextHosts.isAllowed($0), $0 ?? "nil") } }

    func testThisMachine() {
        yes("localhost", "LOCALHOST", "127.0.0.1", "127.9.8.7", "::1", "[::1]", "0:0:0:0:0:0:0:1")
        no("a.localhost", "127.1", "127.0.0.256", "::2", "0.0.0.0")
    }

    func testTheLocalNetwork() {
        yes("10.0.0.1", "10.255.255.255", "172.16.0.1", "172.31.255.255", "192.168.1.20", "[fd12:3456::1]", "fc00::1")
        no("172.15.255.255", "172.32.0.1", "192.167.1.1", "192.169.0.1", "11.0.0.1", "fe80::1", "mac.local")
    }

    func testTheTailnet() {
        yes("100.64.0.0", "100.64.0.1", "100.64.0.10", "100.127.255.255", "fd7a:115c:a1e0::1", "[FD7A:115C:A1E0:AB12::9]", "::ffff:100.101.1.2")
        yes("::ffff:6465:102", "[::ffff:6465:102]", "0:0:0:0:0:ffff:6465:102")
        no("100.63.255.255", "100.128.0.0", "100.128.0.1", "fe7a::1", "::ffff:808:808", "::ffff:6480:1")
    }

    func testAnythingElse() {
        no(nil, "", " ", "[", "]", "[]", ":", "::", ":::", "hub.example.com", "mbp.tail1234.ts.net", "8.8.8.8", "2001:db8::1", "::ffff:8.8.8.8")
        no("1:2:3:4:5:6:7:8:9", "1::2::3", "100.64.0.1.example.com", "gggg::1", "10.0.0.1.", "10.0.0.+1", "10.0.0.१", "fd00:::1", "fd00:1", "fd00::1:")
    }

    /// A leading-zero octet reads as octal to some resolvers (`010.0.0.1` is `8.0.0.1`).
    func testLeadingZeroOctets() {
        no("010.0.0.1", "0127.0.0.1", "127.0.0.01", "100.077.0.1", "100.64.00.1", "192.168.001.1", "00.0.0.0", "::ffff:100.064.0.1")
        yes("100.64.0.1", "10.0.0.0", "127.0.0.0")
    }

    func testOnlyAWebAddressIsShared() {
        for ok in ["https://pill.dev/docs", "http://192.168.1.20:7420/x", "HTTPS://pill.dev"] { XCTAssertEqual(ShareLink.url(ok)?.absoluteString, ok) }
        for bad in [nil, "", "pill.dev", "file:///etc/passwd", "FILE:///var/mobile/x", "file://localhost/x", "data:text/html,x", "javascript:alert(1)", "pill://ask/1", "ftp://a/b", "http:", "https:///x", "http:file:///x"] {
            XCTAssertNil(ShareLink.url(bad), bad ?? "nil")
        }
    }
}
