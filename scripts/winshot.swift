// Prints the CGWindowID of the largest on-screen window owned by a process named like argv[1].
import CoreGraphics
import Foundation
let name = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "lointain"
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
var best: (Int, Double)? = nil
for w in list {
  guard let owner = w[kCGWindowOwnerName as String] as? String, owner.lowercased().contains(name.lowercased()) else { continue }
  guard let layer = w[kCGWindowLayer as String] as? Int, layer == 0 else { continue }
  let b = w[kCGWindowBounds as String] as! [String: Double]
  let area = (b["Width"] ?? 0) * (b["Height"] ?? 0)
  let id = w[kCGWindowNumber as String] as! Int
  if best == nil || area > best!.1 { best = (id, area) }
}
if let b = best { print(b.0) } else { exit(1) }
