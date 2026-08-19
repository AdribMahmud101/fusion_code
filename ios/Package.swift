// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "FusionCodeKit",
    platforms: [
        .iOS(.v17),
        .macOS(.v14),
    ],
    products: [
        .library(name: "FusionCodeKit", targets: ["FusionCodeKit"])
    ],
    targets: [
        .target(
            name: "FusionCodeKit",
            swiftSettings: [.enableUpcomingFeature("StrictConcurrency")]
        ),
        .testTarget(
            name: "FusionCodeKitTests",
            dependencies: ["FusionCodeKit"]
        ),
    ]
)
