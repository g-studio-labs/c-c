import SwiftUI

/// «Mi trabajo» y lo que se abre desde ahí. En un teléfono una pantalla tapa a
/// la otra; donde hay ancho, la lista se queda al lado.
struct WorkPlace: View {
    let store: CoreStore
    let inside: Stage.Inside

    /// Aquí y no en la lista, para que girar un teléfono grande no los pierda.
    @State private var path: [Route] = []
    @State private var query = ""
    @State private var columns = NavigationSplitViewVisibility.all
    @Environment(\.texts) private var texts
    @Environment(\.horizontalSizeClass) private var width

    var body: some View {
        Group {
            if width == .regular { sideBySide } else { stacked }
        }
        .onChange(of: path.isEmpty) { _, nobodyReads in
            if nobodyReads { store.closeTask() }
        }
    }

    private var stacked: some View {
        NavigationStack(path: $path) {
            list(chosen: nil, open: open)
                .navigationDestination(for: Route.self) { screen($0).toolbar(.hidden, for: .tabBar) }
        }
    }

    private var sideBySide: some View {
        NavigationSplitView(columnVisibility: $columns) {
            list(chosen: path.first) { path = [$0] }.navigationSplitViewColumnWidth(min: 320, ideal: 380)
                // Si no, la franja de las pestañas sale con el fondo del sistema.
                .containerBackground(Palette.background, for: .navigationSplitView)
        } detail: {
            NavigationStack(path: Binding(get: { Array(path.dropFirst()) }, set: { path = path.prefix(1) + $0 })) {
                Group {
                    if let first = path.first {
                        screen(first).id(first)
                    } else {
                        Image(systemName: "tray").font(.largeTitle).foregroundStyle(Palette.mutedSoft).accessibilityHidden(true)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(Palette.background)
                .navigationDestination(for: Route.self) { screen($0) }
            }
        }
        .navigationSplitViewStyle(.balanced)
    }

    private func list(chosen: Route?, open: @escaping (Route) -> Void) -> some View {
        Loaded(content: inside.content, retry: store.reopen) {
            MyWorkScreen(store: store, ready: $0, query: $query, chosen: chosen, open: open)
        }
        .navigationTitle(texts["work:myWork.title"])
    }

    private func screen(_ route: Route) -> some View {
        Loaded(content: inside.content, retry: store.reopen) { _ in
            switch route {
            case .task(let written):
                TaskScreen(store: store, inside: inside, written: written, isOnTop: path.last == route, open: open) {
                    path.removeAll { $0 == route }
                }
            }
        }
    }

    private func open(_ route: Route) {
        if path.last != route { path.append(route) }
    }
}
