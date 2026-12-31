// The window layout as Finder stores it: an alias to the background picture inside a `.DS_Store`.
import AppKit

// MARK: - Big-endian bytes

extension Data {
    mutating func put<T: FixedWidthInteger>(_ value: T) {
        Swift.withUnsafeBytes(of: value.bigEndian) { append(contentsOf: $0) }
    }

    /// A Pascal string in a field of fixed width.
    mutating func putPascal(_ text: String, field: Int) {
        let bytes = Array(text.utf8.prefix(field - 1))
        append(UInt8(bytes.count))
        append(contentsOf: bytes)
        append(Data(count: field - 1 - bytes.count))
    }

    func padded(to size: Int) -> Data { self + Data(count: size - count) }
}

// MARK: - Alias record

/// The classic alias (version 2) Finder reads the background picture through. It names the file
/// by volume, by id and by path, and nothing about the machine it was built on.
func alias(volume: String, created: Date, folder: (name: String, id: UInt32), file: (name: String, id: UInt32, created: Date)) -> Data {
    // Classic Mac time: seconds since 1904 on the local clock, not in UTC. The volume is recognised
    // by it. If it is wrong, Finder settles for any mounted disk of the same name, for example an
    // older installer nobody ejected, and shows that one's background.
    func classic(_ date: Date) -> UInt32 {
        let local = Int(date.timeIntervalSince1970) + TimeZone.current.secondsFromGMT(for: date)
        return UInt32(truncatingIfNeeded: local + 2_082_844_800)
    }

    var body = Data()
    body.put(UInt16(2)) // version
    body.put(UInt16(0)) // a file
    body.putPascal(volume, field: 28)
    body.put(classic(created))
    body.append(contentsOf: Array("H+".utf8))
    body.put(UInt16(5)) // ejectable
    body.put(folder.id)
    body.putPascal(file.name, field: 64)
    body.put(file.id)
    body.put(classic(file.created))
    body.append(Data(count: 8)) // creator and type
    body.put(Int16(-1))
    body.put(Int16(-1))
    body.append(Data(count: 16)) // volume attributes, file system id, reserved

    func tag(_ id: Int16, _ data: Data) {
        body.put(id)
        body.put(UInt16(data.count))
        body.append(data)
        if data.count % 2 == 1 { body.append(0) }
    }
    func unicode(_ text: String) -> Data {
        var data = Data()
        data.put(UInt16(text.utf16.count))
        text.utf16.forEach { data.put($0) }
        return data
    }
    tag(0, Data(folder.name.utf8))
    tag(2, Data("\(volume):\(folder.name):\(file.name)".utf8))
    tag(14, unicode(file.name))
    tag(15, unicode(volume))
    tag(18, Data("/\(folder.name)/\(file.name)".utf8))
    tag(19, Data("/Volumes/\(volume)".utf8))
    body.put(Int16(-1))
    body.put(UInt16(0))

    var record = Data(count: 4) // application info
    record.put(UInt16(body.count + 6))
    return record + body
}

/// The file macOS finds through an alias record, or nil.
func target(of alias: Data) -> String? {
    guard let bookmark = CFURLCreateBookmarkDataFromAliasRecord(nil, alias as CFData)?.takeRetainedValue() else { return nil }
    var stale = false
    let url = try? URL(resolvingBookmarkData: bookmark as Data, options: [.withoutUI, .withoutMounting], bookmarkDataIsStale: &stale)
    return url?.resolvingSymlinksInPath().path
}

// MARK: - .DS_Store

struct Record {
    let name: String
    let code: String
    let type: String
    let value: Data

    static func blob(_ name: String, _ code: String, _ data: Data) -> Record {
        var value = Data()
        value.put(UInt32(data.count))
        return Record(name: name, code: code, type: "blob", value: value + data)
    }

    static func position(_ name: String, _ point: CGPoint) -> Record {
        var data = Data()
        data.put(UInt32(point.x))
        data.put(UInt32(point.y))
        data.append(contentsOf: [0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0, 0])
        return blob(name, "Iloc", data)
    }

