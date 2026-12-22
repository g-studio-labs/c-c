/// El comentario a medio escribir vive en el core, con quién lo lee y si va de
/// camino. Es el único sitio que lo toca.
///
/// Mandar y adjuntar van a la tarea abierta de quien está dentro. Leer un
/// fichero tarda, y al terminar pueden ser otra tarea u otra persona.
extension CoreStore: CommentDoor {
    func draft(of owner: String, on taskId: String) -> CommentDraft? {
        guard let core, core.session()?.id == owner else { return nil }
        return core.commentDraft(taskId: taskId) ?? CommentDraft(text: "", internal: false, sending: false)
    }

    func keep(_ text: String, isInternal: Bool, of owner: String, on taskId: String) {
        core?.keepCommentDraft(owner: owner, taskId: taskId, text: text, internal: isInternal)
    }

    func send(by owner: String, on taskId: String) async throws {
        try await core(of: owner).sendCommentDraft(taskId: taskId)
    }

    func attach(_ file: PickedFile, isInternal: Bool, by owner: String, on taskId: String) async throws {
        try await core(of: owner).attachToComment(taskId: taskId, fileName: file.name, bytes: file.data, internal: isInternal)
    }

    /// El core comprueba la tarea, pero cuenta con que quien pide es quien está dentro.
    private func core(of owner: String) throws -> CacCore {
        guard let core, core.session()?.id == owner else { throw CacError.SessionExpired }
        return core
    }
}
