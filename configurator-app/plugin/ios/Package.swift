// swift-tools-version:5.5

import PackageDescription

let package = Package(
    name: "tauri-plugin-rustmas-device",
    platforms: [
        .macOS(.v10_13),
        .iOS(.v15),
    ],
    products: [
        .library(
            name: "tauri-plugin-rustmas-device",
            type: .static,
            targets: ["tauri-plugin-rustmas-device"]),
    ],
    dependencies: [
        .package(name: "Tauri", path: "../.tauri/tauri-api")
    ],
    targets: [
        .target(
            name: "tauri-plugin-rustmas-device",
            dependencies: [
                .byName(name: "Tauri")
            ],
            path: "Sources")
    ]
)
