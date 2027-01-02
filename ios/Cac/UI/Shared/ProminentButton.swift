import SwiftUI

/// El botón principal: en oscuro el acento es claro y su texto va en oscuro.
struct ProminentButton: View {
    let label: Text
    let wide: Bool
    let action: () -> Void

    init(_ label: Text, wide: Bool = false, action: @escaping () -> Void) {
        self.label = label
        self.wide = wide
        self.action = action
    }

    var body: some View {
        Button(action: action) {
            label
                .fontWeight(.semibold)
                .foregroundStyle(Palette.primaryForeground)
                .multilineTextAlignment(.center)
                .frame(maxWidth: wide ? .infinity : nil)
        }
        .buttonStyle(.borderedProminent)
        .controlSize(.large)
    }
}
