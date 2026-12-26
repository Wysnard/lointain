// The real pointer on the agent's pill or card, for scripts/check-live-focus.sh run 10: a
// press as a person's reaches the app, which an app may not post for itself, and a shell that has
// macOS's leave may. It moves the person's cursor.
// Usage: real-hand PID WIDTH HEIGHT X Y [DX DY]
// Presses X,Y points into PID's window of about that size, takes it DX,DY further, and lets go. It presses
// nothing unless that window is the one on top there. Without X Y it only says where the window is.
import AppKit

let a = CommandLine.arguments.dropFirst().compactMap { Double($0) }
guard a.count >= 3 else { print("usage: real-hand PID WIDTH HEIGHT [X Y [DX DY]]"); exit(2) }
guard CGPreflightPostEventAccess() else { print("macOS does not let this shell post clicks (Privacy & Security, Accessibility)"); exit(3) }
let all = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] ?? []
func box(_ w: [String: Any]) -> CGRect { CGRect(dictionaryRepresentation: w[kCGWindowBounds as String] as! CFDictionary) ?? .zero }
func pid(_ w: [String: Any]) -> Double { (w[kCGWindowOwnerPID as String] as? NSNumber)?.doubleValue ?? -1 }
guard let mine = all.first(where: { pid($0) == a[0] && abs(box($0).width - a[1]) < 12 && abs(box($0).height - a[2]) < 2 }) else {
    print("no window of \(a[1])x\(a[2]):", all.filter { pid($0) == a[0] }.map { box($0) }); exit(4)
}
let r = box(mine)
if a.count < 5 { print("window at", r); exit(0) }
let from = CGPoint(x: r.minX + a[3], y: r.minY + a[4])
// Front to back: the first that can be pressed there has to be it.
let top = all.first { ($0[kCGWindowAlpha as String] as? Double ?? 1) > 0 && ($0[kCGWindowLayer as String] as? Int ?? 0) < 20 && box($0).contains(from) }
guard let top, (top[kCGWindowNumber as String] as? Int) == (mine[kCGWindowNumber as String] as? Int) else { print("something else is on top at", from, top?[kCGWindowOwnerName as String] ?? "nothing"); exit(5) }
let to = a.count >= 7 ? CGPoint(x: from.x + a[5], y: from.y + a[6]) : from
func post(_ kind: CGEventType, _ p: CGPoint) {
    CGEvent(mouseEventSource: nil, mouseType: kind, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
    usleep(16_000)
}
post(.mouseMoved, from)
usleep(60_000)
post(.leftMouseDown, from)
usleep(60_000)
if from != to {
    for i in 1...30 {
        let t = Double(i) / 30
        post(.leftMouseDragged, CGPoint(x: from.x + (to.x - from.x) * t, y: from.y + (to.y - from.y) * t))
    }
}
post(.leftMouseUp, to)
print("pressed at", from, "let go at", to)
