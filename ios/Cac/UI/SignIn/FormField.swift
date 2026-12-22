import SwiftUI

/// Un campo con su nombre encima, siempre a la vista.
struct FormField<Field: View>: View {
    let name: String
    @ViewBuilder let field: Field

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            // El campo ya lleva este nombre para VoiceOver.
            Text(name).font(.subheadline.weight(.medium)).foregroundStyle(Palette.foreground).accessibilityHidden(true)
            HStack(spacing: 0) { field }
                .padding(.horizontal, 12)
                .frame(minHeight: 48)
                .background(Palette.background, in: .rect(cornerRadius: 10))
                .overlay { RoundedRectangle(cornerRadius: 10).strokeBorder(Palette.borderStrong) }
        }
    }
}
