import SwiftUI

/// Un trozo de prosa en una línea o en varias: negritas, código y enlaces.
struct ProseText: View {
    let spans: [MarkdownSpan]

    var body: some View {
        Text(spans.reduce(into: AttributedString()) { $0 += Self.styled($1) }).textSelection(.enabled)
            // Dentro de una lista, un párrafo largo con la letra grande se cortaría.
            .fixedSize(horizontal: false, vertical: true)
    }

    private static func styled(_ span: MarkdownSpan) -> AttributedString {
        var text = AttributedString(span.text)
        var intent = InlinePresentationIntent()
        if span.bold { intent.insert(.stronglyEmphasized) }
        if span.italic { intent.insert(.emphasized) }
        if span.strike { intent.insert(.strikethrough) }
        if span.code {
            intent.insert(.code)
            text.backgroundColor = Palette.muted
        }
        text.inlinePresentationIntent = intent
        if let href = span.link {
            text.foregroundColor = Palette.primary
            // Una mención nombra a alguien: no hay a dónde ir.
            if !href.hasPrefix("cac:user/") {
                text.link = ProseLink.url(for: href)
                text.underlineStyle = .single
            }
        }
        return text
    }
}
