import SwiftUI

/// Dónde mira «Mi trabajo»: en todo, en un espacio o en una lista.
struct ScopeSheet: View {
    let ready: Stage.Ready
    let choose: (WorkScope?) -> Void

    @State private var query = ""
    @Environment(\.texts) private var texts
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        let areas = ScopeArea.all(in: ready.tree, wholeSpace: texts["work:myWork.wholeSpace"]).matching(query)
        NavigationStack {
            List {
                if query.allSatisfy(\.isWhitespace) {
                    option(texts["work:myWork.everywhere"], scope: nil)
                }
                ForEach(areas, id: \.id) { area in
                    Section {
                        ForEach(area.places, id: \.scope.id) { option($0.label, scope: $0.scope) }
                    } header: {
                        Text(area.name).foregroundStyle(Palette.mutedForeground).textCase(nil)
                    }
                }
                if areas.isEmpty { MessageRow(phrase: texts["work:myWork.scopeNone"]) }
            }
            .cacList()
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: texts["work:myWork.scopeSearch"])
            .autocorrectionDisabled()
            .navigationTitle(texts["work:myWork.scopePicker"])
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(texts["common:action.close"], systemImage: "xmark") { dismiss() }
                }
            }
        }
    }

    private func option(_ name: String, scope: WorkScope?) -> some View {
        let now = ready.myWork.scope
        return OptionRow(name: name, isChosen: now?.kind == scope?.kind && now?.id == scope?.id) {
            choose(scope)
            dismiss()
        }
    }
}
