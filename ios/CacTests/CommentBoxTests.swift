import Foundation
import Testing

@testable import Cac

@MainActor
struct CommentBoxTests {
    private let texts = Texts(locale: .en)
    private let boxes = CommentBoxes()
    private let door = PaperDoor()

    /// Atrapa: una nota interna que vuelve sin su marca y le sale al cliente.
    @Test(arguments: [(nil, true), (true, true), (false, false)] as [(Bool?, Bool)])
    func aDraftComesBackWithWhoCouldReadIt(kept: Bool?, isInternal: Bool) async {
        door.drafts["ana t1"] = CommentDraft(text: "the client is wrong", isInternal: kept)
        let box = boxes.box(of: "ana", on: "t1", door: door)
        #expect(box.text == "the client is wrong")
        await box.send(clientReads: true, texts: texts)
        #expect(door.sent == [.init(body: "the client is wrong", isInternal: isInternal, owner: "ana", taskId: "t1")])
    }

    /// Atrapa: una caja vacía que nace interna, y un comentario para el cliente que él no lee.
    @Test
    func aNewCommentIsPublicUntilSomeoneSaysOtherwise() {
        #expect(!boxes.box(of: "ana", on: "t1", door: door).isInternal)
    }

    /// Atrapa: marcarla interna después de escribir, y que lo guardado diga que era pública.
    @Test
    func changingWhoReadsItIsKeptToo() {
        let box = boxes.box(of: "ana", on: "t1", door: door)
        box.write("careful", cursor: 7)
        box.isInternal = true
        #expect(door.drafts["ana t1"] == CommentDraft(text: "careful", isInternal: true))
    }

    /// Atrapa: salir antes de que conteste el servidor, y encontrar al volver
    /// lo que ya se publicó: se manda dos veces.
    @Test
    func whatWasSentIsForgottenEvenIfNobodyIsLooking() async {
        door.answer = { [boxes, door] in
            // Salió y volvió a entrar mientras se mandaba.
            #expect(boxes.box(of: "ana", on: "t1", door: door).isSending)
        }
        await write("done", in: "t1").send(clientReads: false, texts: texts)
        #expect(door.sent.count == 1)
        #expect(door.drafts.isEmpty)
        #expect(boxes.box(of: "ana", on: "t1", door: door).text.isEmpty)
    }

    /// Atrapa: un comentario que no se pudo mandar y se pierde, o que falla sin decirlo.
    @Test
    func aCommentThatFailsStaysWhereItWas() async {
        door.answer = { throw CacError.Network(reason: "") }
        let box = write("done", in: "t1")
        await box.send(clientReads: false, texts: texts)
        #expect(box.text == "done")
        #expect(door.drafts["ana t1"]?.text == "done")
        #expect(box.problem != nil)
        #expect(!box.isSending)
    }

    /// Atrapa: la respuesta que llega tarde y se lleva lo que se escribió después.
    @Test
    func whatIsTypedWhileSendingStays() async {
        let box = write("done", in: "t1")
        door.answer = { box.write("done, and one more thing", cursor: nil) }
        await box.send(clientReads: false, texts: texts)
        #expect(box.text == "done, and one more thing")
        #expect(door.drafts["ana t1"]?.text == "done, and one more thing")
    }

    /// Atrapa: lo que Ana no mandó, en la caja de Bob o mandado por él.
    @Test
    func whatOnePersonWroteIsNotForTheNext() {
        _ = write("only for my team", in: "t1")
        let bobs = boxes.box(of: "bob", on: "t1", door: door)
        #expect(bobs.text.isEmpty)
        bobs.write("hello", cursor: 5)
        #expect(door.drafts["ana t1"]?.text == "only for my team")
        #expect(boxes.box(of: "ana", on: "t1", door: door).text == "only for my team")
    }

    /// Atrapa: el envío de Ana que termina con Bob dentro y le borra lo suyo, o sale a su nombre.
    @Test
    func aSendThatEndsWithSomeoneElseInTouchesNothingOfTheirs() async {
        let anas = write("from ana", in: "t1")
        door.answer = { [boxes, door] in boxes.box(of: "bob", on: "t1", door: door).write("from ana", cursor: nil) }
        await anas.send(clientReads: false, texts: texts)
        #expect(door.sent.map(\.owner) == ["ana"])
        #expect(door.drafts == ["bob t1": CommentDraft(text: "from ana", isInternal: false)])
        #expect(boxes.box(of: "bob", on: "t1", door: door).text == "from ana")
    }

    /// Atrapa: lo escrito en una tarea que sale en otra.
    @Test
    func eachTaskHasItsOwn() {
        _ = write("about the first", in: "t1")
        #expect(boxes.box(of: "ana", on: "t2", door: door).text.isEmpty)
    }

    /// Atrapa: dos toques que publican dos veces, y un comentario en blanco.
    @Test
    func itGoesOutOnce() async {
        let box = write("done", in: "t1")
        door.answer = { [door, texts] in if door.sent.count == 1 { await box.send(clientReads: false, texts: texts) } }
        await box.send(clientReads: false, texts: texts)
        #expect(door.sent.count == 1)

        box.write(" \n", cursor: nil)
        await box.send(clientReads: false, texts: texts)
        #expect(door.sent.count == 1)
    }

    /// Atrapa: un fichero subido que no queda en el texto, o que se lleva lo que se escribió mientras subía.
    @Test
    func anAttachedFileIsCitedAfterWhatWasWritten() async throws {
        let box = write("look", in: "t1")
        door.answer = { box.write("look at this", cursor: 4) }
        await box.attach(texts: texts) { .photo }
        #expect(box.text == "look at this\n[a](b)")
        #expect(door.drafts["ana t1"]?.text == "look at this\n[a](b)")
        #expect(!box.isAttaching)
    }

    /// Atrapa: un fichero que no se pudo subir y no lo dice, o que no deja volver a intentarlo.
    @Test
    func aFileThatFailsSaysSo() async {
        let box = write("look", in: "t1")
        door.answer = { throw CacError.Server(status: 500, code: "internal", phrase: "") }
        await box.attach(texts: texts) { .photo }
        #expect(box.text == "look")
        #expect(box.problem != nil)
        #expect(!box.isAttaching)
    }

    private func write(_ text: String, in taskId: String) -> CommentBox {
        let box = boxes.box(of: "ana", on: taskId, door: door)
        box.write(text, cursor: text.utf16.count)
        return box
    }
}

extension PickedFile {
    fileprivate static let photo = PickedFile(name: "a.png", data: Data())
}
