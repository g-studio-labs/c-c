import SwiftUI

/// Una tabla ancha se desliza de lado; una celda larga se parte.
struct ProseTable: View {
    let rows: [MarkdownRow]

    @ScaledMetric(relativeTo: .footnote) private var widest = 220

    var body: some View {
        ScrollView(.horizontal) {
            Grid(horizontalSpacing: 0, verticalSpacing: 0) {
                ForEach(Array(rows.enumerated()), id: \.offset) { index, row in
                    GridRow { cells(of: row, isHead: index == 0) }
                }
            }
            // Sus celdas llenan la fila, y sin esto la fila llena lo que haya.
            .fixedSize(horizontal: false, vertical: true)
            .overlay { Rectangle().stroke(Palette.border) }
        }
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
    }

    private func cells(of row: MarkdownRow, isHead: Bool) -> some View {
        ForEach(0..<columns, id: \.self) { column in
            AtMost(width: widest) {
                ProseText(spans: row.cells.indices.contains(column) ? row.cells[column].spans : [])
            }
            .font(isHead ? .footnote.weight(.medium) : .footnote)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .background(isHead ? Palette.muted : .clear)
            .border(Palette.border, width: 0.5)
        }
    }

    private var columns: Int { rows.map(\.cells.count).max() ?? 0 }
}

/// Su ancho natural hasta un tope. `frame(maxWidth:)` no sirve aquí: dentro de
/// lo que se desliza nadie propone un ancho, y el texto no se parte.
private struct AtMost: Layout {
    let width: CGFloat

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) -> CGSize {
        subviews.first.map { size(of: $0, proposed: proposal.width) } ?? .zero
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout Void) {
        guard let subview = subviews.first else { return }
        subview.place(at: bounds.origin, proposal: ProposedViewSize(size(of: subview, proposed: bounds.width)))
    }

    private func size(of subview: LayoutSubview, proposed: CGFloat?) -> CGSize {
        let ideal = subview.sizeThatFits(.unspecified)
        let limit = min(width, proposed ?? width)
        // Medio punto de margen: el ancho que propone la columna viene redondeado.
        return ideal.width <= limit + 0.5 ? ideal : subview.sizeThatFits(ProposedViewSize(width: limit, height: nil))
    }
}
