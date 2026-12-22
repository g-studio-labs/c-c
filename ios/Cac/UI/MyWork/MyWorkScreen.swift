import SwiftUI

struct MyWorkScreen: View {
    let store: CoreStore
    let ready: Stage.Ready
    @Binding var query: String
    let chosen: Route?
    let open: (Route) -> Void

    @State private var reader = WorkReader()
    @Environment(\.texts) private var texts

    /// De qué depende lo que dice la lista: la organización decide qué es «hoy»,
    /// y el árbol el orden de los espacios.
    private struct Source: Equatable {
        let ready: Stage.Ready
        let query: String
        let locale: Locale
    }

    var body: some View {
        let listing = WorkListing(reader.content)
        List {
            WorkControls(ready: ready, count: count(in: listing), showScope: store.showScope, showLens: store.showLens)
            rows(of: listing)
        }
        .cacList()
        .listSectionSpacing(.compact)
        .contentMargins(.top, 8, for: .scrollContent)
        .refreshable { await store.reloadMyWork() }
        .accessibilityIdentifier("work-list")
        .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: texts["work:board.filter.search"])
        .autocorrectionDisabled()
        .textInputAutocapitalization(.never)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) { OrgMenu(orgs: ready.orgs, choose: store.switchOrg) }
            ToolbarItem(placement: .topBarTrailing) { finishedToggle }
        }
        .task(id: Source(ready: ready, query: query, locale: texts.locale)) {
            await reader.update { await store.workContent(of: ready, query: query, locale: texts.locale) }
        }
    }

    @ViewBuilder private func rows(of listing: WorkListing) -> some View {
        switch listing {
        case .loading: SkeletonSections()
        case .groups(let groups): WorkSections(groups: groups, chosen: chosen, open: open)
        case .noMatch: MessageRow(texts["work:board.filter.noMatch"])
        case .failed(let reason): MessageRow(texts[reason], retry: store.reopen)
        case .noOrganization: MessageRow(texts["common:misc.noOrgsYet"])
        case .empty(let reason): MessageRow(texts[reason])
        }
    }

    /// De lo que falló no se dice nada: un cero sería mentira.
    private func count(in listing: WorkListing) -> String {
        switch listing {
        case .failed, .noOrganization: return ""
        case .groups(let groups) where reader.content?.ready.myWork.loading == false:
            return texts.count("work:myWork.visible", groups.reduce(0) { $0 + $1.rows.count })
        case .noMatch, .empty: return texts.count("work:myWork.visible", 0)
        case .loading, .groups: return "…"
        }
    }

    private var finishedToggle: some View {
        let isOn = ready.myWork.includeClosed
        return Toggle(isOn: Binding(get: { isOn }, set: { store.showFinished($0) })) {
            Label(texts["work:myWork.showFinished"], systemImage: isOn ? "eye" : "eye.slash")
        }
        .accessibilityIdentifier("show-finished")
    }
}
