// Captures only Lointain's own windows (browser window, page and overlay child windows),
// cropped to the browser window, to argv[1]. Other apps' windows never appear in the shot.
import AppKit
import Foundation
import ScreenCaptureKit

let out = CommandLine.arguments.count > 1 ? CommandLine.arguments[1] : "shot.png"
let sem = DispatchSemaphore(value: 0)
var code: Int32 = 0
Task {
  defer { sem.signal() }
  do {
    let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
    let preferredId = ProcessInfo.processInfo.environment["LOINTAIN_BUNDLE_ID"] ?? "app.lointain.browser.dev"
    let allOurs = content.windows.filter { ($0.owningApplication?.applicationName ?? "").lowercased().contains("lointain") && $0.frame.width > 1 }
    let preferred = allOurs.filter { $0.owningApplication?.bundleIdentifier == preferredId }
    let ours = preferred.isEmpty ? allOurs : preferred
    guard let main = ours.filter({ $0.windowLayer == 0 }).max(by: { $0.frame.width * $0.frame.height < $1.frame.width * $1.frame.height }),
          let display = content.displays.first(where: { $0.frame.intersects(main.frame) }) ?? content.displays.first
    else { print("no lointain window"); code = 1; return }
    let filter = SCContentFilter(display: display, including: ours)
    let cfg = SCStreamConfiguration()
    let scale = CGFloat(filter.pointPixelScale)
    cfg.sourceRect = CGRect(x: main.frame.minX - display.frame.minX, y: main.frame.minY - display.frame.minY, width: main.frame.width, height: main.frame.height)
    cfg.width = Int(main.frame.width * scale)
    cfg.height = Int(main.frame.height * scale)
    cfg.showsCursor = false
    let img = try await SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg)
    let rep = NSBitmapImageRep(cgImage: img)
    try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: out))
  } catch { print("capture failed: \(error)"); code = 1 }
}
sem.wait()
exit(code)
