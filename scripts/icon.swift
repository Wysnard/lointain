// Draws Lointain's app icon into an .iconset folder: Horizon — a ring with its lower half
// filled, the earth meeting the sky, in Air's near-black ink on Air's off-white paper.
// Usage: swift scripts/icon.swift <out.iconset>
import AppKit

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "Lointain.iconset"
try? FileManager.default.createDirectory(atPath: out, withIntermediateDirectories: true)

func hex(_ v: UInt32, _ a: CGFloat = 1) -> NSColor {
    NSColor(srgbRed: CGFloat((v >> 16) & 0xff) / 255, green: CGFloat((v >> 8) & 0xff) / 255, blue: CGFloat(v & 0xff) / 255, alpha: a)
}

func draw(_ px: Int) -> NSBitmapImageRep {
    let rep = NSBitmapImageRep(bitmapDataPlanes: nil, pixelsWide: px, pixelsHigh: px, bitsPerSample: 8, samplesPerPixel: 4,
                               hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0)!
    NSGraphicsContext.saveGraphicsState()
    NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)
    let s = CGFloat(px)
    let u = s / 1024

    // macOS icon grid: 824×824 tile centred at (100, 100), corner radius 185.
    let tile = NSRect(x: 100 * u, y: 100 * u, width: 824 * u, height: 824 * u)
    let r = 185 * u
    let shape = NSBezierPath(roundedRect: tile, xRadius: r, yRadius: r)

    // Soft drop shadow under the tile.
    NSGraphicsContext.saveGraphicsState()
    let shadow = NSShadow()
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.26)
    shadow.shadowBlurRadius = 24 * u
    shadow.shadowOffset = NSSize(width: 0, height: -16 * u)
    shadow.set()
    hex(0xF7F7F5).setFill()
    shape.fill()
    NSGraphicsContext.restoreGraphicsState()

    // Paper tile: Air's surface at the top, its frame colour at the bottom.
    let paper = NSGradient(colors: [hex(0xFFFFFF), hex(0xF7F7F5)], atLocations: [0, 1], colorSpace: .sRGB)!
    paper.draw(in: shape, angle: -90)

    // The ring. Its stroke keeps the brand mark's weight (1.5 on a 20.16 circle), but never goes
    // under one pixel, so the open upper half still reads at 16 px.
    let ink = hex(0x171717)
    let d = 480 * u
    let stroke = max(1, d * 1.5 / 20.16)
    let mark = NSRect(x: (s - d) / 2, y: (s - d) / 2, width: d, height: d)
    let ring = NSBezierPath(ovalIn: mark.insetBy(dx: stroke / 2, dy: stroke / 2))
    ring.lineWidth = stroke
    ink.setStroke()
    ring.stroke()

    // The lower half, filled up to the horizon. The horizon is the middle of the canvas, which is
    // a whole pixel at every size, so its edge stays sharp.
    NSGraphicsContext.saveGraphicsState()
    NSBezierPath(rect: NSRect(x: 0, y: 0, width: s, height: s / 2)).addClip()
    ink.setFill()
    NSBezierPath(ovalIn: mark).fill()
    NSGraphicsContext.restoreGraphicsState()

    // Hairline rim so the light tile keeps its edge on light Docks.
    let rim = NSBezierPath(roundedRect: tile.insetBy(dx: 1 * u, dy: 1 * u), xRadius: 184 * u, yRadius: 184 * u)
    hex(0x000000, 0.08).setStroke()
    rim.lineWidth = 2 * u
    rim.stroke()

    NSGraphicsContext.restoreGraphicsState()
    return rep
}

for (name, px) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128),
                   ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
    let data = draw(px).representation(using: .png, properties: [:])!
    try! data.write(to: URL(fileURLWithPath: "\(out)/icon_\(name).png"))
}
