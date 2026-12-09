import AppKit

// activate_tab sets this title only after the target tab has a worktree.
func activeRepository() -> String? {
    let windows = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID)
    let suffix = " — GitUI"
    for row in windows as? [[String: Any]] ?? [] {
        guard row[kCGWindowOwnerName as String] as? String == "GitUI",
              row[kCGWindowLayer as String] as? Int == 0,
              let title = row[kCGWindowName as String] as? String,
              title.hasSuffix(suffix) else { continue }
        return String(title.dropLast(suffix.count))
    }
    return nil
}

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

func pressed() -> Bool { CGEventSource.buttonState(.combinedSessionState, button: .left) }
func now() -> Double { ProcessInfo.processInfo.systemUptime }

func awaitButton(_ down: Bool, timeout: Double) -> Double {
    let deadline = now() + timeout
    while pressed() != down {
        if now() >= deadline { fail("No click recorded before timeout.") }
        usleep(1000)
    }
    return now()
}

guard CGPreflightScreenCaptureAccess() else { fail("Screen Recording permission is required.") }
let before = activeRepository()
let target = CommandLine.arguments.dropFirst().first
guard target == nil || target != before else { fail("Target matches the current title; same-name tabs cannot be distinguished.") }
guard !pressed() else { fail("Release the mouse before starting.") }
print("Ready: click \(target ?? "another repository tab") once.")
fflush(stdout)
let deadline = now() + 120
while now() < deadline {
    let down = awaitButton(true, timeout: deadline - now())
    let up = awaitButton(false, timeout: 5)
    while !pressed() && now() < min(up + 30, deadline) {
        if let repo = activeRepository(), repo != before, target == nil || repo == target {
            let end = now()
            print(String(format: "down→title %.1f ms   up→title %.1f ms", (end - down) * 1000, (end - up) * 1000), repo)
            exit(0)
        }
        usleep(2000)
    }
    // A click that only focused the window did not activate a tab. Try the next click.
}
fail("No matching tab activation recorded.")
