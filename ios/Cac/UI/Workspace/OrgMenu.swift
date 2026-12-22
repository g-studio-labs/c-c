import SwiftUI

/// La organización que se mira; si hay más de una, se cambia desde aquí.
struct OrgMenu: View {
    let orgs: OrgsState
    let choose: (String) -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        if let current = orgs.orgs.first(where: { $0.id == orgs.currentOrgId }) {
            if orgs.orgs.count > 1 {
                Menu {
                    Picker(texts["common:misc.switchOrg"], selection: Binding(get: { current.id }, set: { choose($0) })) {
                        ForEach(orgs.orgs, id: \.id) { Text($0.name) }
                    }
                    .pickerStyle(.inline)
                } label: {
                    HStack(spacing: 4) {
                        name(of: current)
                        Image(systemName: "chevron.down").font(.caption2.bold()).foregroundStyle(Palette.mutedForeground)
                    }
                }
                .accessibilityLabel(current.name)
                .accessibilityHint(texts["common:misc.switchOrg"])
                .accessibilityIdentifier("org")
            } else {
                name(of: current).padding(.horizontal, 6)
            }
        }
    }

    /// Con su ancho y un tope: sin pedirlo, la barra deja un texto suelto en el
    /// hueco de un icono; sin tope, uno largo echa los botones a un menú «…».
    private func name(of org: Organization) -> some View {
        Text(org.name)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(Palette.foreground)
            .lineLimit(1)
            .frame(maxWidth: 200)
            .fixedSize()
    }
}
