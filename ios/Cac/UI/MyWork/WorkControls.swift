import SwiftUI

/// Dónde se mira, qué tareas y cuántas hay, en una fila de la lista. Con el
/// margen de los títulos de grupo: más cerca del borde, la esquina las corta.
struct WorkControls: View {
    let ready: Stage.Ready
    let count: String
    let showScope: (WorkScope?) -> Void
    let showLens: (WorkLens) -> Void

    @State private var choosingScope = false
    @Environment(\.texts) private var texts
    @Environment(\.dynamicTypeSize) private var typeSize

    private static let lenses: [(lens: WorkLens, name: String)] = [
        (.assigned, "assigned"), (.created, "created"), (.watching, "watching"), (.clients, "clients"), (.all, "all"),
    ]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            let choices =
                typeSize.isAccessibilitySize
                ? AnyLayout(VStackLayout(alignment: .leading, spacing: 0)) : AnyLayout(HStackLayout(spacing: 14))
            choices {
                scope
                // Si no caben, se corta el nombre de la lista.
                lens.layoutPriority(1)
            }
            Text(count).font(.footnote).foregroundStyle(Palette.mutedForeground)
        }
        .font(.subheadline)
        .buttonStyle(.borderless)
        .listRowInsets(EdgeInsets(top: 0, leading: 20, bottom: 6, trailing: 20))
        .bareRow()
        .sheet(isPresented: $choosingScope) { ScopeSheet(ready: ready, choose: showScope) }
    }

    private var scope: some View {
        let name = ready.myWork.scope?.name ?? texts["work:myWork.everywhere"]
        return Button {
            choosingScope = true
        } label: {
            ChoiceLabel(name: name, icon: "folder")
        }
        .accessibilityLabel(texts["work:myWork.scopePicker"])
        .accessibilityValue(name)
        .accessibilityIdentifier("scope")
    }

    private var lens: some View {
        Menu {
            Picker(texts["work:myWork.lensPicker"], selection: Binding(get: { ready.myWork.lens }, set: { showLens($0) })) {
                ForEach(Self.lenses, id: \.lens) { Text(name(of: $0.lens)) }
            }
            .pickerStyle(.inline)
        } label: {
            ChoiceLabel(name: name(of: ready.myWork.lens)).fontWeight(.semibold)
        }
        .accessibilityLabel(texts["work:myWork.lensPicker"])
        .accessibilityValue(name(of: ready.myWork.lens))
        .accessibilityIdentifier("lens")
    }

    private func name(of lens: WorkLens) -> String {
        Self.lenses.first { $0.lens == lens }.map { texts["work:myWork.lens.\($0.name)"] } ?? ""
    }
}

/// Una elección que se lee como un rótulo y no como un campo.
private struct ChoiceLabel: View {
    let name: String
    var icon: String?

    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        HStack(spacing: 5) {
            if let icon { Image(systemName: icon).foregroundStyle(Palette.mutedForeground) }
            Text(name)
                .foregroundStyle(Palette.foreground)
                .multilineTextAlignment(.leading)
                .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
            Image(systemName: "chevron.down").font(.caption2.bold()).foregroundStyle(Palette.mutedForeground)
        }
        .frame(minHeight: 44)
        .contentShape(.rect)
    }
}
