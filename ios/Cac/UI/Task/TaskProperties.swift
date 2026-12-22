import SwiftUI

/// Lo que la web lleva en su riel, que en un teléfono cae al final de la
/// página: aquí va lo primero.
struct TaskProperties: View {
    let sheet: TaskSheet
    let openTask: (String) -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        Section {
            property("work:task.status", icon: "circle.dotted") { Text(sheet.statusName).pill(statusTone) }
            property("work:board.priority", icon: "flag") {
                if sheet.priority == "none" { unset } else { PriorityLabel(priority: sheet.priority) }
            }
            property("work:task.due", icon: "calendar") {
                if let due = sheet.due { DueText(due: due, finished: isFinished) } else { unset }
            }
            property("work:task.assignees", icon: "person.2") {
                if sheet.assignees.isEmpty {
                    unset
                } else {
                    chips { ForEach(Array(sheet.assignees.enumerated()), id: \.offset) { Chip(name: $1) } }
                }
            }
            if !sheet.tags.isEmpty {
                property("work:task.tags", icon: "tag") {
                    chips { ForEach(sheet.tags, id: \.name) { Chip(name: $0.name, dot: Color(tag: $0.color)) } }
                }
            }
            if !sheet.blockers.isEmpty {
                property("work:task.blockedBy", icon: "link") { blockers }
            }
        }
        .listRowBackground(Palette.card)
    }

    private var blockers: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(sheet.blockers, id: \.id) { blocker in
                Button {
                    openTask(blocker.id)
                } label: {
                    VStack(alignment: .leading, spacing: 2) {
                        Text(blocker.label).font(.footnote.monospaced()).foregroundStyle(Palette.mutedForeground)
                        Text(blocker.title)
                            .strikethrough(blocker.done)
                            .foregroundStyle(blocker.done ? Palette.mutedForeground : Palette.foreground)
                    }
                    .multilineTextAlignment(.leading)
                    .padding(.vertical, 4)
                    .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                    .contentShape(.rect)
                }
                .buttonStyle(.borderless)
            }
        }
    }

    private func property(_ name: String, icon: String, @ViewBuilder value: () -> some View) -> some View {
        PropertyRow(name: texts[name], icon: icon, value: value())
    }

    private func chips(@ViewBuilder _ content: () -> some View) -> some View {
        FlowLayout { content() }
    }

    private var unset: some View {
        Text(verbatim: "—").foregroundStyle(Palette.mutedForeground)
    }

    private var isFinished: Bool { sheet.status == .done || sheet.status == .closed }

    /// El del tema: el que manda el servidor no cambia entre claro y oscuro.
    private var statusTone: Color {
        switch sheet.status {
        case .open: Palette.statusOpen
        case .inProgress: Palette.statusProgress
        case .done: Palette.statusDone
        case .closed: Palette.statusClosed
        case nil: Palette.mutedForeground
        }
    }
}

private struct PropertyRow<Value: View>: View {
    let name: String
    let icon: String
    let value: Value

    @ScaledMetric(relativeTo: .subheadline) private var nameWidth = 124
    @ScaledMetric(relativeTo: .subheadline) private var iconWidth = 20
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 6)) : AnyLayout(HStackLayout(alignment: .firstTextBaseline, spacing: 8))
        layout {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                Image(systemName: icon).imageScale(.small).frame(width: iconWidth).accessibilityHidden(true)
                Text(name)
            }
            .foregroundStyle(Palette.mutedForeground)
            .frame(width: typeSize.isAccessibilitySize ? nil : nameWidth, alignment: .leading)
            value.frame(maxWidth: .infinity, alignment: .leading)
        }
        .font(.subheadline)
        .accessibilityElement(children: .contain)
    }
}

private struct Chip: View {
    let name: String
    var dot: Color?

    @ScaledMetric(relativeTo: .caption) private var dotSize = 8

    var body: some View {
        HStack(spacing: 6) {
            if let dot { Circle().fill(dot).frame(width: dotSize, height: dotSize) }
            Text(name)
        }
        .font(.caption.weight(.medium))
        .foregroundStyle(Palette.foreground)
        .padding(.horizontal, 10)
        .padding(.vertical, 3)
        .background(Palette.muted, in: .capsule)
    }
}

extension Color {
    /// `#RRGGBB`, como lo guarda el servidor; con otra cosa, el que pone la web.
    fileprivate init(tag hex: String) {
        let digits = hex.trimmingPrefix("#")
        let value = (digits.count == 6 ? UInt32(digits, radix: 16) : nil) ?? 0x8B5CF6
        self.init(light: value << 8 | 0xFF, dark: value << 8 | 0xFF)
    }
}
