// swift-tools-version: 5.10
import PackageDescription

let package = Package(
    name: "Kangaroo",
    platforms: [.macOS(.v14)],
    products: [.executable(name: "Kangaroo", targets: ["Kangaroo"])],
    dependencies: [
        .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.10.1"),
    ],
    targets: [
        .executableTarget(
            name: "Kangaroo",
            dependencies: [.product(name: "Sparkle", package: "Sparkle")],
            resources: [.process("Resources")]
        ),
        .testTarget(name: "KangarooTests", dependencies: ["Kangaroo"]),
    ]
)
