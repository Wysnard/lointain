// Draws Lointain's app icon into an .iconset folder: a dusk sky over a far horizon, the sun
// half set, in the Dusk theme's colours. Usage: swift scripts/icon.swift <out.iconset>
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
    // macOS icon grid: the tile is 824 of 1024, centred, with a continuous-corner radius.
    let inset = s * 100 / 1024
    let tile = NSRect(x: inset, y: inset, width: s - 2 * inset, height: s - 2 * inset)
    let r = tile.width * 0.225
    let shape = NSBezierPath(roundedRect: tile, xRadius: r, yRadius: r)

    // Soft drop shadow under the tile.
    NSGraphicsContext.saveGraphicsState()
    let shadow = NSShadow()
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.35)
    shadow.shadowBlurRadius = s * 0.025
    shadow.shadowOffset = NSSize(width: 0, height: -s * 0.012)
    shadow.set()
    hex(0x17151C).setFill()
    shape.fill()
    NSGraphicsContext.restoreGraphicsState()

    NSGraphicsContext.saveGraphicsState()
    shape.addClip()
    // Sky: violet charcoal at the top warming to amber at the horizon.
    let sky = NSGradient(colors: [hex(0x17151C), hex(0x3A2E4F), hex(0xA85F5A), hex(0xF2A65A)], atLocations: [0, 0.42, 0.78, 1], colorSpace: .sRGB)!
    let horizon = tile.minY + tile.height * 0.36
    sky.draw(in: NSRect(x: tile.minX, y: horizon, width: tile.width, height: tile.maxY - horizon), angle: -90)
    // The sun, half below the horizon.
    let sun = tile.width * 0.30
    let sunRect = NSRect(x: tile.midX - sun / 2, y: horizon - sun / 2, width: sun, height: sun)
    NSGraphicsContext.saveGraphicsState()
    NSBezierPath(rect: NSRect(x: tile.minX, y: horizon, width: tile.width, height: tile.height)).addClip()
    let glow = NSGradient(colors: [hex(0xFFE2B0), hex(0xF2A65A)])!
    glow.draw(in: NSBezierPath(ovalIn: sunRect), relativeCenterPosition: NSPoint(x: 0, y: 0.3))
    NSGraphicsContext.restoreGraphicsState()
    // Far ground: two bands of hills fading into the distance.
    let ground = NSGradient(colors: [hex(0x2A2236), hex(0x17151C)])!
    ground.draw(in: NSRect(x: tile.minX, y: tile.minY, width: tile.width, height: horizon - tile.minY), angle: -90)
    let hills = NSBezierPath()
    hills.move(to: NSPoint(x: tile.minX, y: horizon - tile.height * 0.05))
    hills.curve(to: NSPoint(x: tile.maxX, y: horizon - tile.height * 0.11),
                controlPoint1: NSPoint(x: tile.minX + tile.width * 0.35, y: horizon + tile.height * 0.02),
                controlPoint2: NSPoint(x: tile.minX + tile.width * 0.6, y: horizon - tile.height * 0.18))
    hills.line(to: NSPoint(x: tile.maxX, y: tile.minY))
    hills.line(to: NSPoint(x: tile.minX, y: tile.minY))
    hills.close()
    hex(0x221C2C).setFill()
    hills.fill()
    // The horizon line, a thin bright edge.
    hex(0xFFD9A0, 0.85).setFill()
    NSRect(x: tile.minX, y: horizon - s * 0.003, width: tile.width, height: max(1, s * 0.006)).fill()
    NSGraphicsContext.restoreGraphicsState()

    // A hairline rim so the tile reads on dark Docks.
    NSColor.white.withAlphaComponent(0.10).setStroke()
    shape.lineWidth = max(1, s * 0.004)
    shape.stroke()
    NSGraphicsContext.restoreGraphicsState()
    return rep
}

for (name, px) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128),
                   ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
    let data = draw(px).representation(using: .png, properties: [:])!
    try! data.write(to: URL(fileURLWithPath: "\(out)/icon_\(name).png"))
}
