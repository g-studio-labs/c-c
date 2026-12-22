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
            LogOutButton(logOut: store.logOut) { leaving in
                Group {
                    if leaving { ProgressView() } else { Text(texts["nav:account.logOut"]) }
                }
                .frame(maxWidth: .infinity, minHeight: 44)
                // Con la rueda sola, VoiceOver no diría qué botón es.
                .accessibilityLabel(texts["nav:account.logOut"])
            }
        }
    }
}
