// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "Tunnelbar",
    platforms: [.macOS(.v14)],
    targets: [
        // Built by scripts/build-ffi.sh (Rust core + UniFFI headers).
        .binaryTarget(name: "tunnelbar_ffiFFI", path: "TunnelbarFFI.xcframework"),
        .executableTarget(
            name: "Tunnelbar",
            dependencies: ["tunnelbar_ffiFFI"],
            path: "Sources/Tunnelbar",
            linkerSettings: [
                .linkedFramework("Security"),
                .linkedFramework("SystemConfiguration"),
            ]
        ),
    ],
    // UniFFI-generated code is not yet annotated for Swift 6 strict concurrency.
    swiftLanguageModes: [.v5]
)
