import SwiftUI

struct RootView: View {
    let store: CoreStore

    var body: some View {
        ZStack {
            Palette.background.ignoresSafeArea()
            switch store.stage {
            case .starting: ProgressView()
            case .locked: LockedScreen(retry: store.start)
            case .signIn: SignInScreen(store: store)
            case .newPassword: NewPasswordScreen(store: store)
            // Lo que las pantallas recuerdan es de esta visita.
            case .inside(let inside): WorkspaceScreen(store: store, inside: inside).id(inside.visit)
            }
        }
        .tint(Palette.primary)
        .environment(\.texts, texts)
        // Los textos propios de iOS, en el mismo idioma que los del catálogo.
        .environment(\.locale, Foundation.Locale(identifier: localeTag(locale: texts.locale)))
        .task { store.start() }
    }

    private var texts: Texts {
        Texts(locale: pickLocale(preferred: store.stage.session?.locale, system: Foundation.Locale.preferredLanguages.first))
    }
}
