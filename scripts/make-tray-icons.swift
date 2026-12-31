#!/usr/bin/env swift
// Generates StackPort's monochrome menu-bar (template) icons.
//
//   swift scripts/make-tray-icons.swift src-tauri/icons/tray
//
// Writes six PNGs: running/partial/stopped, each at 18x18 (1x) and 36x36 (2x).
// A macOS template image carries shape in its alpha channel only: the system paints it
// black or white depending on the menu bar. So every state has to differ in SHAPE, not in
// colour — a filled disc, a half-filled disc and a hollow ring.
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

enum State: String, CaseIterable {
    case running, partial, stopped
}

/// Draws one state into an ARGB context of `size` x `size` points at `scale`.
func draw(_ state: State, size: CGFloat, scale: CGFloat) -> CGImage? {
    let pixels = Int(size * scale)
    guard let ctx = CGContext(
        data: nil,
        width: pixels,
        height: pixels,
        bitsPerComponent: 8,
        bytesPerRow: 0,
        space: CGColorSpaceCreateDeviceRGB(),
        bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else { return nil }
    ctx.scaleBy(x: scale, y: scale)
    ctx.setAllowsAntialiasing(true)
    ctx.setShouldAntialias(true)
    ctx.setFillColor(CGColor(red: 0, green: 0, blue: 0, alpha: 1))
    ctx.setStrokeColor(CGColor(red: 0, green: 0, blue: 0, alpha: 1))

    // A 2 pt margin keeps the glyph inside the menu bar's optical box.
    let inset: CGFloat = 2
    let line: CGFloat = 2
    let box = CGRect(x: inset, y: inset, width: size - 2 * inset, height: size - 2 * inset)
    let ring = box.insetBy(dx: line / 2, dy: line / 2)

    switch state {
    case .running:
        // Solid disc: everything is up.
        ctx.fillEllipse(in: box)
    case .partial:
        // Ring plus a filled left half: some services are up.
        ctx.setLineWidth(line)
        ctx.strokeEllipse(in: ring)
        ctx.saveGState()
        ctx.addRect(CGRect(x: box.minX, y: box.minY, width: box.width / 2, height: box.height))
        ctx.clip()
        ctx.fillEllipse(in: box)
        ctx.restoreGState()
    case .stopped:
        // Hollow ring: nothing is running.
        ctx.setLineWidth(line)
        ctx.strokeEllipse(in: ring)
    }
    return ctx.makeImage()
}

func write(_ image: CGImage, to url: URL) throws {
    guard let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        throw NSError(domain: "tray-icons", code: 1, userInfo: [NSLocalizedDescriptionKey: "cannot create \(url.path)"])
    }
    CGImageDestinationAddImage(dest, image, nil)
    guard CGImageDestinationFinalize(dest) else {
        throw NSError(domain: "tray-icons", code: 2, userInfo: [NSLocalizedDescriptionKey: "cannot write \(url.path)"])
    }
}

let outDir = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "src-tauri/icons/tray"
let dir = URL(fileURLWithPath: outDir, isDirectory: true)
try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)

for state in State.allCases {
    for (scale, suffix) in [(CGFloat(1), ""), (CGFloat(2), "@2x")] {
        guard let image = draw(state, size: 18, scale: scale) else {
            FileHandle.standardError.write("could not render \(state.rawValue)\n".data(using: .utf8)!)
            exit(1)
        }
        let url = dir.appendingPathComponent("\(state.rawValue)\(suffix).png")
        try write(image, to: url)
        print("wrote \(url.path) (\(image.width)x\(image.height))")
    }
}
