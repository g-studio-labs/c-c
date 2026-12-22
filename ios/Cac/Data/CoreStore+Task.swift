import Foundation

extension CacCore: TaskOpening {
    var openTaskId: String? { taskView(locale: .en).taskId }

    func isReading(_ id: String) -> Bool {
        let view = taskView(locale: .en)
        return view.taskId == id && view.sheet != nil
    }
}

/// La tarea abierta.
extension CoreStore {
    /// Contesta su id, o nada si no hay ninguna que se llame así.
    func openTask(_ written: String) async -> String? {
        guard let core else { return nil }
        let id = await turn.open(written, in: core)
        // Lo que se pinte a partir de aquí ya es de después de abrirla.
        read()
        return id
    }

    func closeTask() {
        if let core { turn.close(in: core) }
    }

    func refreshTask() async { await core?.refreshTask() }

    func linkedTaskFile(_ href: String) -> String? { core?.linkedTaskFile(href: href) }
    func linkTarget(_ href: String) -> AppLink { core?.linkTarget(href: href) ?? .unopenable }
    func webAddress(_ href: String) -> String? { core?.webAddress(href: href) }

    /// Un fichero de la tarea abierta, en el teléfono. Se baja una vez.
    func taskFile(_ id: String, named name: String, visit: UInt64) async throws -> URL {
        if let kept = await files.find(id: id, name: name, visit: visit) { return kept }
        guard let core else { throw SharedFiles.NotTheirs() }
        return try await files.keep(core.taskFile(attachmentId: id), id: id, name: name, visit: visit)
    }
}

/// Comentar y adjuntar van a la tarea abierta de quien está dentro. Leer un
/// fichero tarda, y al terminar pueden ser otra tarea u otra persona.
extension CoreStore {
    func comment(_ body: String, isInternal: Bool, by owner: String, on taskId: String) async throws {
        try await core(of: owner, on: taskId).addTaskComment(body: body, internal: isInternal)
    }

    func attach(_ file: PickedFile, by owner: String, on taskId: String) async throws -> String? {
        try await core(of: owner, on: taskId).attachToTask(fileName: file.name, bytes: file.data)
    }

    func mentions(for text: String, at cursor: Int, isInternal: Bool) -> [MentionPerson] {
        core?.taskMentions(text: text, cursor: UInt32(cursor), internal: isInternal) ?? []
    }

    func mention(_ person: MentionPerson, in text: String, at cursor: Int) -> MentionEdit? {
        core?.mentionIn(text: text, cursor: UInt32(cursor), person: person)
    }

    func chips(in text: String) -> [ComposerChip] { core?.composerChips(text: text) ?? [] }

    private func core(of owner: String, on taskId: String) throws -> CacCore {
        guard let core, core.session()?.id == owner, core.openTaskId == taskId else {
            throw CacError.Server(status: 0, code: "no-task-open", phrase: "")
        }
        return core
    }
}
