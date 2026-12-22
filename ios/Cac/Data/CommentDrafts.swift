/// Un comentario a medio escribir.
struct CommentDraft: Equatable {
    let text: String
    /// Si era una nota interna. Nada si quien lo guardó no lo dijo.
    let isInternal: Bool?
}
