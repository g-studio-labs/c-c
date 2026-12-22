import SwiftUI

extension View {
    /// Una etiqueta teñida: la prioridad, el estado.
    func pill(_ tone: Color) -> some View {
        font(.caption.weight(.medium))
            .foregroundStyle(tone)
            .padding(.horizontal, 8)
            .padding(.vertical, 2)
            .background(tone.opacity(0.15), in: .capsule)
    }
}
