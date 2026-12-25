import Network
import XCTest

@testable import SpudKit

/// A made-up `spud` on a free port.
private final class FakeSpud: @unchecked Sendable {
    private let listener: NWListener
    private let queue = DispatchQueue(label: "FakeSpud")
    private var clients: [NWConnection] = []

    init(port: NWEndpoint.Port = .any, webSocket: Bool = true, says: [String]) throws {
        let parameters = NWParameters.tcp
        parameters.requiredLocalEndpoint = .hostPort(host: .ipv4(.loopback), port: port)
        parameters.allowLocalEndpointReuse = true
        if webSocket {
            parameters.defaultProtocolStack.applicationProtocols = [NWProtocolWebSocket.Options()]
        }
        listener = try NWListener(using: parameters)
        let up = DispatchSemaphore(value: 0)
        listener.stateUpdateHandler = { if case .ready = $0 { up.signal() } }
        listener.newConnectionHandler = { [weak self] client in
            guard let self else { return }
            self.clients.append(client)
            client.start(queue: self.queue)
            for text in says {
                let kind = NWProtocolWebSocket.Metadata(opcode: .text)
                let context = NWConnection.ContentContext(identifier: "text", metadata: [kind])
                client.send(
                    content: Data(text.utf8), contentContext: webSocket ? context : .defaultMessage,
                    completion: .idempotent)
            }
        }
        listener.start(queue: queue)
        guard up.wait(timeout: .now() + 5) == .success else { throw XCTSkip("no port to listen on") }
    }

    var port: UInt16 { listener.port!.rawValue }

    func stop() {
        listener.cancel()
        queue.sync { clients.forEach { $0.forceCancel() } }
    }
}

private func lid(_ angle: Int) -> String { #"{"time":2,"lid":\#(angle)}"# }

final class SpudKitTests: XCTestCase {
    private func wait(_ what: String, until done: () -> Bool) {
        let started = Date()
        while !done() {
            if Date().timeIntervalSince(started) > 5 { return XCTFail("never: \(what)") }
            usleep(5000)
        }
    }

    /// The same message as in spud/src/wire.rs.
    private let whole = """
        {"time":219399.2466,"pull":[0,-0.3071,-1],"turning":[0.18,0,0],"light":120.5,\
        "colors":[1,2,3,4],"lid":110}
        """

    func testTheMessageIsAsDocumented() {
        let read = { (json: String) in Wire.parse(Data(json.utf8)) }
        XCTAssertEqual(
            read(whole),
            Reading(
                time: 219399.2466, pull: SIMD3(0, -0.3071, -1), turning: SIMD3(0.18, 0, 0),
                light: 120.5, colors: SIMD4(1, 2, 3, 4), lid: 110))
        XCTAssertEqual(read(#"{"time":1,"lid":2,"smell":[3]}"#), Reading(time: 1, lid: 2))
        XCTAssertNil(read("spud"))
    }

    func testEverythingArrives() throws {
        let fake = try FakeSpud(says: [whole])
        defer { fake.stop() }
        let spud = Spud(port: fake.port)
        wait("the lid") { spud.lid != nil }
        XCTAssertEqual(spud.pull, SIMD3(0, -0.3071, -1))
        XCTAssertEqual(spud.turning, SIMD3(0.18, 0, 0))
        XCTAssertEqual(spud.light, 120.5)
        XCTAssertEqual(spud.reading?.colors, SIMD4(1, 2, 3, 4))
        XCTAssertEqual(spud.state, .live)
    }

    func testItComesBackAfterARestart() throws {
        let first = try FakeSpud(says: [lid(90)])
        let port = first.port
        let spud = Spud(port: port)
        wait("the lid") { spud.lid == 90 }
        first.stop()
        wait("the end") { spud.state == .absent && spud.lid == nil }
        let second = try FakeSpud(port: NWEndpoint.Port(rawValue: port)!, says: [lid(45)])
        defer { second.stop() }
        wait("the new lid") { spud.lid == 45 }
    }

    func testSomebodyElseOnThePortIsNotBelieved() throws {
        let fake = try FakeSpud(webSocket: false, says: [lid(90)])
        defer { fake.stop() }
        let spud = Spud(port: fake.port)
        usleep(1_500_000)
        XCTAssertNil(spud.lid)
        XCTAssertEqual(spud.state, .absent)
    }

    func testTheStreamHasEveryReading() async throws {
        let fake = try FakeSpud(says: (0..<50).map { lid($0) })
        defer { fake.stop() }
        let spud = Spud(port: fake.port)
        var next: Float = 0
        for await reading in spud.readings {
            XCTAssertEqual(reading.lid, next)
            next += 1
            if next == 50 { break }
        }
        XCTAssertEqual(next, 50)
    }

    func testItGoesAwayWhenDropped() throws {
        let fake = try FakeSpud(says: [lid(90)])
        defer { fake.stop() }
        weak var gone: Spud?
        do {
            let spud = Spud(port: fake.port)
            gone = spud
            wait("the lid") { spud.lid == 90 }
        }
        wait("the end") { gone == nil }
    }
}
