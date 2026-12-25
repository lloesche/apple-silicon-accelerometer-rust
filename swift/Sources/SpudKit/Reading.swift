import Foundation

/// What all sensors said last. What this Mac has no sensor for is nil.
public struct Reading: Decodable, Equatable, Sendable {
    /// When the newest of it was measured. In seconds, on the clock of
    /// `ProcessInfo.processInfo.systemUptime`, which stands still while the Mac
    /// sleeps.
    public var time: TimeInterval
    /// Where loose things on the Mac are pulled, and how strongly, in g: x is
    /// to the right, y to the screen, z up. Flat on a table it is 0, 0, -1.
    public var pull: SIMD3<Float>?
    /// The turning speed about the same axes, in degrees a second.
    public var turning: SIMD3<Float>?
    /// The light, in lux.
    public var light: Float?
    /// The light's four colour channels: bare numbers, nobody has said which is
    /// which.
    public var colors: SIMD4<UInt32>?
    /// The angle the lid is open at, in degrees.
    public var lid: Float?
}

/// What `spud` says, described in spud/src/wire.rs.
enum Wire {
    static let port: UInt16 = 47783

    static func parse(_ json: Data) -> Reading? {
        try? JSONDecoder().decode(Reading.self, from: json)
    }
}
