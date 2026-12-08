// Tiles PNGs into one labelled contact sheet.
// Usage: swift scripts/contact.swift OUT.png COLUMNS a.png b.png ...
import AppKit
let a = CommandLine.arguments
guard a.count > 3, let cols = Int(a[2]) else { print("usage: contact.swift OUT COLS files..."); exit(2) }
let files = Array(a[3...])
let cellW: CGFloat = 880, cellH: CGFloat = 600, label: CGFloat = 34, pad: CGFloat = 16
let rows = Int(ceil(Double(files.count) / Double(cols)))
let W = CGFloat(cols) * (cellW + pad) + pad, H = CGFloat(rows) * (cellH + label + pad) + pad
let img = NSImage(size: NSSize(width: W, height: H))
img.lockFocus()
NSColor(white: 0.93, alpha: 1).setFill(); NSRect(x: 0, y: 0, width: W, height: H).fill()
for (i, f) in files.enumerated() {
  guard let im = NSImage(contentsOfFile: f) else { continue }
  let c = i % cols, r = i / cols
  let x = pad + CGFloat(c) * (cellW + pad)
  let top = H - pad - CGFloat(r) * (cellH + label + pad)
  let s = min(cellW / im.size.width, cellH / im.size.height)
  let w = im.size.width * s, h = im.size.height * s
  im.draw(in: NSRect(x: x + (cellW - w) / 2, y: top - label - h, width: w, height: h))
  let name = (f as NSString).lastPathComponent
  (name as NSString).draw(at: NSPoint(x: x, y: top - label + 8), withAttributes: [.font: NSFont.systemFont(ofSize: 18, weight: .semibold), .foregroundColor: NSColor(white: 0.15, alpha: 1)])
}
img.unlockFocus()
let rep = NSBitmapImageRep(data: img.tiffRepresentation!)!
try! rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: a[1]))
