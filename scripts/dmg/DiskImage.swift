// Everything `hdiutil` does. Volumes are mounted in a private folder and out of sight.
import Foundation

private let files = FileManager.default

private func run(_ tool: String, _ arguments: String...) throws {
    let process = Process()
    let output = Pipe()
    process.executableURL = URL(fileURLWithPath: tool)
    process.arguments = arguments
    process.standardOutput = output
    process.standardError = output
    try process.run()
    let text = String(decoding: output.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
    process.waitUntilExit()
    guard process.terminationStatus == 0 else {
        throw Failure(description: "\(tool) \(arguments.first ?? "") failed: \(text)")
    }
}

/// Mounts out of sight and never leaves the volume behind, whatever `body` does.
private func mounted(_ image: URL, at point: URL, _ body: () throws -> Void) throws {
    try files.createDirectory(at: point, withIntermediateDirectories: true)
    try run("/usr/bin/hdiutil", "attach", image.path, "-nobrowse", "-noautoopen", "-mountpoint", point.path)
    do { try body() } catch {
        try? run("/usr/bin/hdiutil", "detach", point.path, "-force")
        throw error
    }
    try run("/usr/bin/hdiutil", "detach", point.path)
}

func build(_ installer: Installer, app: URL, icon: URL, output: URL, work: URL) throws {
    let stage = work.appendingPathComponent("stage")
    let pictures = stage.appendingPathComponent(".background")
    try files.createDirectory(at: pictures, withIntermediateDirectories: true)
    try run("/usr/bin/ditto", app.path, stage.appendingPathComponent("\(installer.name).app").path)
    try files.createSymbolicLink(atPath: stage.appendingPathComponent("Applications").path, withDestinationPath: "/Applications")
    try files.copyItem(at: installer.background, to: pictures.appendingPathComponent("background.png"))
    try files.copyItem(at: icon, to: stage.appendingPathComponent(".VolumeIcon.icns"))
    // Keeps the room: the real layout needs the picture's id, which exists only on the volume.
    try Data(count: 0x2004).write(to: stage.appendingPathComponent(".DS_Store"))

    let draft = work.appendingPathComponent("draft.dmg")
    let volume = work.appendingPathComponent("volume")
    try run("/usr/bin/hdiutil", "create", "-srcfolder", stage.path, "-volname", installer.name, "-fs", "HFS+", "-format", "UDRW", draft.path)
    var written = Data()
    var background = Data()
    try mounted(draft, at: volume) {
        let folder = volume.appendingPathComponent(".background")
        func facts(_ url: URL) throws -> (id: UInt32, created: Date) {
            let found = try files.attributesOfItem(atPath: url.path)
            guard let id = found[.systemFileNumber] as? UInt64, let created = found[.creationDate] as? Date else {
                throw Failure(description: "cannot read \(url.path)")
            }
            return (UInt32(id), created)
        }
        let picture = try facts(folder.appendingPathComponent("background.png"))
        background = try alias(
            volume: installer.name, created: facts(volume).created,
            folder: (".background", facts(folder).id), file: ("background.png", picture.id, picture.created)
        )
        written = try layout(of: installer, picture: background)
        try written.write(to: volume.appendingPathComponent(".DS_Store"))
        // "Has a custom icon": the same flag `SetFile -a C` sets.
        var info = [UInt8](repeating: 0, count: 32)
        info[8] = 0x04
        guard setxattr(volume.path, "com.apple.FinderInfo", info, info.count, 0, 0) == 0 else {
            throw Failure(description: "cannot give the volume its icon")
        }
        try? files.removeItem(at: volume.appendingPathComponent(".fseventsd"))
    }

    try files.createDirectory(at: output.deletingLastPathComponent(), withIntermediateDirectories: true)
    let packed = work.appendingPathComponent("packed.dmg")
    try run("/usr/bin/hdiutil", "convert", draft.path, "-format", "UDZO", "-imagekey", "zlib-level=9", "-o", packed.path)
    try mounted(packed, at: volume) {
        guard try Data(contentsOf: volume.appendingPathComponent(".DS_Store")) == written,
              files.contentsEqual(atPath: volume.appendingPathComponent(".background/background.png").path, andPath: installer.background.path),
              files.isExecutableFile(atPath: volume.appendingPathComponent("\(installer.name).app/Contents/MacOS").path)
        else { throw Failure(description: "the packed image is not what was put into it") }
        let found = target(of: background)
        guard found == volume.appendingPathComponent(".background/background.png").resolvingSymlinksInPath().path else {
            throw Failure(description: "the window would take its background from \(found ?? "nowhere")")
        }
    }
    if files.fileExists(atPath: output.path) { try files.removeItem(at: output) }
    try files.moveItem(at: packed, to: output)
}
