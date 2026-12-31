#!/usr/bin/env swift
// Draws StackPort's app icon: three slabs, one per layer of a request, on the midnight surface
// the app uses for the request route.
//
//   swift scripts/make-app-icon.swift
//   pnpm tauri icon docs/brand/app-icon-1024.png
//
// The hues are `--hue-dns`, `--hue-php`, `--hue-mysql` and `--night` of src/styles/tokens.css:
// change them there and here together.
import AppKit
import ImageIO
import SwiftUI
import UniformTypeIdentifiers

struct Failure: Error, CustomStringConvertible {
    let description: String
}

let side: CGFloat = 1024
let space = CGColorSpace(name: CGColorSpace.sRGB)!

func rgb(_ hex: UInt32, _ alpha: CGFloat = 1) -> CGColor {
    CGColor(
        srgbRed: CGFloat(hex >> 16 & 0xff) / 255,
        green: CGFloat(hex >> 8 & 0xff) / 255,
        blue: CGFloat(hex & 0xff) / 255,
        alpha: alpha
    )
}

/// One slab seen from above: the face is a hue, its two sides are the same hue in shade.
struct Slab {
    let faceLight: UInt32
    let face: UInt32
    let left: UInt32
    let right: UInt32
}

let slabs = [
    Slab(faceLight: 0x6cc4f7, face: 0x2f9fe3, left: 0x2283c2, right: 0x17639a),
    Slab(faceLight: 0xb492f5, face: 0x8c62de, left: 0x7349c0, right: 0x573299),
    Slab(faceLight: 0xf9b676, face: 0xe58a3c, left: 0xc76d24, right: 0x9c5116),
]

func polygon(_ points: [CGPoint]) -> CGPath {
    let path = CGMutablePath()
    path.addLines(between: points)
    path.closeSubpath()
    return path
}

func fill(_ path: CGPath, from: CGColor, to: CGColor, start: CGPoint, end: CGPoint, in ctx: CGContext) {
    ctx.saveGState()
    ctx.addPath(path)
    ctx.clip()
    let wash = CGGradient(colorsSpace: space, colors: [from, to] as CFArray, locations: [0, 1])!
    ctx.drawLinearGradient(wash, start: start, end: end, options: [.drawsBeforeStartLocation, .drawsAfterEndLocation])
    ctx.restoreGState()
}

func draw(_ slab: Slab, top: CGFloat, in ctx: CGContext) {
    let centre = side / 2
    let reach: CGFloat = 300
    let rise: CGFloat = 150
    let thickness: CGFloat = 66
    let back = CGPoint(x: centre, y: top)
    let west = CGPoint(x: centre - reach, y: top + rise)
    let front = CGPoint(x: centre, y: top + 2 * rise)
    let east = CGPoint(x: centre + reach, y: top + rise)
    func below(_ p: CGPoint) -> CGPoint { CGPoint(x: p.x, y: p.y + thickness) }

    let outline = polygon([back, east, below(east), below(front), below(west), west])
    ctx.saveGState()
    ctx.setShadow(offset: CGSize(width: 0, height: -26), blur: 44, color: rgb(0x0b0c1c, 0.55))
    ctx.addPath(outline)
    ctx.setFillColor(rgb(slab.left))
    ctx.fillPath()
    ctx.restoreGState()

    fill(polygon([west, front, below(front), below(west)]), from: rgb(slab.left), to: rgb(slab.left), start: west, end: front, in: ctx)
    fill(polygon([front, east, below(east), below(front)]), from: rgb(slab.right), to: rgb(slab.right), start: front, end: east, in: ctx)
    fill(polygon([back, east, front, west]), from: rgb(slab.faceLight), to: rgb(slab.face), start: back, end: front, in: ctx)
}

func render() throws -> CGImage {
    guard let ctx = CGContext(
        data: nil, width: Int(side), height: Int(side), bitsPerComponent: 8, bytesPerRow: 0,
        space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
    ) else { throw Failure(description: "could not create the drawing context") }
    // Points are counted from the top-left, as in a design tool.
    ctx.translateBy(x: 0, y: side)
    ctx.scaleBy(x: 1, y: -1)

    let bounds = CGRect(x: 0, y: 0, width: side, height: side)
    let shape = RoundedRectangle(cornerRadius: side * 0.2237, style: .continuous).path(in: bounds).cgPath
    ctx.addPath(shape)
    ctx.clip()
    fill(shape, from: rgb(0x3d416b), to: rgb(0x1f2136), start: .zero, end: CGPoint(x: 0, y: side), in: ctx)

    for (index, slab) in slabs.enumerated().reversed() {
        draw(slab, top: 150 + CGFloat(index) * 181, in: ctx)
    }
    guard let image = ctx.makeImage() else { throw Failure(description: "could not render the icon") }
    return image
}

func write(_ image: CGImage, to url: URL) throws {
    guard let dest = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        throw Failure(description: "cannot create \(url.path)")
    }
    CGImageDestinationAddImage(dest, image, nil)
    guard CGImageDestinationFinalize(dest) else { throw Failure(description: "cannot write \(url.path)") }
}

let repo = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
do {
    let output = repo.appendingPathComponent("docs/brand/app-icon-1024.png")
    try write(try render(), to: output)
    print("wrote \(output.path)")
} catch {
    FileHandle.standardError.write(Data("make-app-icon: \(error)\n".utf8))
    exit(1)
}
