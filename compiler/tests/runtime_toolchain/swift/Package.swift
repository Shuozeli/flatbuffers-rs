// swift-tools-version:6.2
// The runtime and its tests, without the dependencies of upstream's package.
import PackageDescription

let settings: [SwiftSetting] = [.enableUpcomingFeature("ExistentialAny")]

let package = Package(
  name: "UpstreamTests",
  // For InlineArray.
  platforms: [.macOS("26.0")],
  targets: [
    .target(name: "Common", path: "swift/Sources/Common", swiftSettings: settings),
    .target(
      name: "FlatBuffers",
      dependencies: ["Common"],
      path: "swift/Sources/FlatBuffers",
      exclude: ["Documentation.docc"],
      swiftSettings: settings),
    .testTarget(
      name: "FlatbuffersTests",
      dependencies: ["FlatBuffers"],
      path: "tests/swift/Tests/Flatbuffers",
      exclude: ["monsterdata_test.mon"]),
  ],
  swiftLanguageModes: [.v6])
