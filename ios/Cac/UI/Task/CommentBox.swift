import Foundation
import Observation

/// Lo que la caja de comentar necesita del core. Todo dice de quién es y de
/// qué tarea: lo que tarda puede llegar con otra persona dentro.
@MainActor
protocol CommentDoor: AnyObject {
    func draft(of owner: String, on taskId: String) -> CommentDraft?
    func keep(_ draft: CommentDraft, of owner: String, on taskId: String)
    func comment(_ body: String, isInternal: Bool, by owner: String, on taskId: String) async throws
    /// Contesta cómo se cita el fichero en el texto.
    func attach(_ file: PickedFile, by owner: String, on taskId: String) async throws -> String?
    func mention(_ person: MentionPerson, in text: String, at cursor: Int) -> MentionEdit?
}

/// Lo que alguien está escribiendo en una tarea. Vive más que la pantalla: lo
/// que se mandó termina aunque se salga de ella, y al volver es la misma caja.
@MainActor
@Observable
final class CommentBox {
    private(set) var text = ""
    /// Unidades UTF-16 desde el principio, que es como cuenta el core. Nada con un trozo elegido.
    private(set) var cursor: Int? = 0
    /// Una nota interna: el cliente no la lee.
    var isInternal = false {
        didSet { keep() }
    }
    private(set) var isSending = false
    private(set) var isAttaching = false
    private(set) var problem: String?

    @ObservationIgnored private let owner: String
    @ObservationIgnored private let taskId: String
    @ObservationIgnored private let door: any CommentDoor

    init(owner: String, taskId: String, door: some CommentDoor) {
        self.owner = owner
        self.taskId = taskId
        self.door = door
        if let draft = door.draft(of: owner, on: taskId) {
            text = draft.text
            cursor = draft.text.utf16.count
            // Si no se sabe quién lo iba a leer, el cliente no.
            isInternal = draft.isInternal ?? true
        }
    }

    func write(_ next: String, cursor: Int?) {
        self.cursor = cursor
        guard next != text else { return }
        text = next
        problem = nil
        keep()
    }

    func mention(_ person: MentionPerson) {
        guard let cursor, let edit = door.mention(person, in: text, at: cursor) else { return }
        write(edit.text, cursor: Int(edit.cursor))
    }

    var saysSomething: Bool { !text.allSatisfy(\.isWhitespace) }

    func send(clientReads: Bool, texts: Texts) async {
        guard saysSomething, !isSending else { return }
        isSending = true
        defer { isSending = false }
        problem = nil
        let body = text
        do {
            try await door.comment(body, isInternal: clientReads && isInternal, by: owner, on: taskId)
            // Lo que se escribió mientras tanto se queda.
            if text == body { write("", cursor: 0) }
        } catch {
            problem = texts.phrase(for: error, attempting: "work:task.errComment")
        }
    }

    func attach(texts: Texts, _ pick: () async throws -> PickedFile) async {
        guard !isAttaching else { return }
        isAttaching = true
        defer { isAttaching = false }
        problem = nil
        guard let file = try? await pick() else {
            problem = texts["work:task.errOpenFile"]
            return
        }
        do {
            guard let citation = try await door.attach(file, by: owner, on: taskId) else { return }
            let joined = text + (text.isEmpty || text.hasSuffix("\n") ? "" : "\n") + citation
            write(joined, cursor: joined.utf16.count)
        } catch {
            problem = texts.phrase(for: error, attempting: "common:editor.errAttach").replacing("{{name}}", with: file.name)
        }
    }

    private func keep() {
        door.keep(CommentDraft(text: text, isInternal: isInternal), of: owner, on: taskId)
    }
}

/// Una caja por persona y tarea. Son de la app y no de una visita, como lo que
/// guarda el core: quien sale y vuelve a entrar encuentra lo suyo, y otra
/// persona no.
@MainActor
final class CommentBoxes {
    private struct Place: Hashable {
        let owner: String
        let taskId: String
    }

    private var boxes: [Place: CommentBox] = [:]

    func box(of owner: String, on taskId: String, door: some CommentDoor) -> CommentBox {
        let place = Place(owner: owner, taskId: taskId)
        if let box = boxes[place] { return box }
        let box = CommentBox(owner: owner, taskId: taskId, door: door)
        boxes[place] = box
        return box
    }
}
