// Draws what lies under the icons of the installer window: the dashboard's request route, with
// the app at one end and the folder it is dragged to at the other.
//
// The PNG is 2x and tagged 144 dpi: Finder sizes a background by its DPI, and an untagged 2x
// image is drawn at double size.
import AppKit
import ImageIO
import UniformTypeIdentifiers

func rgb(_ hex: UInt32) -> CGColor {
    CGColor(
        srgbRed: CGFloat(hex >> 16 & 0xff) / 255,
        green: CGFloat(hex >> 8 & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255,
        alpha: 1
    )
}

/// The palette of the dashboard's request route (`--night*` and the hues in src/styles/tokens.css).
enum Night {
    static let top = rgb(0x31345a)
    static let bottom = rgb(0x212338)
    static let plate = rgb(0x3d4169)
    static let edge = rgb(0x545986)
    static let text = rgb(0xf4f4fa)
    static let muted = rgb(0xb9bcd6)
    static let route: [CGColor] = [rgb(0x2f9fe3), rgb(0x8c62de), rgb(0xe58a3c)]
    /// Finder writes an icon's name in black or in white and never asks what lies under it. This
    /// tone carries both at about 4.5:1.
    static let tag = rgb(0x6673b8)
}

/// What surrounds one icon, measured from the icon's centre. Finder centres the name 83 points
/// below it.
enum Plate {
    static let halfWidth: CGFloat = 98
    static let above: CGFloat = 82
    static let below: CGFloat = 112
    static let tag = CGRect(x: -58, y: 69, width: 116, height: 28)
}

func gradient(_ colors: [CGColor], at stops: [CGFloat]? = nil) throws -> CGGradient {
    guard let made = CGGradient(colorsSpace: CGColorSpace(name: CGColorSpace.sRGB), colors: colors as CFArray, locations: stops)
    else { throw Failure(description: "could not create a gradient") }
    return made
}

/// One line of text, its left edge at `x` and its baseline `baseline` points from the top.
func drawLine(_ text: String, font: NSFont, color: CGColor, x: CGFloat, baseline: CGFloat, in ctx: CGContext) {
    let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: NSColor(cgColor: color) ?? .white]
    ctx.saveGState()
    ctx.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
    ctx.textPosition = CGPoint(x: x, y: baseline)
    CTLineDraw(CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes)), ctx)
    ctx.restoreGState()
}

func drawPlate(at centre: CGPoint, in ctx: CGContext) {
    let frame = CGRect(
        x: centre.x - Plate.halfWidth, y: centre.y - Plate.above,
        width: 2 * Plate.halfWidth, height: Plate.above + Plate.below
    )
    ctx.addPath(CGPath(roundedRect: frame, cornerWidth: 24, cornerHeight: 24, transform: nil))
    ctx.setFillColor(Night.plate)
    ctx.fillPath()
    ctx.addPath(CGPath(roundedRect: frame.insetBy(dx: 0.5, dy: 0.5), cornerWidth: 23.5, cornerHeight: 23.5, transform: nil))
    ctx.setStrokeColor(Night.edge)
    ctx.setLineWidth(1)
    ctx.strokePath()
    let tag = Plate.tag.offsetBy(dx: centre.x, dy: centre.y)
    ctx.addPath(CGPath(roundedRect: tag, cornerWidth: 9, cornerHeight: 9, transform: nil))
    ctx.setFillColor(Night.tag)
    ctx.fillPath()
}

/// The way from one plate to the other: the line of the request route, ending in an arrow.
func drawRoute(layout: Installer, in ctx: CGContext) throws {
    let gap: CGFloat = 14
    let start = CGPoint(x: layout.app.x + Plate.halfWidth + gap, y: layout.app.y)
    let end = CGPoint(x: layout.applications.x - Plate.halfWidth - gap, y: layout.applications.y)
    let path = CGMutablePath()
    path.move(to: start)
    path.addLine(to: end)
    path.move(to: CGPoint(x: end.x - 12, y: end.y - 12))
    path.addLine(to: end)
    path.addLine(to: CGPoint(x: end.x - 12, y: end.y + 12))
    ctx.saveGState()
    ctx.setLineWidth(5)
    ctx.setLineCap(.round)
    ctx.setLineJoin(.round)
    ctx.addPath(path)
    ctx.replacePathWithStrokedPath()
    ctx.clip()
    ctx.drawLinearGradient(try gradient(Night.route, at: [0, 0.45, 0.88]), start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    ctx.restoreGState()
}

private func render(_ layout: Installer, scale: CGFloat) throws -> CGImage {
    guard let space = CGColorSpace(name: CGColorSpace.sRGB),
          let ctx = CGContext(
              data: nil,
              width: Int(layout.window.width * scale),
              height: Int(layout.window.height * scale),
              bitsPerComponent: 8,
              bytesPerRow: 0,
              space: space,
              bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue
          )
    else { throw Failure(description: "could not create the drawing context") }
    // Points from the top-left from here on, like Finder.
    ctx.translateBy(x: 0, y: layout.window.height * scale)
    ctx.scaleBy(x: scale, y: -scale)
    ctx.drawLinearGradient(try gradient([Night.top, Night.bottom]), start: .zero, end: CGPoint(x: 0, y: layout.window.height), options: [])

    let left = layout.app.x - Plate.halfWidth
    drawLine("StackPort’u Applications klasörüne sürükle", font: .systemFont(ofSize: 22, weight: .bold), color: Night.text, x: left, baseline: 60, in: ctx)
    drawLine("Kopyalama bitince oradan aç; kurulum sihirbazı gerisini halleder.", font: .systemFont(ofSize: 14, weight: .regular), color: Night.muted, x: left, baseline: 85, in: ctx)
    drawPlate(at: layout.app, in: ctx)
    drawPlate(at: layout.applications, in: ctx)
    try drawRoute(layout: layout, in: ctx)

    guard let image = ctx.makeImage() else { throw Failure(description: "could not render the background") }
    return image
}

private func write(_ image: CGImage, scale: CGFloat, stamp: String, to url: URL) throws {
    guard let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        throw Failure(description: "cannot create \(url.path)")
    }
    let properties: [CFString: Any] = [
        kCGImagePropertyDPIWidth: 72 * scale,
        kCGImagePropertyDPIHeight: 72 * scale,
        kCGImagePropertyPNGDictionary: [kCGImagePropertyPNGDescription: stamp],
    ]
    CGImageDestinationAddImage(dest, image, properties as CFDictionary)
    guard CGImageDestinationFinalize(dest) else { throw Failure(description: "cannot write \(url.path)") }
}

func drawBackground(for installer: Installer) throws {
    let scale: CGFloat = 2
    try write(render(installer, scale: scale), scale: scale, stamp: installer.stamp, to: installer.background)
}
