// window.py for the Mac: window NAME TITLE COLOUR X Y W H LOG. The app's name is that of the program's file.
import AppKit

let a = CommandLine.arguments
let (name, title, colour) = (a[1], a[2], a[3])
let (x, y, w, h) = (Double(a[4])!, Double(a[5])!, Double(a[6])!, Double(a[7])!)
let out = FileHandle(fileDescriptor: open(a[8], O_WRONLY | O_CREAT | O_APPEND, 0o644))
func note(_ s: String) { out.write((s + "\n").data(using: .utf8)!) }

func rgb(_ hex: String) -> NSColor {
    let n = Int(hex.dropFirst(), radix: 16)!
    return NSColor(srgbRed: Double(n >> 16 & 255) / 255, green: Double(n >> 8 & 255) / 255, blue: Double(n & 255) / 255, alpha: 1)
}

func put(_ s: String) {
    NSPasteboard.general.clearContents()
    NSPasteboard.general.setString(s, forType: .string)
}

final class Win: NSWindow {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { true }
}

func window(_ r: NSRect, _ c: NSColor) -> Win {
    let w = Win(contentRect: r, styleMask: .borderless, backing: .buffered, defer: false)
    w.backgroundColor = c
    w.hasShadow = false
    w.isReleasedWhenClosed = false
    return w
}

let app = NSApplication.shared
app.setActivationPolicy(.regular)
let top = NSScreen.screens[0].frame.height
let win = window(NSRect(x: x, y: top - y - h, width: w, height: h), rgb(colour))
let popup = window(NSRect(x: 0, y: 0, width: 60, height: 60), rgb("#0000ff"))
popup.level = .popUpMenu

final class Area: NSView {
    func place(_ e: NSEvent) -> String {
        let p = e.locationInWindow
        return "\(Int(p.x)) \(Int((h - p.y).rounded(.down)))"
    }
    override func mouseDown(with e: NSEvent) { note("press 1 \(place(e))"); popup.orderOut(nil) }
    override func rightMouseDown(with e: NSEvent) {
        note("press 3 \(place(e))")
        put("copied from \(name)")
        let p = win.convertPoint(toScreen: e.locationInWindow)
        popup.setFrameOrigin(NSPoint(x: p.x, y: p.y - 60))
        popup.orderFrontRegardless()
    }
    override func scrollWheel(with e: NSEvent) { if e.scrollingDeltaY != 0 { note("scroll \(e.scrollingDeltaY > 0 ? "up" : "down")") } }
}

final class Field: NSObject, NSTextFieldDelegate {
    func controlTextDidChange(_ n: Notification) { note("text \((n.object as! NSTextField).stringValue)") }
}

win.title = title
let area = Area(frame: NSRect(x: 0, y: 0, width: w, height: h))
win.contentView = area
let field = NSTextField(frame: NSRect(x: 0, y: h - 40, width: w, height: 40))
field.isAutomaticTextCompletionEnabled = false
let listener = Field()
field.delegate = listener
area.addSubview(field)

let bar = NSMenu(), item = NSMenuItem(), edit = NSMenu(title: "Edit")
edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
bar.addItem(NSMenuItem())
item.submenu = edit
bar.addItem(item)
app.mainMenu = bar

// It comes to the front and copies something.
signal(SIGUSR1, SIG_IGN)
let asked = DispatchSource.makeSignalSource(signal: SIGUSR1, queue: .main)
asked.setEventHandler {
    app.activate(ignoringOtherApps: true)
    win.makeKeyAndOrderFront(nil)
    DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { put("secret of \(name)"); note("copied") }
}
asked.resume()

app.activate(ignoringOtherApps: true)
win.makeKeyAndOrderFront(nil)
win.orderFrontRegardless()
win.makeFirstResponder(field)
DispatchQueue.main.async { note("up") }
app.run()
