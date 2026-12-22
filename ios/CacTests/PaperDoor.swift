@testable import Cac

/// Un core de papel: guarda lo que se le da, sabe quién está dentro y contesta
/// cuando la prueba quiere. Las reglas del borrador las prueba `core/tests/drafts.rs`.
@MainActor
final class PaperDoor: CommentDoor {
    var inside = "ana"
    var drafts: [String: CommentDraft] = [:]
    var answer: @MainActor () async throws -> Void = {}
    private(set) var attached: [Bool] = []
    private let core: CacCore?

    init(core: CacCore? = nil) {
        self.core = core
    }

    func draft(of owner: String, on taskId: String) -> CommentDraft? {
        owner == inside ? drafts["\(owner) \(taskId)"] ?? .empty : nil
    }

    func keep(_ text: String, isInternal: Bool, of owner: String, on taskId: String) {
        drafts["\(owner) \(taskId)"] = CommentDraft(text: text, internal: isInternal, sending: false)
    }

    func send(by owner: String, on taskId: String) async throws { try await answer() }

    func attach(_ file: PickedFile, isInternal: Bool, by owner: String, on taskId: String) async throws {
        attached.append(isInternal)
        try await answer()
    }

    func mention(_ person: MentionPerson, in text: String, at cursor: Int) -> MentionEdit? {
        core?.mentionIn(text: text, cursor: UInt32(cursor), person: person)
    }
}

extension CommentDraft {
    static let empty = CommentDraft(text: "", internal: false, sending: false)
}
