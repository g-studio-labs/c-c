import SwiftUI

/// El día viene dicho por el core: `dueAt` es una fecha guardada como instante,
/// y el calendario del teléfono la correría.
struct DueText: View {
    let due: DueLabel
    /// De una tarea terminada ya no apremia.
    let finished: Bool

    var body: some View {
        Text(due.text).fontWeight(isPressing ? .medium : nil).foregroundStyle(tone)
    }

    private var isPressing: Bool { !finished && [.overdue, .yesterday, .today].contains(due.state) }

    private var tone: Color {
        guard !finished else { return Palette.mutedForeground }
        return switch due.state {
        case .overdue, .yesterday: Palette.destructive
        case .today, .tomorrow: Palette.warning
        case .later: Palette.mutedForeground
        }
    }
}
