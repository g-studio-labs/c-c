import SwiftUI

/// Todo destino que necesite el espacio va aquí dentro: mientras carga, y cuando
/// no se pudo, no hay pantalla que llenar.
struct Loaded<Screen: View>: View {
    let content: Stage.Content
    let retry: () -> Void
    @ViewBuilder let screen: (Stage.Ready) -> Screen

    @Environment(\.texts) private var texts

    var body: some View {
        switch content {
        case .opening: List { SkeletonSections() }.cacList()
        case .failed: List { MessageRow(phrase: texts["common:last.requestsFailing"], retry: retry) }.cacList()
        case .ready(let ready): screen(ready)
        }
    }
}
