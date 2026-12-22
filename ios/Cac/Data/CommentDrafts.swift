/// Un comentario a medio escribir.
struct CommentDraft: Equatable {
    let text: String
    /// Si era una nota interna. Nada si quien lo guardó no lo dijo.
    let isInternal: Bool?
}

/// El único sitio que toca los borradores del core, que todavía guardan sólo
/// el texto: quién lo iba a leer no se sabe.
extension CoreStore: CommentDoor {
    func draft(of owner: String, on taskId: String) -> CommentDraft? {
        // El core contesta lo de quien está dentro, que puede no ser ya quien mira.
        guard let core, core.session()?.id == owner else { return nil }
        return core.commentDraft(taskId: taskId).map { CommentDraft(text: $0, isInternal: nil) }
    }

    func keep(_ draft: CommentDraft, of owner: String, on taskId: String) {
        core?.keepCommentDraft(owner: owner, taskId: taskId, text: draft.text)
    }
}
