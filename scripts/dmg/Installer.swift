import Foundation

struct Failure: Error, CustomStringConvertible {
    let description: String
}

/// What the installer window is made of. The single source is `bundle.macOS.dmg` in
/// src-tauri/tauri.conf.json; positions are icon centres, counted from the top-left of the content.
struct Installer {
    let name: String
    let version: String
    let background: URL
    let window: CGRect
    let app: CGPoint
    let applications: CGPoint

    init(config: URL) throws {
        let json = try JSONSerialization.jsonObject(with: Data(contentsOf: config)) as? [String: Any]
        let macOS = (json?["bundle"] as? [String: Any])?["macOS"] as? [String: Any]
        guard let name = json?["productName"] as? String, let version = json?["version"] as? String,
              let dmg = macOS?["dmg"] as? [String: Any], let picture = dmg["background"] as? String
        else { throw Failure(description: "productName, version or bundle.macOS.dmg is missing in \(config.path)") }
        func pair(_ key: String, _ a: String, _ b: String) throws -> (Double, Double) {
            guard let entry = dmg[key] as? [String: Double], let first = entry[a], let second = entry[b] else {
                throw Failure(description: "bundle.macOS.dmg.\(key) is missing in \(config.path)")
            }
            return (first, second)
        }
        let origin = try pair("windowPosition", "x", "y")
        let size = try pair("windowSize", "width", "height")
        let left = try pair("appPosition", "x", "y")
        let right = try pair("applicationFolderPosition", "x", "y")
        self.name = name
        self.version = version
        background = config.deletingLastPathComponent().appendingPathComponent(picture)
        window = CGRect(x: origin.0, y: origin.1, width: size.0, height: size.1)
        app = CGPoint(x: left.0, y: left.1)
        applications = CGPoint(x: right.0, y: right.1)
    }

    /// Written into the artwork. `background_was_drawn_for_the_configured_positions` in
    /// src-tauri/tests/dmg_layout.rs compares it with the configuration.
    var stamp: String {
        "window=\(Int(window.width))x\(Int(window.height)) app=\(Int(app.x)),\(Int(app.y)) "
            + "applications=\(Int(applications.x)),\(Int(applications.y))"
    }
}
