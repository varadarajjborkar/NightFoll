// swift-tools-version:6.0
import PackageDescription

let package = Package(
    name: "nf-exec-mac",
    platforms: [.macOS(.v14)],
    products: [
        .executable(name: "nf-exec-mac", targets: ["nf-exec-mac"]),
        .library(name: "NFExecCore", targets: ["NFExecCore"]),
    ],
    dependencies: [
        .package(url: "https://github.com/modelcontextprotocol/swift-sdk.git", from: "0.12.1"),
    ],
    targets: [
        .target(
            name: "NFExecCore",
            dependencies: [.product(name: "MCP", package: "swift-sdk")],
            linkerSettings: [
                .linkedFramework("CoreAudio"),
                .linkedFramework("CoreWLAN"),
                .linkedFramework("ApplicationServices"),
                .linkedFramework("ScreenCaptureKit"),
                .linkedFramework("AppKit"),
            ]
        ),
        .executableTarget(name: "nf-exec-mac", dependencies: ["NFExecCore"]),
        .testTarget(name: "NFExecCoreTests", dependencies: ["NFExecCore"]),
    ],
    swiftLanguageModes: [.v5]
)
