import SwiftUI

/// El core no deja entrar con una contraseña que puso otra persona. Cambiarla
/// aquí llegará con el perfil.
struct NewPasswordScreen: View {
    let store: CoreStore

    @Environment(\.texts) private var texts

    var body: some View {
        FormCard {
            Text("newPassword.title")
                .font(.title2.bold())
                .foregroundStyle(Palette.foreground)
                .accessibilityAddTraits(.isHeader)
            Text("newPassword.lead").font(.subheadline).foregroundStyle(Palette.mutedForeground)
            ProminentButton(Text("newPassword.check"), wide: true, action: store.askAgainWhoIsIn)
            Button(texts["nav:account.logOut"], action: store.logOut).frame(maxWidth: .infinity, minHeight: 44)
        }
    }
}
