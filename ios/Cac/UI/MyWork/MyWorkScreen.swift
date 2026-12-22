import SwiftUI

struct MyWorkScreen: View {
    let store: CoreStore
    let ready: Stage.Ready

    @State private var content: WorkContent?
    @Environment(\.texts) private var texts

    /// De qué depende lo que dice la lista: la organización decide qué es «hoy»,
    /// y el árbol el orden de los espacios.
    private struct Source: Equatable {
        let ready: Stage.Ready
        let locale: Locale
    }

    var body: some View {
        VStack(spacing: 0) {
            LensBar(lens: ready.myWork.lens, showsFinished: ready.myWork.includeClosed, show: store.show, showFinished: store.showFinished)
                // Pegado a la barra de navegación, un `ScrollView` se mete debajo de ella.
                .padding(.top, 4)
            List { rows }
                .cacList()
                .contentMargins(.top, 8, for: .scrollContent)
                .refreshable { await store.reloadMyWork() }
                .accessibilityIdentifier("work-list")
        }
        .background(Palette.background)
        .task(id: Source(ready: ready, locale: texts.locale)) {
            let next = await store.workContent(locale: texts.locale)
            // Otra más nueva ya está en camino: ésta la pisaría si llega después.
            if !_Concurrency.Task.isCancelled { content = next }
        }
    }

    @ViewBuilder private var rows: some View {
        let work = ready.myWork
        if let content, !content.groups.isEmpty {
            WorkSections(groups: content.groups)
        } else if let content, work.error != nil {
            MessageRow(phrase: texts[content.emptyReason], retry: store.reopen)
        } else if content != nil, ready.orgs.currentOrgId == nil {
            MessageRow(phrase: texts["common:misc.noOrgsYet"])
        } else if let content, !work.loading, work.loadedKey != nil {
            MessageRow(phrase: texts[content.emptyReason])
        } else {
            SkeletonSections()
        }
    }
}
