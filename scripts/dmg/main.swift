// Run through scripts/make-dmg.sh.
import Foundation

let repo = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
let tauri = repo.appendingPathComponent("src-tauri")
let work = FileManager.default.temporaryDirectory.appendingPathComponent("stackport-dmg-\(UUID().uuidString)")
do {
    defer { try? FileManager.default.removeItem(at: work) }
    let installer = try Installer(config: tauri.appendingPathComponent("tauri.conf.json"))
    if CommandLine.arguments.dropFirst().first == "background" {
        try drawBackground(for: installer)
        print("wrote \(installer.background.path) (\(installer.stamp))")
        exit(0)
    }
    let bundle = tauri.appendingPathComponent("target/release/bundle")
    let app = bundle.appendingPathComponent("macos/\(installer.name).app")
    guard FileManager.default.fileExists(atPath: app.path) else {
        throw Failure(description: "\(app.path) is not there yet; `pnpm dmg` builds it first")
    }
    let output = bundle.appendingPathComponent("dmg/\(installer.name)_\(installer.version)_aarch64.dmg")
    try build(installer, app: app, icon: tauri.appendingPathComponent("icons/icon.icns"), output: output, work: work)
    print("wrote \(output.path)")
} catch {
    FileHandle.standardError.write(Data("make-dmg: \(error)\n".utf8))
    exit(1)
}
