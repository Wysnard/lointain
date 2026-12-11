// Draws Lointain's app icon into an .iconset folder: Beacon — an off-white horizon command
// bar with an inset cursor, a quiet horizon echo below, and a single distant coral-ember
// beacon on deep obsidian. Usage: swift scripts/icon.swift <out.iconset>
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
    shadow.shadowColor = NSColor.black.withAlphaComponent(0.34)
    shadow.shadowBlurRadius = 24 * u
    shadow.shadowOffset = NSSize(width: 0, height: -16 * u)
    shadow.set()
    hex(0x0D0D10).setFill()
    shape.fill()
    NSGraphicsContext.restoreGraphicsState()

    // Deep obsidian tile fill.
    NSGraphicsContext.saveGraphicsState()
    shape.addClip()
    let bg = NSGradient(colors: [hex(0x16161B), hex(0x0D0D10)], atLocations: [0, 1], colorSpace: .sRGB)!
    bg.draw(in: tile, angle: -90)

    // Single distant coral-ember beacon (upper right).
    let beaconR = 46 * u
    let beaconRect = NSRect(x: 682 * u - beaconR, y: 660 * u - beaconR, width: beaconR * 2, height: beaconR * 2)
    hex(0xF06449).setFill()
    NSBezierPath(ovalIn: beaconRect).fill()

    // Horizon command bar.
    let barRect = NSRect(x: 212 * u, y: 438 * u, width: 600 * u, height: 100 * u)
    hex(0xF4F4F1).setFill()
    NSBezierPath(roundedRect: barRect, xRadius: 50 * u, yRadius: 50 * u).fill()

    // Inset obsidian cursor.
    let cursorRect = NSRect(x: 266 * u, y: 462 * u, width: 22 * u, height: 52 * u)
    hex(0x111115).setFill()
    NSBezierPath(roundedRect: cursorRect, xRadius: 11 * u, yRadius: 11 * u).fill()

    // Quiet horizon echo below the bar.
    let echoRect = NSRect(x: 286 * u, y: 362 * u, width: 452 * u, height: 24 * u)
    hex(0x54545E).setFill()
    NSBezierPath(roundedRect: echoRect, xRadius: 12 * u, yRadius: 12 * u).fill()
    NSGraphicsContext.restoreGraphicsState()

    // Hairline rim so the dark tile reads cleanly on dark Docks.
    let rim = NSBezierPath(roundedRect: tile.insetBy(dx: 1 * u, dy: 1 * u), xRadius: 184 * u, yRadius: 184 * u)
    hex(0xFFFFFF, 0.12).setStroke()
    rim.lineWidth = max(1, 2 * u)
    rim.stroke()

    NSGraphicsContext.restoreGraphicsState()
    return rep
}

for (name, px) in [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("128x128", 128),
                   ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512), ("512x512", 512), ("512x512@2x", 1024)] {
    let data = draw(px).representation(using: .png, properties: [:])!
    try! data.write(to: URL(fileURLWithPath: "\(out)/icon_\(name).png"))
}
