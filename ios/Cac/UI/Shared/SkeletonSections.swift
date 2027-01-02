import SwiftUI

/// La forma de lo que viene, para que la pantalla no salte cuando llegue.
struct SkeletonSections: View {
    @Environment(\.texts) private var texts
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    var body: some View {
        ForEach(0..<2) { section in
            Section {
                ForEach(0..<3) { row in
                    placeholder
                        .accessibilityElement()
                        .accessibilityLabel(texts["work:tree.loading"])
                        // Se dice una vez, no seis.
                        .accessibilityHidden(section > 0 || row > 0)
                }
            }
            .listRowBackground(Palette.card)
        }
    }

    private var placeholder: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text(verbatim: String(repeating: "m", count: 18))
            Text(verbatim: String(repeating: "m", count: 12)).font(.footnote)
        }
        .foregroundStyle(Palette.mutedForeground)
        .redacted(reason: .placeholder)
        .padding(.vertical, 4)
        .phaseAnimator(reduceMotion ? [0.7] : [0.4, 0.9]) { view, opacity in
            view.opacity(opacity)
        } animation: { _ in
            .easeInOut(duration: 0.8)
        }
    }
}
