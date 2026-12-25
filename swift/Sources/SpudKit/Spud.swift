import Foundation
import Network

/// How it goes with `spud`.
@objc(SpudState)
public enum SpudState: Int, Sendable {
    /// `spud` does not run, or sends nothing.
    case absent
    /// Readings come in.
    case live
    /// macOS does not let this app connect: it is in the App Sandbox and lacks
    /// "Outgoing Connections (Client)".
    case notAllowed
}

/// Three values, for Objective-C. Swift has `SIMD3<Float>`.
@objc(SpudAxes)
public final class SpudAxes: NSObject, Sendable {
    @objc public let x: Float
    @objc public let y: Float
    @objc public let z: Float

    init(_ axes: SIMD3<Float>) {
        (x, y, z) = (axes.x, axes.y, axes.z)
    }
}

/// The sensors of this Mac, from `spud`.
///
///     let spud = Spud()
///     // Whenever you draw:
///     if let pull = spud.pull { roll(pull.x, pull.y) }
///     // Or every single one:
///     for await reading in spud.readings { ... }
///
/// It connects by itself, now or when `spud` is there, for as long as you keep
/// the object. Everything can be used from every thread.
@objc(Spud)
public final class Spud: NSObject, @unchecked Sendable {
    /// So long without a reading, and it connects anew; it tries as often.
    private static let patience: TimeInterval = 1

    private let port: UInt16
    private let queue = DispatchQueue(label: "SpudKit")
    private let timer: DispatchSourceTimer

    // Only used on the queue.
    private var connection: NWConnection?
    private var heard: TimeInterval = 0

    // Behind the lock.
    private let lock = NSLock()
    private var status = SpudState.absent
    private var latest: Reading?
    private var listeners: [UUID: AsyncStream<Reading>.Continuation] = [:]

    @objc public override convenience init() {
        self.init(port: Wire.port)
    }

    /// Another port, for tests.
    init(port: UInt16) {
        self.port = port
        timer = DispatchSource.makeTimerSource(queue: queue)
        super.init()
        timer.schedule(deadline: .now(), repeating: Self.patience, leeway: .milliseconds(100))
        timer.setEventHandler { [weak self] in self?.check() }
        timer.resume()
    }

    deinit {
        timer.cancel()
        connection?.cancel()
        listeners.values.forEach { $0.finish() }
    }

    // MARK: What to read

    /// How it goes.
    @objc public var state: SpudState { locked { status } }

    /// The latest of everything. Nothing while there is no `spud`; so with all of
    /// these.
    public var reading: Reading? { locked { latest } }

    /// The latest ``Reading/pull``: to the right, to the screen, and up, in g.
    public var pull: SIMD3<Float>? { reading?.pull }

    /// The latest ``Reading/turning``, in degrees a second.
    public var turning: SIMD3<Float>? { reading?.turning }

    /// The latest ``Reading/light``, in lux.
    public var light: Float? { reading?.light }

    /// The latest ``Reading/lid``, in degrees.
    public var lid: Float? { reading?.lid }

    /// Every reading from now on, about 100 a second. Who is slow to take them
    /// misses the oldest.
    public var readings: AsyncStream<Reading> {
        AsyncStream(bufferingPolicy: .bufferingNewest(100)) { continuation in
            let id = UUID()
            continuation.onTermination = { [weak self] _ in
                guard let self else { return }
                _ = self.locked { self.listeners.removeValue(forKey: id) }
            }
            locked { listeners[id] = continuation }
        }
    }

    // MARK: The same for Objective-C

    @available(swift, obsoleted: 1.0)
    @objc(pull) public var objcPull: SpudAxes? { pull.map(SpudAxes.init) }

    @available(swift, obsoleted: 1.0)
    @objc(turning) public var objcTurning: SpudAxes? { turning.map(SpudAxes.init) }

    @available(swift, obsoleted: 1.0)
    @objc(light) public var objcLight: NSNumber? { light.map(NSNumber.init) }

    @available(swift, obsoleted: 1.0)
    @objc(lid) public var objcLid: NSNumber? { lid.map(NSNumber.init) }

    // MARK: The connection, on the queue

    /// Once in a while: connects if need be.
    private func check() {
        let now = ProcessInfo.processInfo.systemUptime
        if connection != nil, now - heard < Self.patience { return }
        hangUp()
        heard = now

        let parameters = NWParameters.tcp
        parameters.preferNoProxies = true
        let webSocket = NWProtocolWebSocket.Options()
        webSocket.maximumMessageSize = 64 * 1024
        parameters.defaultProtocolStack.applicationProtocols = [webSocket]
        let url = URL(string: "ws://127.0.0.1:\(port)/")!
        let connection = NWConnection(to: .url(url), using: parameters)
        self.connection = connection
        connection.stateUpdateHandler = { [weak self, weak connection] state in
            guard let self, let connection, connection === self.connection else { return }
            switch state {
            case .ready:
                self.listen(connection)
            case .waiting(let error), .failed(let error):
                self.hangUp(error == .posix(.EPERM) ? .notAllowed : .absent)
            default:
                break
            }
        }
        connection.start(queue: queue)
    }

    private func listen(_ connection: NWConnection) {
        connection.receiveMessage { [weak self, weak connection] data, _, _, error in
            guard let self, let connection, connection === self.connection else { return }
            // Nothing at all is the end.
            guard error == nil, let data else { return self.hangUp() }
            self.heard = ProcessInfo.processInfo.systemUptime
            if let reading = Wire.parse(data) { self.tell(reading) }
            self.listen(connection)
        }
    }

    private func tell(_ reading: Reading) {
        let listeners = locked {
            status = .live
            latest = reading
            return Array(self.listeners.values)
        }
        listeners.forEach { $0.yield(reading) }
    }

    /// What was true before may not be now, so nothing is kept.
    private func hangUp(_ state: SpudState = .absent) {
        connection?.cancel()
        connection = nil
        locked {
            status = state
            latest = nil
        }
    }

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }
}
