import Foundation
import Testing

@testable import Cac

@MainActor
struct CommentBoxTests {
    private let texts = Texts(locale: .en)
    private let door = PaperDoor()

    /// Atrapa: una nota interna que al volver a la tarea sale sin su marca y le
    /// llega al cliente.
    @Test(arguments: [true, false])
    func aDraftComesBackWithWhoWillReadIt(isInternal: Bool) {
        door.drafts["ana t1"] = CommentDraft(text: "the client is wrong", internal: isInternal, sending: false)
        let box = box()
        #expect(box.text == "the client is wrong")
        #expect(box.isInternal == isInternal)
    }

    /// Atrapa: marcarla interna después de escribir, y que lo guardado, que es
    /// lo que se manda, diga que es pública.
    @Test
    func changingWhoReadsItIsKept() {
        let box = box()
        box.write("careful", cursor: 7)
        box.setInternal(true)
        #expect(door.drafts["ana t1"] == CommentDraft(text: "careful", internal: true, sending: false))
        box.setInternal(false)
        #expect(door.drafts["ana t1"]?.internal == false)
    }

    /// Atrapa: salir antes de que conteste el servidor, y encontrar al volver
    /// lo que ya se publicó, o poder mandarlo otra vez mientras va.
    @Test
    func whatWasPublishedLeavesTheBox() {
        door.drafts["ana t1"] = CommentDraft(text: "done", internal: false, sending: true)
        let box = box()
        #expect(box.isSending)
        door.drafts = [:]
        box.read()
        #expect(box.text.isEmpty)
        #expect(!box.isSending)
    }

    /// Atrapa: la segunda nota interna de una conversación, pública sin avisar.
    @Test
    func theNextNoteIsInternalToo() {
        let box = box()
        box.setInternal(true)
        box.write("note", cursor: 4)
        door.drafts = [:]
        box.read()
        #expect(box.isInternal)
        #expect(door.drafts["ana t1"]?.internal == true)
    }

    /// Atrapa: lo de Bob en la caja de Ana, y lo que Ana no mandó borrado
    /// porque ella ya no está.
    @Test
    func aBoxOfSomeoneWhoLeftNeitherReadsNorErases() {
        let box = box()
        box.setInternal(true)
        box.write("only for my team", cursor: 0)
        door.inside = "bob"
        door.drafts["bob t1"] = CommentDraft(text: "hello", internal: false, sending: false)
        box.read()
        #expect(box.text == "only for my team")
        #expect(door.drafts["ana t1"] == CommentDraft(text: "only for my team", internal: true, sending: false))
    }

    /// Atrapa: la última tecla de Ana guardada como de Bob.
    @Test
    func aLateKeystrokeIsOfWhoTypedIt() {
        let box = box()
        door.inside = "bob"
        box.write("only for my team", cursor: 0)
        #expect(Array(door.drafts.keys) == ["ana t1"])
    }

    /// Atrapa: el cursor que salta al final cada vez que el core avisa de algo.
    @Test
    func aNoticeDoesNotMoveTheCursor() {
        let box = box()
        box.write("look at this", cursor: 4)
        box.read()
        #expect(box.cursor == 4)
    }

    /// Atrapa: seguir escribiendo antes de la foto que se acaba de citar.
    @Test
    func aFileCitedByTheCoreIsWrittenAfter() {
        let box = box()
        box.write("look", cursor: 0)
        door.drafts["ana t1"]?.text = "look\n![🙂](/a)"
        box.read()
        #expect(box.text == "look\n![🙂](/a)")
        #expect(box.cursor == "look\n![🙂](/a)".utf16.count)
    }

    /// Atrapa: un comentario que no se pudo mandar y no lo dice, o que se pierde.
    @Test
    func aCommentThatFailsSaysSoAndStays() async {
        let box = box()
        box.write("done", cursor: 4)
        door.answer = { throw CacError.Network(reason: "") }
        await box.send(texts: texts)
        #expect(box.problem != nil)
        #expect(box.text == "done")
        box.write("done!", cursor: 5)
        #expect(box.problem == nil)
    }

    /// Atrapa: un fichero para el equipo citado en un comentario público, uno
    /// que falla sin decirlo, y uno que deja la caja sin poder adjuntar más.
    @Test
    func aFileThatFailsSaysSoAndCanBeTriedAgain() async {
        let box = box()
        box.setInternal(true)
        door.answer = { throw CacError.Server(status: 500, code: "internal", phrase: "") }
        await box.attach(texts: texts) { PickedFile(name: "a.png", data: Data()) }
        #expect(box.problem != nil)
        await box.attach(texts: texts) { PickedFile(name: "a.png", data: Data()) }
        #expect(door.attached == [true, true])
    }

    private func box() -> CommentBox { CommentBox(owner: "ana", taskId: "t1", door: door) }
}
