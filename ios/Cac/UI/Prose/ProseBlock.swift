import SwiftUI

/// Un bloque con lo que lo envuelve: sus citas, su sangría y su marca.
struct ProseBlock<Picture: View>: View {
    let block: MarkdownBlock
    let picture: (_ url: String, _ alt: String) -> Picture

    @ScaledMetric(relativeTo: .body) private var markerWidth = 24

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 0) {
            if block.depth > 0 { marker.frame(width: markerWidth, alignment: .leading) }
            content.frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(.leading, CGFloat(max(Int(block.depth) - 1, 0)) * 18)
        .padding(.leading, CGFloat(block.quote) * 14)
        .overlay(alignment: .leading) {
            HStack(spacing: 11) {
                ForEach(0..<Int(block.quote), id: \.self) { _ in
                    Capsule().fill(Palette.borderStrong).frame(width: 3)
                }
            }
        }
        .foregroundStyle(block.quote > 0 ? Palette.mutedForeground : Palette.foreground)
    }

    @ViewBuilder private var marker: some View {
        if let checked = block.checked {
            // Sólo se lee, como en la web: la descripción se edita como texto.
            Image(systemName: checked ? "checkmark.square.fill" : "square")
                .font(.subheadline)
                .foregroundStyle(checked ? Palette.primary : Palette.mutedForeground)
                .accessibilityLabel(Text(verbatim: checked ? "✓" : "☐"))
        } else {
            Text(block.marker ?? "").monospacedDigit().foregroundStyle(Palette.mutedForeground)
        }
    }

    @ViewBuilder private var content: some View {
        switch block.kind {
        case .paragraph: ProseText(spans: block.spans)
        case .heading: heading
        case .code: ProseCode(code: block.code)
        case .table: ProseTable(rows: block.rows)
        case .image: picture(block.url, block.alt)
        case .rule: Divider().padding(.vertical, 6)
        }
    }

    private var heading: some View {
        ProseText(spans: block.spans)
            .font(headingFont)
            .foregroundStyle(isLabel ? Palette.mutedForeground : Palette.foreground)
            .padding(.top, 6)
            .accessibilityAddTraits(.isHeader)
    }

    /// `###` llega con el nivel 6 y ya en mayúsculas: es el rótulo de una sección.
    private var isLabel: Bool { block.level == 6 }

    private var headingFont: Font {
        switch block.level {
        case 1: .title3.bold()
        case 2: .headline
        default: isLabel ? .footnote.weight(.semibold) : .subheadline.weight(.semibold)
        }
    }
}

private struct ProseCode: View {
    let code: String

    var body: some View {
        ScrollView(.horizontal) {
            Text(code).font(.footnote.monospaced()).textSelection(.enabled).fixedSize().padding(12)
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .background(Palette.muted, in: .rect(cornerRadius: 8))
        .foregroundStyle(Palette.foreground)
    }
}
