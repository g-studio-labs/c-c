import Foundation
import Observation

/// Lo que la caja de comentar necesita del core. Todo dice de quién es: lo que
/// tarda puede llegar con otra persona dentro.
@MainActor
protocol CommentDoor: AnyObject {
    /// Lo que esa persona tiene a medias, vacío si no tiene nada. `nil` si ya no es quien está dentro.
    func draft(of owner: String, on taskId: String) -> CommentDraft?
    func keep(_ text: String, isInternal: Bool, of owner: String, on taskId: String)
    /// Manda lo que hay guardado.
    func send(by owner: String, on taskId: String) async throws
    /// Lo sube y lo cita en lo que hay guardado.
    func attach(_ file: PickedFile, isInternal: Bool, by owner: String, on taskId: String) async throws
    func mention(_ person: MentionPerson, in text: String, at cursor: Int) -> MentionEdit?
}

/// La caja de comentar mientras se ve. Lo escrito, quién lo lee y si va de
/// camino son del core: aquí no se guarda nada, y salir ni lo cambia ni lo
/// manda dos veces.
@MainActor
@Observable
final class CommentBox {
    private(set) var text = ""
    /// Unidades UTF-16 desde el principio, que es como cuenta el core. Nada con un trozo elegido.
    private(set) var cursor: Int? = 0
    /// Una nota interna: el cliente no la lee.
    private(set) var isInternal = false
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
        read()
    }

    /// Lo que dice el core ahora: también cambia solo, al publicarse o al citar un fichero.
    func read() {
        guard let draft = door.draft(of: owner, on: taskId) else { return }
        isSending = draft.sending
        if draft.text != text {
            text = draft.text
            cursor = text.utf16.count
        }
        // Publicada una nota interna, la siguiente también lo es.
        if isInternal, draft == CommentDraft(text: "", internal: false, sending: false) {
            door.keep("", isInternal: true, of: owner, on: taskId)
        } else {
            isInternal = draft.internal
        }
    }

    func write(_ next: String, cursor: Int?) {
        self.cursor = cursor
        guard next != text else { return }
        text = next
        problem = nil
        door.keep(text, isInternal: isInternal, of: owner, on: taskId)
    }

    func setInternal(_ on: Bool) {
        isInternal = on
        door.keep(text, isInternal: on, of: owner, on: taskId)
    }

    func mention(_ person: MentionPerson) {
        guard let cursor, let edit = door.mention(person, in: text, at: cursor) else { return }
        write(edit.text, cursor: Int(edit.cursor))
    }

    var saysSomething: Bool { !text.allSatisfy(\.isWhitespace) }

    func send(texts: Texts) async {
        problem = nil
        do {
            try await door.send(by: owner, on: taskId)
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
            try await door.attach(file, isInternal: isInternal, by: owner, on: taskId)
        } catch {
            problem = texts.phrase(for: error, attempting: "common:editor.errAttach").replacing("{{name}}", with: file.name)
        }
    }
}
