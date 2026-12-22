import QuickLook
import SwiftUI

struct TaskScreen: View {
    let store: CoreStore
    let inside: Stage.Inside
    /// Si es la que se ve. La que otra tapa no le pide nada al core, que tiene una sola abierta.
    let isOnTop: Bool
    let close: () -> Void

    @State private var ask: TaskAsk
    @State private var kept: TaskSheet?
    @State private var attempt = 0
    @State private var doors: TaskDoors
    @Environment(\.texts) private var texts

    private struct Turn: Equatable {
        let isOnTop: Bool
        let attempt: Int
    }

    init(
        store: CoreStore, inside: Stage.Inside, written: String, isOnTop: Bool, open: @escaping (Route) -> Void, close: @escaping () -> Void
    ) {
        self.store = store
        self.inside = inside
        self.isOnTop = isOnTop
        self.close = close
        _ask = State(initialValue: TaskAsk(written: written))
        _doors = State(initialValue: TaskDoors(store: store, visit: inside.visit) { open(.task($0)) })
    }

    var body: some View {
        let page = TaskPage(store.task, for: ask, visit: inside.visit, kept: kept)
        List { rows(of: page) }
            .cacList()
            .listSectionSpacing(.compact)
            .contentMargins(.top, 8, for: .scrollContent)
            .accessibilityIdentifier("task")
            .refreshable { await store.refreshTask() }
            .scrollDismissesKeyboard(.interactively)
            .navigationTitle(kept?.place ?? "")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                if let reference = kept?.reference {
                    ToolbarItem(placement: .topBarTrailing) { ReferenceButton(reference: reference) }
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                if case .sheet(let sheet) = page {
                    TaskComposer(box: store.comments.box(of: inside.session.id, on: sheet.id, door: store), sheet: sheet, store: store)
                }
            }
            .quickLookPreview($doors.preview)
            .alert(problem, isPresented: hasProblem) {}
            .task(id: Turn(isOnTop: isOnTop, attempt: attempt)) { await take() }
            .onChange(of: isOnTop) { if !isOnTop { ask.answer = .pending } }
            .onChange(of: page, initial: true) { follow(page) }
    }

    @ViewBuilder private func rows(of page: TaskPage) -> some View {
        switch page {
        case .sheet(let sheet): TaskSections(sheet: sheet, isLive: true, doors: doors)
        case .stale(let sheet): TaskSections(sheet: sheet, isLive: false, doors: doors)
        case .failed(let reason): MessageRow(texts[reason], retry: { attempt += 1 })
        // El core contesta lo mismo a una que no existe y a una que no pudo preguntar.
        case .unknown: MessageRow(Text("task.gone"), retry: { attempt += 1 })
        case .loading, .deleted: SkeletonSections()
        }
    }

    private func take() async {
        ask.answer = .pending
        guard isOnTop else { return }
        let id = await store.openTask(ask.id ?? ask.written)
        guard !_Concurrency.Task.isCancelled else { return }
        ask.id = id ?? ask.id
        ask.answer = id == nil ? .unknown : .opened
    }

    private func follow(_ page: TaskPage) {
        if case .sheet(let sheet) = page { kept = sheet }
        if page == .deleted, isOnTop { close() }
    }

    private var hasProblem: Binding<Bool> {
        Binding(get: { doors.problem != nil }, set: { if !$0 { doors.problem = nil } })
    }

    private var problem: String {
        switch doors.problem {
        case .link: texts["common:last.openLinkFailed"]
        case .file: texts["work:task.errOpenFile"]
        case nil: ""
        }
    }
}

/// Cómo se la nombra en un commit. Tocarla la copia.
private struct ReferenceButton: View {
    let reference: String

    @State private var copies = 0
    @State private var justCopied = false
    @Environment(\.texts) private var texts

    var body: some View {
        Button {
            UIPasteboard.general.string = reference
            copies += 1
        } label: {
            HStack(spacing: 4) {
                Image(systemName: justCopied ? "checkmark" : "doc.on.doc").imageScale(.small)
                Text(reference).font(.footnote.monospaced())
            }
        }
        .tint(Palette.mutedForeground)
        .accessibilityLabel(Text(verbatim: "\(texts["common:admin.copy"]) \(reference)"))
        .sensoryFeedback(.success, trigger: copies)
        .task(id: copies) {
            guard copies > 0 else { return }
            justCopied = true
            try? await _Concurrency.Task.sleep(for: .seconds(1.5))
            justCopied = false
        }
    }
}
