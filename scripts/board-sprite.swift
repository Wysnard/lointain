// Builds a single overview sprite sheet PNG from all board scene PNGs using CoreGraphics.
// Usage: board-sprite <out.png> <cols> <cell_w> <cell_h> <img0.png> [img1.png ...]
import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

let args = CommandLine.arguments
guard args.count >= 6,
      let cols = Int(args[2]), cols > 0,
      let cellW = Int(args[3]), cellW > 0,
      let cellH = Int(args[4]), cellH > 0
else {
    fputs("usage: board-sprite <out.png> <cols> <cell_w> <cell_h> <img0.png> ...\n", stderr)
    exit(2)
}

let outPath = args[1]
let files = Array(args[5...])
let rows = (files.count + cols - 1) / cols
let totalW = cols * cellW
let totalH = rows * cellH

let colorSpace = CGColorSpaceCreateDeviceRGB()
guard let ctx = CGContext(
    data: nil,
    width: totalW,
    height: totalH,
    bitsPerComponent: 8,
    bytesPerRow: totalW * 4,
    space: colorSpace,
    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
) else {
    fputs("board-sprite: failed to create CGContext\n", stderr)
    exit(1)
}

ctx.interpolationQuality = .high
ctx.setFillColor(red: 1, green: 1, blue: 1, alpha: 1)
ctx.fill(CGRect(x: 0, y: 0, width: totalW, height: totalH))

// Decode images in parallel onto an array, then composite onto the single CGContext.
var decoded = [CGImage?](repeating: nil, count: files.count)
let lock = NSLock()
DispatchQueue.concurrentPerform(iterations: files.count) { idx in
    let url = URL(fileURLWithPath: files[idx]) as CFURL
    let opts: [CFString: Any] = [
        kCGImageSourceCreateThumbnailFromImageAlways: true,
        kCGImageSourceThumbnailMaxPixelSize: max(cellW, cellH),
        kCGImageSourceCreateThumbnailWithTransform: true,
    ]
    if let src = CGImageSourceCreateWithURL(url, nil),
       let thumb = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) {
        lock.lock()
        decoded[idx] = thumb
        lock.unlock()
    }
}

for idx in 0..<files.count {
    guard let img = decoded[idx] else {
        fputs("board-sprite: could not read \(files[idx])\n", stderr)
        exit(1)
    }
    let col = idx % cols
    let row = idx / cols
    // CoreGraphics origin is bottom-left; row 0 belongs at the top of the sprite sheet.
    let x = col * cellW
    let y = (rows - 1 - row) * cellH
    ctx.draw(img, in: CGRect(x: x, y: y, width: cellW, height: cellH))
}

guard let sheet = ctx.makeImage(),
      let dest = CGImageDestinationCreateWithURL(
        URL(fileURLWithPath: outPath) as CFURL,
        UTType.png.identifier as CFString,
        1,
        nil
      )
else {
    fputs("board-sprite: failed to create output image\n", stderr)
    exit(1)
}
CGImageDestinationAddImage(dest, sheet, nil)
if !CGImageDestinationFinalize(dest) {
    fputs("board-sprite: failed to write \(outPath)\n", stderr)
    exit(1)
}
