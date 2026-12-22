import SwiftUI

/// El catálogo que comparten todas las apps, en el idioma de quien mira.
struct Texts: Equatable {
    let locale: Locale

    subscript(key: String) -> String { text(locale: locale, key: key) }

    /// Con su plural.
    func count(_ key: String, _ number: Int) -> String { textCount(locale: locale, key: key, count: Int64(number)) }

    /// Qué decir de un fallo. `attempting` es la frase para los que el catálogo no conoce.
    func phrase(for error: any Error, attempting fallback: String) -> String {
        guard let error = error as? CacError else { return self[fallback] }
        return errorPhrase(locale: locale, error: error, fallbackKey: fallback)
    }
}

extension EnvironmentValues {
    @Entry var texts = Texts(locale: .en)
}
