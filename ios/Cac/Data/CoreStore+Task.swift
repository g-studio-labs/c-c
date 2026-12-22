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
