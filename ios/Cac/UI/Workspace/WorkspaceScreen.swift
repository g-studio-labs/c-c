import SwiftUI

struct WorkspaceScreen: View {
    let store: CoreStore
    let inside: Stage.Inside

    @Environment(\.texts) private var texts

    var body: some View {
        TabView {
            Tab(texts["nav:mobile.myWork"], systemImage: "checklist") {
                page(title: texts["work:myWork.title"]) {
                    Loaded(content: inside.content, retry: store.reopen) { MyWorkScreen(store: store, ready: $0) }
                }
            }
            Tab(texts["nav:rail.account"], systemImage: "person.crop.circle") {
                page(title: texts["nav:rail.account"]) {
                    AccountScreen(session: inside.session, logOut: store.logOut)
                }
            }
        }
    }

    private func page(title: String, @ViewBuilder content: () -> some View) -> some View {
        NavigationStack {
            content()
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .safeAreaInset(edge: .top, spacing: 0) {
                    if store.disconnected { DisconnectedNotice(reconnect: store.reopen) }
                }
                .toolbar {
                    if case .ready(let ready) = inside.content {
                        ToolbarItem(placement: .principal) { OrgButton(ready: ready, choose: store.switchOrg) }
                    }
                }
        }
    }
}
