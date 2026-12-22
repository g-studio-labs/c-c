import SwiftUI

struct WorkSections: View {
    let groups: [WorkGroup]

    var body: some View {
        ForEach(groups, id: \.spaceId) { group in
            Section {
                ForEach(group.rows, id: \.id) { WorkRowView(row: $0) }
            } header: {
                Text(verbatim: "\(group.name) · \(group.rows.count)").foregroundStyle(Palette.mutedForeground).textCase(.uppercase)
            }
            .listRowBackground(Palette.card)
        }
    }
}
