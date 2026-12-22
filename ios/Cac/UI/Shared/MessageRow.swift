import SwiftUI

/// Lo que se dice cuando no hay filas. Va dentro de la lista para que también
/// aquí se pueda tirar para recargar.
struct MessageRow: View {
    private let phrase: Text
    private let retry: (() -> Void)?

    @Environment(\.texts) private var texts

    init(_ phrase: Text, retry: (() -> Void)? = nil) {
        self.phrase = phrase
        self.retry = retry
    }

    init(_ phrase: String, retry: (() -> Void)? = nil) {
        self.init(Text(phrase), retry: retry)
    }

    var body: some View {
        VStack(spacing: 16) {
            phrase.foregroundStyle(Palette.mutedForeground).multilineTextAlignment(.center)
            if let retry {
                ProminentButton(Text(texts["nav:updater.retry"]), action: retry)
            }
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 48)
        .bareRow()
    }
}
