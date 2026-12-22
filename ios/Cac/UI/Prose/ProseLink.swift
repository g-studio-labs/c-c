import Foundation

/// Un enlace tal como está escrito, dentro de una `URL`. El sistema arregla
/// las direcciones al leerlas, y el core compara lo que se escribió.
enum ProseLink {
    private static let scheme = "cac-prose"

    static func url(for href: String) -> URL? {
        var parts = URLComponents()
        parts.scheme = scheme
        parts.host = ""
        parts.queryItems = [URLQueryItem(name: "href", value: href)]
        return parts.url
    }

    static func href(in url: URL) -> String? {
        guard url.scheme == scheme else { return nil }
        return URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first?.value
    }
}
