import Foundation

/// `mobile/scripts/fake_server.py`, que tiene que estar en marcha.
enum FakeServer {
    static func set(mode: String) async throws {
        guard let url = URL(string: "http://127.0.0.1:8787/control") else { throw URLError(.badURL) }
        var request = URLRequest(url: url)
        request.httpMethod = "POST"
        request.httpBody = try JSONEncoder().encode(["mode": mode])
        let (_, response) = try await URLSession.shared.data(for: request)
        guard (response as? HTTPURLResponse)?.statusCode == 200 else { throw URLError(.badServerResponse) }
    }
}
