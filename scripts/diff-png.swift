import CoreGraphics
import Foundation
import ImageIO
import UniformTypeIdentifiers

// Fast native PNG pixel diff for scripts/compare-scenes.sh and scripts/scene-diff.py.
// Usage: diff-png <base.png> <now.png> [diff-out.png]
// Prints one JSON object: width, height, base_size, now_size, size_mismatch, changed_px, total_px, pct, max_delta, bbox.

struct ImageData {
    let width: Int
    let height: Int
    let bytes: [UInt8]
}

func loadRGBA(_ path: String) -> ImageData? {
    let url = URL(fileURLWithPath: path)
    guard let src = CGImageSourceCreateWithURL(url as CFURL, nil),
          let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else {
        return nil
    }
    let w = img.width
    let h = img.height
    var bytes = [UInt8](repeating: 0, count: w * h * 4)
    let cs = CGColorSpaceCreateDeviceRGB()
    let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    guard let ctx = CGContext(data: &bytes, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: info) else {
        return nil
    }
    ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
    return ImageData(width: w, height: h, bytes: bytes)
}

func saveRGBA(_ bytes: inout [UInt8], width: Int, height: Int, to path: String) -> Bool {
    let cs = CGColorSpaceCreateDeviceRGB()
    let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
    guard let ctx = CGContext(data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: cs, bitmapInfo: info),
          let img = ctx.makeImage() else {
        return false
    }
    let url = URL(fileURLWithPath: path)
    guard let dst = CGImageDestinationCreateWithURL(url as CFURL, UTType.png.identifier as CFString, 1, nil) else {
        return false
    }
    CGImageDestinationAddImage(dst, img, nil)
    return CGImageDestinationFinalize(dst)
}

let args = CommandLine.arguments
if args.count < 3 {
    fputs("usage: diff-png <base.png> <now.png> [diff-out.png]\n", stderr)
    exit(2)
}

guard let a = loadRGBA(args[1]), let b = loadRGBA(args[2]) else {
    fputs("diff-png: could not decode PNG\n", stderr)
    exit(2)
}

let outPath = args.count >= 4 ? args[3] : nil
let w = max(a.width, b.width)
let h = max(a.height, b.height)
let sizeMismatch = (a.width != b.width) || (a.height != b.height)

var diffBytes = outPath != nil ? [UInt8](repeating: 0, count: w * h * 4) : []
var changed = 0
var maxDelta = 0
var minX = w, minY = h, maxX = -1, maxY = -1

for y in 0..<h {
    for x in 0..<w {
        let inA = x < a.width && y < a.height
        let inB = x < b.width && y < b.height
        let ia = (y * a.width + x) * 4
        let ib = (y * b.width + x) * 4
        let ar = inA ? Int(a.bytes[ia]) : 0
        let ag = inA ? Int(a.bytes[ia + 1]) : 0
        let ab = inA ? Int(a.bytes[ia + 2]) : 0
        let aa = inA ? Int(a.bytes[ia + 3]) : 0
        let br = inB ? Int(b.bytes[ib]) : 0
        let bg = inB ? Int(b.bytes[ib + 1]) : 0
        let bb = inB ? Int(b.bytes[ib + 2]) : 0
        let ba = inB ? Int(b.bytes[ib + 3]) : 0

        let dr = abs(ar - br)
        let dg = abs(ag - bg)
        let db = abs(ab - bb)
        let da = abs(aa - ba)
        let d = max(max(dr, dg), max(db, da))

        if d > 0 || inA != inB {
            changed += 1
            if d > maxDelta { maxDelta = d }
            if x < minX { minX = x }
            if y < minY { minY = y }
            if x > maxX { maxX = x }
            if y > maxY { maxY = y }
            if outPath != nil {
                let io = (y * w + x) * 4
                let boost = min(255, 110 + d)
                diffBytes[io] = 255
                diffBytes[io + 1] = UInt8(max(20, 140 - d / 2))
                diffBytes[io + 2] = UInt8(min(255, boost / 2))
                diffBytes[io + 3] = 255
            }
        } else if outPath != nil {
            let io = (y * w + x) * 4
            let lum = (br * 77 + bg * 150 + bb * 29) >> 8
            let dim = UInt8(lum / 4)
            diffBytes[io] = dim
            diffBytes[io + 1] = dim
            diffBytes[io + 2] = dim
            diffBytes[io + 3] = 255
        }
    }
}

if let outPath = outPath, changed > 0 {
    // Draw a 1px cyan outline padded 2px around the changed region so tiny diffs pop visually.
    let x0 = max(0, minX - 2)
    let y0 = max(0, minY - 2)
    let x1 = min(w - 1, maxX + 2)
    let y1 = min(h - 1, maxY + 2)
    func putCyan(_ x: Int, _ y: Int) {
        let io = (y * w + x) * 4
        diffBytes[io] = 0
        diffBytes[io + 1] = 230
        diffBytes[io + 2] = 255
        diffBytes[io + 3] = 255
    }
    for x in x0...x1 {
        putCyan(x, y0)
        putCyan(x, y1)
    }
    for y in y0...y1 {
        putCyan(x0, y)
        putCyan(x1, y)
    }
    let dir = URL(fileURLWithPath: outPath).deletingLastPathComponent()
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    _ = saveRGBA(&diffBytes, width: w, height: h, to: outPath)
}

let total = w * h
let pct = total > 0 ? (Double(changed) * 100.0 / Double(total)) : 0.0
let bboxStr = changed > 0 ? "[\(minX), \(minY), \(maxX - minX + 1), \(maxY - minY + 1)]" : "null"
print("{\"width\": \(w), \"height\": \(h), \"base_size\": [\(a.width), \(a.height)], \"now_size\": [\(b.width), \(b.height)], \"size_mismatch\": \(sizeMismatch), \"changed_px\": \(changed), \"total_px\": \(total), \"pct\": \(String(format: "%.4f", pct)), \"max_delta\": \(maxDelta), \"bbox\": \(bboxStr)}")
