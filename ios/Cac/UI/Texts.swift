import SwiftUI

/// El catálogo que comparten todas las apps, en el idioma de quien mira.
struct Texts: Equatable {
    let locale: Locale

    subscript(key: String) -> String { text(locale: locale, key: key) }
}

extension EnvironmentValues {
    @Entry var texts = Texts(locale: .en)
}
