import SwiftUI

/// Lo que se ha hablado, lo que anotaron los agentes y lo que apuntó el
/// servidor, cada cosa aparte.
struct TaskThread: View {
    let sheet: TaskSheet
    let isLive: Bool
    let doors: TaskDoors

    private enum Part: Hashable { case talk, notes, activity }

    @State private var chosen = Part.talk
    @Environment(\.texts) private var texts

    var body: some View {
        let parts = parts
        let shown = parts.contains(chosen) ? chosen : .talk
        Section {
            switch shown {
            case .talk: comments(sheet.talk)
            case .notes:
                Text(texts["work:task.thread.agentNotesHint"]).font(.footnote).foregroundStyle(Palette.mutedForeground).bareRow()
                comments(sheet.notes)
            case .activity: activity
            }
        } header: {
            if parts.count > 1 {
                tabs(parts, shown: shown).textCase(nil).listRowInsets(EdgeInsets(top: 8, leading: 0, bottom: 8, trailing: 0))
            } else {
                SectionTitle(title: name(of: .talk))
            }
        } footer: {
            Text(sheet.updated).foregroundStyle(Palette.mutedForeground).padding(.top, 8)
        }
    }

    private var parts: [Part] {
        [.talk] + (sheet.notes.isEmpty ? [] : [.notes]) + (sheet.activity.isEmpty ? [] : [.activity])
    }

    /// En una fila que se desliza: tres nombres no caben en español ni con la letra grande.
    private func tabs(_ parts: [Part], shown: Part) -> some View {
        ScrollView(.horizontal) {
            HStack(spacing: 20) {
                ForEach(parts, id: \.self) { part in
                    Button {
                        chosen = part
                    } label: {
                        Text(name(of: part))
                            .font(.subheadline.weight(.semibold))
                            .foregroundStyle(part == shown ? Palette.foreground : Palette.mutedForeground)
                            .frame(minHeight: 44)
                            .overlay(alignment: .bottom) {
                                if part == shown { Capsule().fill(Palette.primary).frame(height: 2) }
                            }
                            .contentShape(.rect)
                    }
                    .accessibilityAddTraits(part == shown ? .isSelected : [])
                }
            }
            .padding(.horizontal, 20)
        }
        .buttonStyle(.plain)
        .scrollIndicators(.hidden)
        .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
        .accessibilityIdentifier("thread")
    }

    private func name(of part: Part) -> String {
        switch part {
        case .talk: "\(texts["work:task.thread.talk"]) (\(sheet.talk.count))"
        case .notes: "\(texts["work:task.thread.agentNotes"]) (\(sheet.notes.count))"
        case .activity: texts["work:task.activity"]
        }
    }

    private func comments(_ comments: [SheetComment]) -> some View {
        ForEach(comments, id: \.id) { comment in
            CommentRow(comment: comment) {
                TaskProse(source: comment.body, files: sheet.attachments, isLive: isLive, doors: doors)
            }
        }
        .listRowBackground(Palette.card)
    }

    private var activity: some View {
        ForEach(sheet.activity, id: \.id) { line in
            VStack(alignment: .leading, spacing: 2) {
                Text([line.author, line.when].compactMap(\.self).joined(separator: " · "))
                    .font(.footnote)
                    .foregroundStyle(Palette.mutedForeground)
                Text(line.body).font(.subheadline).foregroundStyle(Palette.foreground)
            }
            .accessibilityElement(children: .combine)
        }
        .listRowBackground(Palette.card)
    }
}

private struct CommentRow<Words: View>: View {
    let comment: SheetComment
    @ViewBuilder let words: Words

    @Environment(\.texts) private var texts

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    if comment.agent {
                        Image(systemName: "cpu").imageScale(.small).foregroundStyle(Palette.mutedForeground).accessibilityLabel(
                            comment.agentOf ?? "")
                    }
                    Text(comment.author).font(.subheadline.weight(.semibold)).foregroundStyle(Palette.foreground)
                }
                Text(details).font(.footnote).foregroundStyle(Palette.mutedForeground)
            }
            .accessibilityElement(children: .combine)
            words
        }
        .padding(.vertical, 4)
    }

    private var details: String {
        [comment.when, comment.edited ? texts["work:task.edited"] : nil, comment.audience.map { texts[$0] }]
            .compactMap(\.self)
            .joined(separator: " · ")
    }
}
