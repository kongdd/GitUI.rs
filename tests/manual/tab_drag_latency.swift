import AppKit
import CoreMedia
import CoreVideo
import ScreenCaptureKit

private struct Frame {
    let time: Double
    let marker: Bool
    let ink: UInt64
}

private final class Capture: NSObject, SCStreamOutput {
    private let lock = NSLock()
    private var frames: [Frame] = []
    private let tabY: Int

    init(tabY: Int) { self.tabY = tabY }

    func readFrames() -> [Frame] { lock.withLock { frames } }

    func stream(_ stream: SCStream, didOutputSampleBuffer sample: CMSampleBuffer, of type: SCStreamOutputType) {
        guard let buffer = sample.imageBuffer,
              (9..<CVPixelBufferGetHeight(buffer) - 9).contains(tabY) else { return }
        CVPixelBufferLockBaseAddress(buffer, .readOnly)
        defer { CVPixelBufferUnlockBaseAddress(buffer, .readOnly) }
        guard let pixels = CVPixelBufferGetBaseAddress(buffer)?.assumingMemoryBound(to: UInt8.self) else { return }
        let stride = CVPixelBufferGetBytesPerRow(buffer)
        var marker = false
        var ink: UInt64 = 0
        for y in tabY - 9..<tabY + 9 {
            for x in 0..<CVPixelBufferGetWidth(buffer) {
                let p = pixels + y * stride + x * 4
                let (b, g, r) = (Int(p[0]), Int(p[1]), Int(p[2]))
                if b > r + 95 && b > g + 50 {
                    marker = true
                } else if max(r, g, b) < 119 {
                    ink = ink &* 31 &+ UInt64(y * stride + x)
                }
            }
        }
        lock.withLock { frames.append(Frame(time: sample.presentationTimeStamp.seconds, marker: marker, ink: ink)) }
    }
}

private final class Mouse {
    private let lock = NSLock()
    private var last = CGEventSource.buttonState(.combinedSessionState, button: .left)
    private var edges: [Double] = []
    let timer = DispatchSource.makeTimerSource(queue: DispatchQueue(label: "mouse"))

    func start() {
        timer.schedule(deadline: .now(), repeating: .milliseconds(1))
        timer.setEventHandler { [weak self] in self?.poll() }
        timer.resume()
    }

    func readEdges() -> [Double] { lock.withLock { edges } }

    private func poll() {
        let pressed = CGEventSource.buttonState(.combinedSessionState, button: .left)
        guard pressed != last else { return }
        last = pressed
        let time = CMClockGetHostTimeClock().time.seconds
        lock.withLock { edges.append(time) }
    }
}

private struct Session: Decodable {
    enum Location: Decodable, Equatable {
        case local(String), ssh(String)

        private enum CodingKeys: String, CodingKey { case ssh }

        init(from decoder: Decoder) throws {
            if let path = try? decoder.singleValueContainer().decode(String.self) {
                self = .local(path)
            } else {
                let fields = try decoder.container(keyedBy: CodingKeys.self)
                self = .ssh(try fields.decode(String.self, forKey: .ssh))
            }
        }
    }

    let projects: [Location]
    let active: Location?

    static func read() throws -> Self {
        let file = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/Application Support/io.github.kongdd.gitui/session.json")
        return try JSONDecoder().decode(Self.self, from: Data(contentsOf: file))
    }
}

private func drag(window: UInt32, from: Int, to: Int, y: Int) async throws -> Int32 {
    let process = Process()
    process.executableURL = URL(fileURLWithPath: "/usr/bin/env")
    process.arguments = [
        "orca", "computer", "drag", "--app", "io.github.kongdd.gitui", "--window-id", "\(window)",
        "--from-x", "\(from)", "--from-y", "\(y)", "--to-x", "\(to)", "--to-y", "\(y)",
        "--restore-window", "--no-screenshot", "--json",
    ]
    process.standardOutput = FileHandle.nullDevice
    return try await withCheckedThrowingContinuation { continuation in
        process.terminationHandler = { continuation.resume(returning: $0.terminationStatus) }
        do { try process.run() } catch { continuation.resume(throwing: error) }
    }
}

@main struct TabDragLatency {
    @MainActor static func main() async throws {
        let args = CommandLine.arguments
        guard args.count == 5, let id = UInt32(args[1]), let from = Int(args[2]),
              let to = Int(args[3]), let y = Int(args[4]) else {
            fail("Usage: tab-drag-latency WINDOW_ID FROM_X TO_X TAB_Y")
        }
        _ = NSApplication.shared.setActivationPolicy(.prohibited)
        _ = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
        let content = try await SCShareableContent.excludingDesktopWindows(true, onScreenWindowsOnly: true)
        guard let window = content.windows.first(where: { $0.windowID == id }) else {
            fail("GitUI must be visible before capture starts")
        }
        let config = SCStreamConfiguration()
        config.width = Int(window.frame.width)
        config.height = Int(window.frame.height)
        config.ignoreShadowsSingleWindow = true
        config.showsCursor = false
        config.minimumFrameInterval = CMTime(value: 1, timescale: 120)
        config.pixelFormat = kCVPixelFormatType_32BGRA
        let capture = Capture(tabY: y)
        let stream = SCStream(filter: SCContentFilter(desktopIndependentWindow: window), configuration: config, delegate: nil)
        try stream.addStreamOutput(capture, type: .screen, sampleHandlerQueue: DispatchQueue(label: "capture"))

        let before = try Session.read()
        try await stream.startCapture()
        try await Task.sleep(for: .milliseconds(350))
        let mouse = Mouse()
        mouse.start()
        defer { mouse.timer.cancel() }
        let result = try await drag(window: id, from: from, to: to, y: y)
        try await Task.sleep(for: .milliseconds(500))
        try await stream.stopCapture()

        let after = try Session.read()
        guard result == 0, before.projects != after.projects, before.active == after.active else {
            fail("Drag did not save a new tab order with the same active repository")
        }
        let edges = mouse.readEdges()
        let frames = capture.readFrames()
        guard edges.count == 2, let marker = frames.first(where: { $0.time >= edges[0] && $0.marker }),
              let final = frames.last, !final.marker, frames.first?.ink != final.ink,
              let swapped = frames.first(where: { $0.time >= edges[1] && !$0.marker && $0.ink == final.ink }) else {
            fail("Incomplete timing sample; keep the pointer idle and the tab strip visible")
        }
        let intervals = [marker.time - edges[0], edges[1] - edges[0], swapped.time - edges[1], swapped.time - edges[0]]
        print(intervals.map { String(format: "%.1f", $0 * 1000) }.joined(separator: "\t"))
    }

    private static func fail(_ message: String) -> Never {
        FileHandle.standardError.write(Data((message + "\n").utf8))
        exit(1)
    }
}
