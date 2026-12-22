import SwiftUI

struct WorkspaceScreen: View {
    let store: CoreStore
    let inside: Stage.Inside

    @Environment(\.texts) private var texts

    var body: some View {
        // Encima de todo y no dentro de cada pantalla: con un título grande, lo que
        // se mete bajo la barra lo hace desaparecer.
        VStack(spacing: 0) {
            if store.disconnected { DisconnectedNotice(reconnect: store.reopen) }
            TabView {
                Tab(texts["nav:mobile.myWork"], systemImage: "tray") {
                    WorkPlace(store: store, inside: inside)
                }
                Tab(texts["nav:mobile.more"], systemImage: "ellipsis") {
                    NavigationStack {
                        MoreScreen(inside: inside, switchOrg: store.switchOrg, logOut: store.logOut)
                            .navigationTitle(texts["nav:mobile.more"])
                    }
                }
            }
        }
        // Aquí y no en el aviso: así se dice también si ya estaba puesto al entrar.
        .onChange(of: store.disconnected, initial: true) { _, disconnected in
            if disconnected { AccessibilityNotification.Announcement(texts["common:last.connectionProblems"]).post() }
        }
    }
}
