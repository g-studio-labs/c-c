import UIKit

/// La caja guarda markdown y enseña cada mención y cada fichero por su nombre.
enum ComposerMarkup {
    struct Look: Equatable {
        let font: UIFont
        let ink: UIColor
        let chip: UIColor
    }

    static func painted(_ text: String, chips: [ComposerChip], look: Look) -> NSAttributedString {
        NSAttributedString(string: text)
    }

    /// El markdown de lo pintado, hasta ahí o entero.
    static func written(_ painted: NSAttributedString, upTo end: Int? = nil) -> String {
        painted.string
    }
}