    var bytes: Data {
        var data = Data()
        data.put(UInt32(name.utf16.count))
        name.utf16.forEach { data.put($0) }
        data.append(contentsOf: Array((code + type).utf8))
        return data + value
    }
}

/// A `.DS_Store` with a single leaf. Offsets count from byte 4 of the file; a block's size is a
/// power of two kept in the low five bits of its address.
func dsStore(_ records: [Record]) throws -> Data {
    let page = 0x1000
    let sorted = records.sorted { ($0.name.lowercased(), $0.code) < ($1.name.lowercased(), $1.code) }
    var leaf = Data()
    leaf.put(UInt32(0))
    leaf.put(UInt32(sorted.count))
    sorted.forEach { leaf.append($0.bytes) }
    guard leaf.count <= page else { throw Failure(description: "the window layout needs \(leaf.count) bytes, one page has \(page)") }

    var tree = Data()
    for value in [2, 0, sorted.count, 1, page] { tree.put(UInt32(value)) }

    var allocator = Data()
    allocator.put(UInt32(3))
    allocator.put(UInt32(0))
    // allocator: 0x800 (2^11), tree header: 0x20 (2^5), leaf: 0x1000 (2^12)
    for address in [0x80b, 0x25, 0x100c] { allocator.put(UInt32(address)) }
    allocator.append(Data(count: 4 * 253))
    allocator.put(UInt32(1))
    allocator.append(4)
    allocator.append(contentsOf: Array("DSDB".utf8))
    allocator.put(UInt32(1))
    for width in 0 ..< 32 {
        let free = (6 ... 10).contains(width) || (13 ... 30).contains(width)
        allocator.put(UInt32(free ? 1 : 0))
        if free { allocator.put(UInt32(1) << UInt32(width)) }
    }

    var head = Data()
    head.put(UInt32(1))
    head.append(contentsOf: Array("Bud1".utf8))
    for value in [0x800, 0x800, 0x800] { head.put(UInt32(value)) }
    var file = head.padded(to: 4 + 0x20) + tree
    file = file.padded(to: 4 + 0x800) + allocator
    file = file.padded(to: 4 + 0x1000) + leaf
    return file.padded(to: 4 + 0x1000 + page)
}

func layout(of installer: Installer, picture: Data) throws -> Data {
    func plist(_ value: [String: Any]) throws -> Data {
        try PropertyListSerialization.data(fromPropertyList: value, format: .binary, options: 0)
    }
    // Finder counts a window's origin from the bottom of the screen.
    let screen = NSScreen.main?.frame.height ?? 900
    let frame = installer.window
    let bottom = Int(screen - frame.minY - frame.height)
    let window = try plist([
        "WindowBounds": "{{\(Int(frame.minX)), \(bottom)}, {\(Int(frame.width)), \(Int(frame.height))}}",
        "ShowSidebar": false, "ContainerShowSidebar": false, "ShowToolbar": false,
        "ShowStatusBar": false, "ShowTabView": false, "ShowPathbar": false,
    ])
    let icons = try plist([
        "viewOptionsVersion": 1, "arrangeBy": "none", "iconSize": 128.0, "textSize": 13.0,
        "gridSpacing": 100.0, "gridOffsetX": 0.0, "gridOffsetY": 0.0,
        "labelOnBottom": true, "showIconPreview": true, "showItemInfo": false,
        "backgroundType": 2, "backgroundImageAlias": picture,
        "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0, "backgroundColorBlue": 1.0,
    ])
    var version = Data()
    version.put(UInt32(1))
    // Whoever shows hidden files finds them below the window instead of on the artwork.
    let hidden = [".background", ".DS_Store", ".VolumeIcon.icns"].enumerated().map { index, name in
        Record.position(name, CGPoint(x: 130 + 200 * CGFloat(index), y: frame.height + 200))
    }
    return try dsStore(hidden + [
        .blob(".", "bwsp", window), .blob(".", "icvp", icons),
        Record(name: ".", code: "vSrn", type: "long", value: version),
        .position("\(installer.name).app", installer.app), .position("Applications", installer.applications),
    ])
}
