@testable import Cac

/// Un core de papel: guarda lo que se le da, y contesta cuando la prueba quiere.
@MainActor
final class PaperDoor: CommentDoor {
    struct Sent: Equatable {
        let body: String
        let isInternal: Bool
        let owner: String
        let taskId: String
    }

    var drafts: [String: CommentDraft] = [:]
    var answer: @MainActor () async throws -> Void = {}
    var citation: String? = "[a](b)"
    private(set) var sent: [Sent] = []
    private let core: CacCore?

    init(core: CacCore? = nil) {
        self.core = core
    }

    func draft(of owner: String, on taskId: String) -> CommentDraft? { drafts["\(owner) \(taskId)"] }

    func keep(_ draft: CommentDraft, of owner: String, on taskId: String) {
        drafts["\(owner) \(taskId)"] = draft.text.isEmpty ? nil : draft
    }

    func comment(_ body: String, isInternal: Bool, by owner: String, on taskId: String) async throws {
        sent.append(Sent(body: body, isInternal: isInternal, owner: owner, taskId: taskId))
        try await answer()
    }

    func attach(_ file: PickedFile, by owner: String, on taskId: String) async throws -> String? {
        try await answer()
        return citation
    }

    func mention(_ person: MentionPerson, in text: String, at cursor: Int) -> MentionEdit? {
        core?.mentionIn(text: text, cursor: UInt32(cursor), person: person)
    }
}
