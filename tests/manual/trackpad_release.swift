import AppKit

@MainActor
private final class TouchProbe: NSView {
    private var down: Double?
    private var lift: Double?
    private var moved = false

    override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        dirtyRect.fill()
        let style: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 19), .foregroundColor: NSColor.labelColor,
        ]
        "A   ────────────────   B".draw(at: NSPoint(x: 48, y: 65), withAttributes: style)
        "GitUI 触控板测试".draw(at: NSPoint(x: 48, y: 105), withAttributes: style)
    }

    override func touchesBegan(with event: NSEvent) {
        lift = nil
        log("touch began (\(touching(event)))", at: event.timestamp)
    }

    override func touchesEnded(with event: NSEvent) {
        let remaining = touching(event)
        if remaining == 0 { lift = event.timestamp }
        log("touch ended (\(remaining) remaining)", at: event.timestamp)
    }

    override func touchesCancelled(with event: NSEvent) {
        lift = nil
        log("touch cancelled", at: event.timestamp)
    }

    override func mouseDown(with event: NSEvent) {
        down = event.timestamp
        moved = false
        log("mouse down", at: event.timestamp)
    }

    override func mouseDragged(with event: NSEvent) {
        guard !moved else { return }
        moved = true
        log("mouse drag", at: event.timestamp)
    }

    override func mouseUp(with event: NSEvent) {
        defer { down = nil; lift = nil }
        guard moved, let down else { return }
        guard let lift, lift >= down, lift <= event.timestamp else {
            log("mouse up (no preceding touch end)", at: event.timestamp)
            return
        }
        log(String(format: "mouse up (%.1f ms after touch end)", (event.timestamp - lift) * 1000), at: event.timestamp)
    }

    private func touching(_ event: NSEvent) -> Int {
        event.touches(matching: .touching, in: self).filter { $0.type == .indirect }.count
    }

    private func log(_ message: String, at time: Double) {
        print(String(format: "%.6f %@", time, message))
        fflush(stdout)
    }
}

@MainActor
private final class QuitWhenClosed: NSObject, NSApplicationDelegate {
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main struct TrackpadReleaseProbe {
    @MainActor static func main() {
        let app = NSApplication.shared
        let delegate = QuitWhenClosed()
        app.delegate = delegate
        app.setActivationPolicy(.regular)
        let frame = NSRect(x: 0, y: 0, width: 360, height: 180)
        let window = NSWindow(contentRect: frame, styleMask: [.titled, .closable], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.title = "GitUI 触控板测试"
        let view = TouchProbe(frame: frame)
        view.allowedTouchTypes = .indirect
        view.wantsRestingTouches = true
        window.contentView = view
        window.center()
        window.makeKeyAndOrderFront(nil)
        app.activate()
        withExtendedLifetime((window, delegate)) { app.run() }
    }
}
