#!/usr/bin/env bash
# The welcome's preview of a task, `crates/app/assets/welcome/Agent.jpg`: the sidebar of the
# `welcome-agent-preview` scene over the page of the other previews (`Active.jpg`), so it sits in
# the same world as they do. Run it after the sidebar or a task's row changes.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build -q -p lointain --features tooling
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
target/debug/lointain --scene welcome-agent-preview --snap "$tmp/side.png" --size 1250x1000 --scale 1.2 --settle >/dev/null
cat > "$tmp/compose.swift" <<'SWIFT'
import AppKit
// compose BASE SIDE OUT WIDTH: BASE, with SIDE's left WIDTH pixels over it.
let a = CommandLine.arguments
func image(_ p: String) -> CGImage { NSImage(contentsOfFile: p)!.cgImage(forProposedRect: nil, context: nil, hints: nil)! }
let base = image(a[1]), side = image(a[2]), width = Int(a[4])!
let ctx = CGContext(data: nil, width: base.width, height: base.height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
ctx.draw(base, in: CGRect(x: 0, y: 0, width: base.width, height: base.height))
ctx.draw(side.cropping(to: CGRect(x: 0, y: 0, width: width, height: side.height))!, in: CGRect(x: 0, y: base.height - side.height, width: width, height: side.height))
let rep = NSBitmapImageRep(cgImage: ctx.makeImage()!)
try! rep.representation(using: .jpeg, properties: [.compressionFactor: 0.9])!.write(to: URL(fileURLWithPath: a[3]))
SWIFT
swiftc -O "$tmp/compose.swift" -o "$tmp/compose"
"$tmp/compose" crates/app/assets/welcome/Active.jpg "$tmp/side.png" crates/app/assets/welcome/Agent.jpg 296
echo "wrote crates/app/assets/welcome/Agent.jpg"
