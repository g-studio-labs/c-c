import SwiftUI

extension View {
    /// Una lista con los colores de cac en vez de los del sistema.
    func cacList() -> some View {
        listStyle(.insetGrouped).scrollContentBackground(.hidden).background(Palette.background)
    }

    /// Una fila que no es una tarjeta: un aviso o una barra dentro de la lista.
    func bareRow() -> some View {
        listRowBackground(Color.clear).listRowSeparator(.hidden)
    }
}
