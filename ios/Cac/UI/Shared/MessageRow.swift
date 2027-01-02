import SwiftUI

/// Lo que se dice cuando no hay filas. Va dentro de la lista para que también
/// aquí se pueda tirar para recargar.
struct MessageRow: View {
    let phrase: String
    var retry: (() -> Void)?

    @Environment(\.texts) private var texts
    @Environment(\.verticalSizeClass) private var height

    var body: some View {
        VStack(spacing: 16) {
            Text(phrase).foregroundStyle(Palette.mutedForeground).multilineTextAlignment(.center)
            if let retry {
                ProminentButton(Text(texts["nav:updater.retry"]), action: retry)
            }
        }
        .frame(maxWidth: .infinity)
        // En horizontal, con el margen entero el botón queda debajo de la barra.
        .padding(.vertical, height == .compact ? 8 : 48)
        .bareRow()
    }
}
