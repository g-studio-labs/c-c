import SwiftUI

/// Una columna centrada que se puede desplazar cuando no cabe: con el teclado
/// abierto, en horizontal o con la letra grande.
struct FormColumn<Content: View>: View {
    @ViewBuilder let content: Content

    var body: some View {
        ScrollView {
            VStack(spacing: 16) { content }
                .frame(maxWidth: 420)
                .padding(24)
                .frame(maxWidth: .infinity)
        }
        .defaultScrollAnchor(.center, for: .alignment)
        .scrollBounceBehavior(.basedOnSize)
        .scrollDismissesKeyboard(.interactively)
    }
}
