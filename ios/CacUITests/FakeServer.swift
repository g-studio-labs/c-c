import Foundation

/// `mobile/scripts/fake_server.py`, que tiene que estar en marcha.
enum FakeServer {
    /// La misma dirección para la app y para la prueba; otra, con `TEST_RUNNER_CAC_URL`.
    static let address = ProcessInfo.processInfo.environment["CAC_URL"] ?? "http://127.0.0.1:8787"

    private struct State: Decodable { let streams: Int }
    private struct Answer: Decodable { let data: State }

    static func set(mode: String) async throws { try await tell("mode", mode) }

    /// Lo que se le puede pedir lo dice la cabecera de `fake_tasks.py`.
    static func tell(_ order: String, _ value: String) async throws { _ = try await control([order: value]) }

    /// Espera a que tenga abiertos justo esos streams. Nadie avisa de eso, así
    /// que hay que preguntar; del que se cierra se entera en su siguiente ping.
    static func waitForStreams(_ expected: Int, within limit: Duration = .seconds(30)) async throws {
        let deadline = ContinuousClock.now + limit
        while try await control([:]).streams != expected {
            guard ContinuousClock.now < deadline else { throw URLError(.timedOut) }
            try await Task.sleep(for: .milliseconds(250))
        }
    }

    private static func control(_ order: [String: String]) async throws -> State {
        guard let url = URL(string: address + "/control") else { throw URLError(.badURL) }
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.httpBody = try JSONEncoder().encode(order)
        let (body, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
        return try JSONDecoder().decode(Answer.self, from: body).data
    }
}
