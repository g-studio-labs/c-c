import PhotosUI
import SwiftUI

/// La caja de comentar, fija debajo de la tarea: en la web va en medio de la
/// página, y en un teléfono eso son varias pantallas más abajo.
struct TaskComposer: View {
    let sheet: TaskSheet
    let store: CoreStore

    @State private var box: CommentBox
    @State private var pickingPhoto = false
    @State private var pickingFile = false
    @State private var photo: PhotosPickerItem?
    @Environment(\.texts) private var texts

    init(owner: String, sheet: TaskSheet, store: CoreStore) {
        self.sheet = sheet
        self.store = store
        _box = State(initialValue: CommentBox(owner: owner, taskId: sheet.id, door: store))
    }

    private var isInternal: Bool { sheet.clientReads && box.isInternal }

    var body: some View {
        VStack(spacing: 0) {
            Divider()
            MentionList(people: offered, choose: box.mention)
            if let problem = box.problem { notice(problem, tone: Palette.destructive) }
            if !box.text.isEmpty,
                commentReachesNoOne(clientReads: sheet.clientReads, noReporter: sheet.noReporter, internal: box.isInternal)
            {
                notice(texts["common:crash.noReporter"], tone: Palette.warning)
            }
            if sheet.clientReads { audience }
            HStack(alignment: .bottom, spacing: 4) {
                attach
                field
                send
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 6)
        }
        .background(.bar)
        .onChange(of: store.notices) { box.read() }
        .photosPicker(
            isPresented: $pickingPhoto, selection: $photo, matching: .any(of: [.images, .videos]),
            // Lo que hace un iPhone (HEIC) no se ve en la web.
            preferredItemEncoding: .compatible
        )
        .fileImporter(isPresented: $pickingFile, allowedContentTypes: [.data]) { picked in
            upload { try await PickedFile.read(picked.get()) }
        }
        .onChange(of: photo) { _, picked in
            guard let picked else { return }
            photo = nil
            upload { try await picked.loadTransferable(type: PickedFile.self) }
        }
    }

    private var offered: [MentionPerson] {
        box.cursor.map { store.mentions(for: box.text, at: $0, isInternal: isInternal) } ?? []
    }

    private func upload(_ pick: @escaping () async throws -> PickedFile?) {
        _Concurrency.Task {
            await box.attach(texts: texts) {
                guard let file = try await pick() else { throw CocoaError(.fileReadUnknown) }
                return file
            }
        }
    }

    private func notice(_ phrase: String, tone: Color) -> some View {
        Text(phrase)
            .font(.footnote)
            .foregroundStyle(Palette.foreground)
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 16)
            .padding(.vertical, 8)
            .background(tone.opacity(0.12))
    }

    private var audience: some View {
        Toggle(isOn: Binding(get: { box.isInternal }, set: { box.setInternal($0) })) {
            VStack(alignment: .leading, spacing: 0) {
                Text(texts["work:task.internalNote"]).font(.subheadline.weight(.medium)).foregroundStyle(Palette.foreground)
                Text(texts[box.isInternal ? "work:task.onlyTeamWillSee" : "work:task.theClientReads"])
                    .font(.footnote)
                    .foregroundStyle(Palette.mutedForeground)
            }
        }
        .tint(Palette.primary)
        .padding(.horizontal, 16)
        .padding(.vertical, 6)
        .accessibilityIdentifier("internal")
    }

    private var attach: some View {
        Menu {
            Button {
                pickingPhoto = true
            } label: {
                Label("attach.photo", systemImage: "photo")
            }
            Button {
                pickingFile = true
            } label: {
                Label("attach.file", systemImage: "doc")
            }
        } label: {
            Group {
                if box.isAttaching { ProgressView() } else { Image(systemName: "paperclip").foregroundStyle(Palette.mutedForeground) }
            }
            .frame(width: 44, height: 44)
            .contentShape(.rect)
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .disabled(box.isAttaching)
        .accessibilityLabel(texts["common:editor.attachFile"])
        .accessibilityIdentifier("attach")
    }

    private var field: some View {
        let hint = texts["common:feedback.commentPlaceholder"]
        return ComposerField(text: box.text, cursor: box.cursor, chips: store.chips(in: box.text), label: hint, onWrite: box.write)
            .overlay(alignment: .topLeading) {
                if box.text.isEmpty {
                    Text(hint)
                        .foregroundStyle(Palette.mutedForeground)
                        .lineLimit(1)
                        .minimumScaleFactor(0.5)
                        .padding(.vertical, 10)
                        .allowsHitTesting(false)
                        .accessibilityHidden(true)
                }
            }
            .padding(.horizontal, 12)
            .background(Palette.background, in: .rect(cornerRadius: 12))
            .overlay { RoundedRectangle(cornerRadius: 12).strokeBorder(Palette.borderStrong) }
    }

    private var send: some View {
        Button {
            _Concurrency.Task { await box.send(texts: texts) }
        } label: {
            Group {
                if box.isSending { ProgressView() } else { Image(systemName: "arrow.up.circle.fill").font(.title) }
            }
            .frame(width: 44, height: 44)
            .contentShape(.rect)
        }
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
        .disabled(!box.saysSomething || box.isSending)
        .accessibilityLabel(texts[isInternal ? "work:task.commentInternally" : "work:task.comment"])
        .accessibilityIdentifier("send")
    }
}

/// A quién se puede nombrar con lo que se lleva escrito.
private struct MentionList: View {
    let people: [MentionPerson]
    let choose: (MentionPerson) -> Void

    @ScaledMetric(relativeTo: .body) private var rowHeight = 44

    var body: some View {
        if !people.isEmpty {
            ScrollView {
                LazyVStack(spacing: 0) {
                    ForEach(people, id: \.id) { person in
                        Button {
                            choose(person)
                        } label: {
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text(person.name).foregroundStyle(Palette.foreground)
                                Text(verbatim: "@\(person.username)").font(.footnote).foregroundStyle(Palette.mutedForeground)
                            }
                            .padding(.horizontal, 16)
                            .frame(maxWidth: .infinity, minHeight: rowHeight, alignment: .leading)
                            .contentShape(.rect)
                        }
                        .accessibilityIdentifier("mention-\(person.username)")
                    }
                }
            }
            .scrollBounceBehavior(.basedOnSize)
            .frame(height: min(CGFloat(people.count), 4) * rowHeight)
            Divider()
        }
    }
}
