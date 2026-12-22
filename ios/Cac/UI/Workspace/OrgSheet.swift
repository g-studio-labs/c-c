import SwiftUI

struct OrgSheet: View {
    let ready: Stage.Ready
    let choose: (String) -> Void

    @Environment(\.texts) private var texts
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List(ready.orgs.orgs, id: \.id) { org in
                let isCurrent = org.id == ready.orgs.currentOrgId
                Button {
                    if !isCurrent { choose(org.id) }
                    dismiss()
                } label: {
                    row(org, isCurrent: isCurrent)
                }
                .accessibilityAddTraits(isCurrent ? .isSelected : [])
                .listRowBackground(Palette.card)
            }
            .cacList()
            .navigationTitle(texts["common:misc.organizations"])
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(texts["common:action.close"], systemImage: "xmark") { dismiss() }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func row(_ org: Organization, isCurrent: Bool) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(org.name).foregroundStyle(Palette.foreground)
                Text(orgHint(org: org, spaces: spaces(of: org), locale: texts.locale))
                    .font(.footnote)
                    .foregroundStyle(Palette.mutedForeground)
            }
            Spacer()
            if isCurrent {
                Image(systemName: "checkmark").fontWeight(.semibold).foregroundStyle(Palette.primary).accessibilityHidden(true)
            }
        }
        .frame(minHeight: 44)
        .contentShape(.rect)
    }

    /// El árbol sólo conoce los espacios de la organización que se mira.
    private func spaces(of org: Organization) -> UInt32 {
        ready.tree.orgId == org.id ? UInt32(ready.tree.spaces.count) : 0
    }
}
