// Makes icon.icns from the picture in assets/spud.png, after a change to it:
//
//   swift spud/macos/pkg/icon.swift
import AppKit

let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
let set = FileManager.default.temporaryDirectory
    .appendingPathComponent("spud-\(getpid()).iconset")
try FileManager.default.createDirectory(at: set, withIntermediateDirectories: true)
let source = folder.appendingPathComponent("../../../assets/spud.png").standardized
let picture = NSBitmapImageRep(data: try Data(contentsOf: source))!
let whole = CGFloat(picture.pixelsWide)
// The part with the potato and the wave, counted from the lower left: in a
// list the icon is tiny.
let part = NSRect(x: whole * 0.076, y: whole * 0.096, width: whole * 0.85, height: whole * 0.85)

for size in [16, 32, 128, 256, 512] {
    for scale in [1, 2] {
        let pixels = size * scale
        let icon = NSBitmapImageRep(
            bitmapDataPlanes: nil, pixelsWide: pixels, pixelsHigh: pixels, bitsPerSample: 8,
            samplesPerPixel: 4, hasAlpha: true, isPlanar: false, colorSpaceName: .deviceRGB,
            bytesPerRow: 0, bitsPerPixel: 0)!
        NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: icon)
        NSGraphicsContext.current!.imageInterpolation = .high
        // The shape and the margin that macOS icons have.
        let unit = CGFloat(pixels) / 1024
        let tile = NSRect(x: 100 * unit, y: 100 * unit, width: 824 * unit, height: 824 * unit)
        NSBezierPath(roundedRect: tile, xRadius: 185 * unit, yRadius: 185 * unit).addClip()
        picture.draw(
            in: tile, from: part, operation: .copy, fraction: 1, respectFlipped: false, hints: nil)
        let name = "icon_\(size)x\(size)\(scale == 2 ? "@2x" : "").png"
        try icon.representation(using: .png, properties: [:])!
            .write(to: set.appendingPathComponent(name))
    }
}

let iconutil = try Process.run(
    URL(fileURLWithPath: "/usr/bin/iconutil"),
    arguments: ["-c", "icns", set.path, "-o", folder.appendingPathComponent("icon.icns").path])
iconutil.waitUntilExit()
exit(iconutil.terminationStatus)
