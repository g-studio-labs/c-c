import SwiftUI

/// La organización que se mira; si hay más de una, abre la lista para cambiar.
struct OrgButton: View {
    let ready: Stage.Ready
    let choose: (String) -> Void

    @State private var choosing = false
    @Environment(\.texts) private var texts

    var body: some View {
        if let current = ready.orgs.orgs.first(where: { $0.id == ready.orgs.currentOrgId }) {
            if ready.orgs.orgs.count > 1 {
                Button {
                    choosing = true
                } label: {
                    HStack(spacing: 4) {
                        Text(current.name).font(.headline).foregroundStyle(Palette.foreground).lineLimit(1)
                        Image(systemName: "chevron.down").font(.caption.bold()).foregroundStyle(Palette.mutedForeground)
                    }
                    .frame(minHeight: 44)
                    .contentShape(.rect)
                }
                .accessibilityLabel(current.name)
                .accessibilityHint(texts["common:misc.switchOrg"])
                .accessibilityIdentifier("org")
                .sheet(isPresented: $choosing) { OrgSheet(ready: ready, choose: choose) }
            } else {
                Text(current.name).font(.headline).lineLimit(1)
            }
        }
    }
}
