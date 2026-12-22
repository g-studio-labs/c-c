import SwiftUI

struct WorkRowView: View {
    let row: WorkRow

    @Environment(\.texts) private var texts
    @Environment(\.dynamicTypeSize) private var typeSize

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if let parent = row.parent {
                Text(parent)
                    .font(.footnote)
                    .foregroundStyle(Palette.mutedForeground)
                    .lineLimit(isHuge ? nil : 1)
            }
            heading
            details.font(.footnote)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var heading: some View {
        line(or: HStackLayout(alignment: .firstTextBaseline, spacing: 10)) {
            Text(row.title)
                .foregroundStyle(row.finished ? Palette.mutedForeground : Palette.foreground)
                .lineLimit(isHuge ? nil : 3)
                .frame(maxWidth: .infinity, alignment: .leading)
            if let due = row.due {
                // El día viene dicho por el core: `dueAt` es una fecha guardada
                // como instante, y el calendario del teléfono la correría.
                Text(due.text)
                    .font(.footnote)
                    .fontWeight(isPressing(due) ? .medium : nil)
                    .foregroundStyle(tone(of: due))
                    .fixedSize(horizontal: !isHuge, vertical: false)
            }
        }
    }

    private var details: some View {
        line(or: HStackLayout(spacing: 8)) {
            Group {
                Text(verbatim: "#\(row.seq)").monospaced().foregroundStyle(Palette.mutedForeground)
                PriorityLabel(priority: row.priority)
            }
            .fixedSize(horizontal: !isHuge, vertical: false)
            if row.finished {
                Text(statusLabel(locale: texts.locale, status: row.status)).foregroundStyle(Palette.success)
            }
            Text(row.list).foregroundStyle(Palette.mutedForeground).frame(maxWidth: .infinity, alignment: isHuge ? .leading : .trailing)
        }
        .lineLimit(isHuge ? nil : 1)
    }

    /// Con la letra de accesibilidad no cabe nada al lado de nada, y nada se corta.
    private var isHuge: Bool { typeSize.isAccessibilitySize }

    private func line(or usual: HStackLayout, @ViewBuilder _ content: () -> some View) -> some View {
        let layout = isHuge ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(usual)
        return layout { content() }
    }

    private func isPressing(_ due: DueLabel) -> Bool {
        !row.finished && [.overdue, .yesterday, .today].contains(due.state)
    }

    private func tone(of due: DueLabel) -> Color {
        guard !row.finished else { return Palette.mutedForeground }
        return switch due.state {
        case .overdue, .yesterday: Palette.destructive
        case .today, .tomorrow: Palette.warning
        case .later: Palette.mutedForeground
        }
    }
}
