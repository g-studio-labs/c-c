import SwiftUI

@main
struct CacApp: App {
    @State private var store = CoreStore()
    /// Leída aquí y no en una vista, es la de todas las ventanas juntas: en un
    /// iPad, tapar una no corta el stream de la otra.
    @Environment(\.scenePhase) private var phase

    var body: some Scene {
        WindowGroup {
            RootView(store: store)
        }
        .onChange(of: phase, initial: true) { store.appIs(visible: phase != .background) }
    }
}
