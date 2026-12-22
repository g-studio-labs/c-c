import SwiftUI

/// La ficha, en el orden de Android: qué es, sus propiedades, dónde quedó, lo
/// que dice, sus ficheros, sus subtareas y lo que se ha hablado.
struct TaskSections: View {
    let sheet: TaskSheet
    /// Si es la abierta en el core, que sólo baja los ficheros de ésa.
    let isLive: Bool
    let doors: TaskDoors

    @Environment(\.texts) private var texts

    var body: some View {
        Section { TaskTitle(sheet: sheet, openTask: doors.openTask).bareRow() }
        TaskProperties(sheet: sheet, openTask: doors.openTask)
        if let handoff = sheet.handoff {
            section("work:task.handoff", note: sheet.handoffSignature) { prose(handoff) }
        }
        section("work:task.description") {
            if sheet.description.isEmpty {
                Text(texts["work:task.noDescription"]).foregroundStyle(Palette.mutedForeground)
            } else {
                prose(sheet.description)
            }
        }
        if !sheet.attachments.isEmpty {
            section("work:task.attachments") { TaskFiles(files: sheet.attachments, isLive: isLive, doors: doors) }
        }
        if !sheet.subtasks.isEmpty { Subtasks(subtasks: sheet.subtasks, openTask: doors.openTask) }
        TaskThread(sheet: sheet, isLive: isLive, doors: doors)
    }

    private func section(_ title: String, note: String? = nil, @ViewBuilder content: () -> some View) -> some View {
        Section {
            content().listRowBackground(Palette.card)
        } header: {
            SectionTitle(title: texts[title], note: note)
        }
    }

    private func prose(_ source: String) -> some View {
        TaskProse(source: source, files: sheet.attachments, isLive: isLive, doors: doors)
    }
}

struct SectionTitle: View {
    let title: String
    var note: String?

    var body: some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).textCase(.uppercase)
            if let note { Text(note).font(.footnote).textCase(nil) }
        }
        .foregroundStyle(Palette.mutedForeground)
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isHeader)
    }
}

private struct TaskTitle: View {
    let sheet: TaskSheet
    let openTask: (String) -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let parent = sheet.parent, let id = sheet.parentId {
                Button {
                    openTask(id)
                } label: {
                    Label(parent, systemImage: "arrow.turn.left.up")
                        .font(.footnote)
                        .multilineTextAlignment(.leading)
                        .frame(minHeight: 44)
                        .contentShape(.rect)
                }
                .buttonStyle(.borderless)
                .accessibilityHint(texts["work:task.openParent"])
                .accessibilityIdentifier("parent")
            }
            Text(sheet.title)
                .font(.title2.bold())
                .foregroundStyle(Palette.foreground)
                .textSelection(.enabled)
                .accessibilityAddTraits(.isHeader)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .listRowInsets(EdgeInsets(top: 4, leading: 4, bottom: 4, trailing: 4))
    }
}

private struct Subtasks: View {
    let subtasks: [SheetSubtask]
    let openTask: (String) -> Void

    @Environment(\.texts) private var texts

    var body: some View {
        Section {
            ForEach(subtasks, id: \.id) { subtask in
                Button {
                    openTask(subtask.id)
                } label: {
                    row(subtask)
                }
                .accessibilityValue(subtask.done ? statusLabel(locale: texts.locale, status: "resolved") : "")
            }
            .listRowBackground(Palette.card)
        } header: {
            SectionTitle(title: "\(texts["work:task.subtasks"]) (\(subtasks.count(where: \.done))/\(subtasks.count))")
        }
    }

    private func row(_ subtask: SheetSubtask) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: subtask.done ? "checkmark.square.fill" : "square")
                .foregroundStyle(subtask.done ? Palette.success : Palette.mutedForeground)
                .accessibilityHidden(true)
            Text(subtask.title)
                .strikethrough(subtask.done)
                .foregroundStyle(subtask.done ? Palette.mutedForeground : Palette.foreground)
                .frame(maxWidth: .infinity, alignment: .leading)
            Text(verbatim: "#\(subtask.seq)").font(.footnote.monospaced()).foregroundStyle(Palette.mutedForeground)
        }
        .multilineTextAlignment(.leading)
        .contentShape(.rect)
    }
}
