import UIKit

/// La caja guarda markdown y enseña cada mención y cada fichero por su nombre.
/// Cada uno es una sola letra del texto pintado: no se puede partir ni borrar a medias.
@MainActor
enum ComposerMarkup {
    struct Look: Equatable {
        let font: UIFont
        let ink: UIColor
        let chip: UIColor

        var attributes: [NSAttributedString.Key: Any] { [.font: font, .foregroundColor: ink] }
    }

    static func painted(_ text: String, chips: [ComposerChip], look: Look) -> NSAttributedString {
        let source = text as NSString
        let painted = NSMutableAttributedString()
        var at = 0
        for chip in chips {
            let written = NSRange(location: Int(chip.start), length: Int(chip.end - chip.start))
            painted.append(NSAttributedString(string: source.substring(with: NSRange(location: at, length: written.location - at))))
            painted.append(NSAttributedString(attachment: Chip(written: source.substring(with: written), label: chip.label, look: look)))
            at = NSMaxRange(written)
        }
        painted.append(NSAttributedString(string: source.substring(from: at)))
        painted.addAttributes(look.attributes, range: NSRange(location: 0, length: painted.length))
        return painted
    }

    /// El markdown de lo pintado, hasta ahí o entero.
    static func written(_ painted: NSAttributedString, upTo end: Int? = nil) -> String {
        var written = ""
        let range = NSRange(location: 0, length: end ?? painted.length)
        painted.enumerateAttribute(.attachment, in: range) { attachment, range, _ in
            written += (attachment as? Chip)?.written ?? (painted.string as NSString).substring(with: range)
        }
        return written
    }

    static func chipCount(in painted: NSAttributedString) -> Int {
        var count = 0
        painted.enumerateAttribute(.attachment, in: NSRange(location: 0, length: painted.length)) { attachment, _, _ in
            if attachment is Chip { count += 1 }
        }
        return count
    }

    @MainActor
    private final class Chip: NSTextAttachment {
        let written: String

        init(written: String, label: String, look: Look) {
            self.written = written
            super.init(data: nil, ofType: nil)
            let name = NSAttributedString(string: label, attributes: [.font: look.font, .foregroundColor: look.chip])
            let size = name.size()
            // El nombre de un fichero puede ser más largo que la línea.
            let shown = CGSize(width: min(size.width.rounded(.up), 220), height: size.height.rounded(.up))
            image = UIGraphicsImageRenderer(size: shown).image { _ in
                name.draw(
                    with: CGRect(origin: .zero, size: shown), options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], context: nil)
            }
            bounds = CGRect(origin: CGPoint(x: 0, y: look.font.descender), size: shown)
            accessibilityLabel = label
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("never archived") }
    }
}
