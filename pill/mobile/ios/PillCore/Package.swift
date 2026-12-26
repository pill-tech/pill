// swift-tools-version: 5.9
import PackageDescription

// PillCore: the Swift shared by the app, the notification service extension and the share extension (push
// decryption, the payload reader, the App Group Keychain, the lock-screen answer queue). It is a package of its own so
// `swift test` checks it against `../../test-vectors` without Xcode, on macOS or in a Linux container.
//
// CryptoKit only exists on Apple platforms; on Linux the same API comes from swift-crypto, which Apple builds never
// link. Pinned to 4.5.2, the newest release whose manifest a Swift 6.1 toolchain reads (5.x needs 6.2). zlib (`OtaZip`)
// is the system's on both: Apple's SDKs have a `zlib` module, and Linux gets one from `CZlib`.
let package = Package(
    name: "PillCore",
    platforms: [.iOS(.v16), .macOS(.v13)],
    products: [
        .library(name: "PillCore", targets: ["PillCore"]),
    ],
    dependencies: [
        .package(url: "https://github.com/apple/swift-crypto.git", exact: "4.5.2"),
    ],
    targets: [
        .target(
            name: "PillCore",
            dependencies: [
                .product(name: "Crypto", package: "swift-crypto", condition: .when(platforms: [.linux])),
                .target(name: "CZlib", condition: .when(platforms: [.linux])),
            ],
            path: "Sources/PillCore"
        ),
        .systemLibrary(name: "CZlib", path: "Sources/CZlib", pkgConfig: "zlib", providers: [.apt(["zlib1g-dev"])]),
        .testTarget(
            name: "PillCoreTests",
            dependencies: ["PillCore"],
            path: "Tests/PillCoreTests"
        ),
    ],
    swiftLanguageVersions: [.v5]
)
