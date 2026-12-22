import SwiftUI

/// Una tarea sin prioridad no dice nada.
struct PriorityLabel: View {
    let priority: String

    @ScaledMetric(relativeTo: .caption) private var dot = 6
    @Environment(\.texts) private var texts

    var body: some View {
        if let tone {
            HStack(spacing: 5) {
                Circle().frame(width: dot, height: dot)
                Text(texts["work:taskPriority.\(priority)"])
            }
            .font(.caption.weight(.medium))
            .foregroundStyle(tone)
            .padding(.horizontal, 8)
            .padding(.vertical, 2)
            .background(tone.opacity(0.15), in: .capsule)
        }
    }

    private var tone: Color? {
        switch priority {
        case "urgent": Palette.destructive
        case "high": Palette.warning
        case "normal": Palette.info
        case "low": Palette.mutedForeground
        default: nil
        }
    }
}
