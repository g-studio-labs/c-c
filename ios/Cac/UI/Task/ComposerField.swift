import SwiftUI

/// El campo donde se escribe. `TextField` no puede enseñar un nombre donde el
/// texto lleva una mención, y eso pide un `UITextView`.
struct ComposerField: UIViewRepresentable {
    let text: String
    let cursor: Int?
    let chips: [ComposerChip]
    let label: String
    /// El markdown y dónde quedó el cursor; nada con un trozo elegido.
    let onWrite: (String, Int?) -> Void

    private static let mostLines: CGFloat = 6

    func makeUIView(context: Context) -> UITextView {
        let view = UITextView()
        view.delegate = context.coordinator
        view.backgroundColor = .clear
        view.textContainer.lineFragmentPadding = 0
        view.textContainerInset = UIEdgeInsets(top: 10, left: 0, bottom: 10, right: 0)
        view.accessibilityIdentifier = "comment"
        view.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return view
    }

    func updateUIView(_ view: UITextView, context: Context) {
        view.accessibilityLabel = label
        context.coordinator.onWrite = onWrite
        context.coordinator.paint(self, on: view)
    }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView view: UITextView, context: Context) -> CGSize? {
        guard let width = proposal.width, width.isFinite else { return nil }
        let whole = view.sizeThatFits(CGSize(width: width, height: .greatestFiniteMagnitude)).height
        let insets = view.textContainerInset.top + view.textContainerInset.bottom
        let line = UIFont.preferredFont(forTextStyle: .body, compatibleWith: view.traitCollection).lineHeight
        return CGSize(width: width, height: min(whole, (line * Self.mostLines + insets).rounded(.up)))
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        var onWrite: (String, Int?) -> Void = { _, _ in }
        private var look: ComposerMarkup.Look?
        private var isPainting = false

        /// Sólo si lo que hay no es ya eso: repintar mientras se escribe
        /// quitaría lo que el teclado todavía está componiendo.
        func paint(_ field: ComposerField, on view: UITextView) {
            let traits = view.traitCollection
            let look = ComposerMarkup.Look(
                font: .preferredFont(forTextStyle: .body, compatibleWith: traits),
                ink: UIColor(Palette.foreground).resolvedColor(with: traits),
                chip: UIColor(Palette.primary).resolvedColor(with: traits))
            let now = view.attributedText ?? NSAttributedString()
            let isSame = ComposerMarkup.written(now) == field.text
            let isWhole = view.markedTextRange != nil || ComposerMarkup.chipCount(in: now) == field.chips.count
            guard !isSame || !isWhole || look != self.look else { return }
            self.look = look
            isPainting = true
            defer { isPainting = false }
            let painted = ComposerMarkup.painted(field.text, chips: field.chips, look: look)
            view.attributedText = painted
            view.typingAttributes = look.attributes
            guard let cursor = field.cursor else { return }
            let before = (field.text as NSString).substring(to: cursor)
            let shown = ComposerMarkup.painted(before, chips: field.chips.filter { $0.end <= cursor }, look: look).length
            view.selectedRange = NSRange(location: shown, length: 0)
        }

        func textViewDidChange(_ view: UITextView) { tell(view) }

        func textViewDidChangeSelection(_ view: UITextView) {
            // Detrás de un nombre, el teclado seguiría con su aspecto.
            if let look { view.typingAttributes = look.attributes }
            tell(view)
        }

        private func tell(_ view: UITextView) {
            guard !isPainting else { return }
            let painted = view.attributedText ?? NSAttributedString()
            let chosen = view.selectedRange
            onWrite(
                ComposerMarkup.written(painted),
                chosen.length == 0 ? ComposerMarkup.written(painted, upTo: chosen.location).utf16.count : nil)
        }
    }
}
