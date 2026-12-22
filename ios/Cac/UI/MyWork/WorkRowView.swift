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
                    .lineLimit(typeSize.isAccessibilitySize ? nil : 1)
            }
            Text(row.title)
                .foregroundStyle(row.finished ? Palette.mutedForeground : Palette.foreground)
                .lineLimit(typeSize.isAccessibilitySize ? nil : 3)
            details.font(.footnote)
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
    }

    private var details: some View {
        let layout =
            typeSize.isAccessibilitySize
            ? AnyLayout(VStackLayout(alignment: .leading, spacing: 4)) : AnyLayout(HStackLayout(spacing: 10))
        return layout {
            Text(verbatim: "#\(row.seq)").monospaced().foregroundStyle(Palette.mutedForeground)
            PriorityLabel(priority: row.priority)
            if row.finished {
                Text(statusLabel(locale: texts.locale, status: row.status)).foregroundStyle(Palette.success)
            }
            Text(row.list).foregroundStyle(Palette.mutedForeground).frame(maxWidth: .infinity, alignment: .leading)
            if let due = row.due {
                // El día viene dicho por el core: `dueAt` es una fecha guardada
                // como instante, y el calendario del teléfono la correría.
                Text(due.text).fontWeight(isPressing(due) ? .medium : nil).foregroundStyle(tone(of: due))
            }
        }
        .lineLimit(1)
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
