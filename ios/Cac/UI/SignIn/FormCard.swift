import SwiftUI

/// La tarjeta de la entrada de la web, sobre el fondo liso.
struct FormCard<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        FormColumn {
            VStack(alignment: .leading, spacing: 16) { content }
                .padding(20)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Palette.card, in: .rect(cornerRadius: 14))
                .overlay { RoundedRectangle(cornerRadius: 14).strokeBorder(Palette.border) }
        }
    }
}
