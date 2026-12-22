import SwiftUI

/// Salir espera a que el servidor conteste, y mientras tanto se nota.
struct LogOutButton<Label: View>: View {
    let logOut: () async -> Void
    @ViewBuilder let label: (_ leaving: Bool) -> Label

    @State private var leaving = false

    var body: some View {
        Button {
            leaving = true
            _Concurrency.Task {
                await logOut()
                leaving = false
            }
        } label: {
            label(leaving)
        }
        .disabled(leaving)
        .accessibilityIdentifier("log-out")
    }
}
