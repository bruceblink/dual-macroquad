// Reports only on-screen normal windows belonging to the requested PID.
// This does not inspect pixels, request Screen Recording, or post input.
import CoreGraphics
import Foundation

guard CommandLine.arguments.count == 2,
      let pid = Int(CommandLine.arguments[1]), pid >= 0 else {
    FileHandle.standardError.write(Data("expected a nonnegative PID\n".utf8))
    exit(1)
}
guard let windows = CGWindowListCopyWindowInfo(
    [.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID
) as? [[String: Any]] else {
    FileHandle.standardError.write(Data("WindowServer unavailable\n".utf8))
    exit(2)
}
let results = windows.compactMap { window -> [String: Any]? in
    guard window[kCGWindowOwnerPID as String] as? Int == pid,
          window[kCGWindowLayer as String] as? Int == 0,
          let bounds = window[kCGWindowBounds as String] as? [String: Any],
          let id = window[kCGWindowNumber as String] as? Int,
          let width = bounds["Width"] as? Double,
          let height = bounds["Height"] as? Double else { return nil }
    return ["id": id, "width": width, "height": height]
}
do {
    let data = try JSONSerialization.data(withJSONObject: results, options: [.sortedKeys])
    guard let result = String(data: data, encoding: .utf8) else { exit(1) }
    print(result)
} catch {
    FileHandle.standardError.write(Data("invalid window metadata\n".utf8))
    exit(1)
}
