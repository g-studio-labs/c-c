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
    var isInternal = false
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
    }

    func write(_ next: String, cursor: Int?) {}

    func mention(_ person: MentionPerson) {}

    func send(clientReads: Bool, texts: Texts) async {}

    func attach(texts: Texts, _ pick: () async throws -> PickedFile) async {}
}

/// Una caja por persona y tarea.
@MainActor
final class CommentBoxes {
    private var boxes: [String: CommentBox] = [:]

    func box(of owner: String, on taskId: String, door: some CommentDoor) -> CommentBox {
        if let box = boxes[taskId] { return box }
        let box = CommentBox(owner: owner, taskId: taskId, door: door)
        boxes[taskId] = box
        return box
    }
}
