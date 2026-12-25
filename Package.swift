// swift-tools-version:5.9
// The Swift library, SpudKit. It is up here because Xcode only looks here.
import PackageDescription

let package = Package(
    name: "SpudKit",
    platforms: [.macOS(.v11)],
    products: [.library(name: "SpudKit", targets: ["SpudKit"])],
    targets: [
        .target(name: "SpudKit", path: "swift/Sources/SpudKit"),
        .testTarget(name: "SpudKitTests", dependencies: ["SpudKit"], path: "swift/Tests/SpudKitTests"),
    ]
)
