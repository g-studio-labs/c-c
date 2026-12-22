import Foundation

/// Un enlace tal como está escrito, dentro de una `URL`.
enum ProseLink {
    static func url(for href: String) -> URL? { URL(string: href) }

    static func href(in url: URL) -> String? { url.absoluteString }
}
