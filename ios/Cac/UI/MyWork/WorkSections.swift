import SwiftUI

struct WorkSections: View {
    let groups: [WorkGroup]
    /// La que se lee al lado, donde hay sitio para las dos.
    let chosen: Route?
    let open: (Route) -> Void

    var body: some View {
        ForEach(groups, id: \.spaceId) { group in
            Section {
                ForEach(group.rows, id: \.id) { row in
                    let route = Route.task(row.id)
                    Button {
                        open(route)
                    } label: {
                        WorkRowView(row: row).contentShape(.rect)
                    }
                    .accessibilityAddTraits(route == chosen ? .isSelected : [])
                    .listRowBackground(route == chosen ? Palette.sidebarAccent : Palette.card)
                }
            } header: {
                Text(verbatim: "\(group.name) · \(group.rows.count)").foregroundStyle(Palette.mutedForeground).textCase(.uppercase)
            }
        }
    }
}
