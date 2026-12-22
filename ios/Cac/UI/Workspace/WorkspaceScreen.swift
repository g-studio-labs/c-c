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
                    page(title: texts["work:myWork.title"]) {
                        Loaded(content: inside.content, retry: store.reopen) { MyWorkScreen(store: store, ready: $0) }
                    }
                }
                Tab(texts["nav:mobile.more"], systemImage: "ellipsis") {
                    page(title: texts["nav:mobile.more"]) {
                        MoreScreen(inside: inside, switchOrg: store.switchOrg, logOut: store.logOut)
                    }
                }
            }
        }
        // Aquí y no en el aviso: así se dice también si ya estaba puesto al entrar.
        .onChange(of: store.disconnected, initial: true) { _, disconnected in
            if disconnected { AccessibilityNotification.Announcement(texts["common:last.connectionProblems"]).post() }
        }
    }

    private func page(title: String, @ViewBuilder content: () -> some View) -> some View {
        NavigationStack {
            content().navigationTitle(title)
        }
    }
}
