import Testing
import UIKit

@testable import Cac

/// Con el core de verdad, que es quien dice qué es una mención y dónde queda.
@MainActor
struct ComposerMarkupTests {
    private let look = ComposerMarkup.Look(font: .systemFont(ofSize: 17), ink: .black, chip: .blue)
    private let lucia = MentionPerson(id: "0b9c1f5e-1111-4222-8333-444455556666", username: "lucia", name: "Lucía Ortega")

    /// Atrapa: una mención que cae en medio de otra palabra o rompe un emoji,
    /// porque Swift cuenta letras y el core unidades UTF-16.
    @Test
    func aMentionGoesWhereItWasBeingWritten() throws {
        let door = PaperDoor(core: try .withNobodyIn())
        let box = CommentBox(owner: "u1", taskId: "t1", door: door)
        box.write("Año 👩‍👩‍👧 @lu, ¿lo ves?", cursor: "Año 👩‍👩‍👧 @lu".utf16.count)
        box.mention(lucia)
        #expect(box.text == "Año 👩‍👩‍👧 [@lucia](cac:user/\(lucia.id)) , ¿lo ves?")
        #expect(box.cursor == "Año 👩‍👩‍👧 [@lucia](cac:user/\(lucia.id)) ".utf16.count)
    }

    /// Atrapa: un comentario que se manda distinto de como se escribió, o con
    /// la mención hecha texto suelto, que no avisa a nadie.
    @Test
    func whatIsPaintedIsStillTheSameMarkdown() throws {
        let mention = "[@lucia](cac:user/\(lucia.id))"
        let text = "Año 👩‍👩‍👧 \(mention)\(mention) y **más**\n![foto.png](/api/v1/tasks/t1/attachments/a1/raw)"
        let painted = ComposerMarkup.painted(text, chips: try CacCore.withNobodyIn().composerChips(text: text), look: look)
        #expect(!painted.string.contains("cac:user"))
        #expect(!painted.string.contains("/raw"))
        #expect(ComposerMarkup.written(painted) == text)
        // El cursor detrás de la primera mención, que en la pantalla es una sola letra.
        let shown = "Año 👩‍👩‍👧 ".utf16.count + 1
        #expect(ComposerMarkup.written(painted, upTo: shown) == "Año 👩‍👩‍👧 \(mention)")
    }

    /// Atrapa: borrar una mención y que quede media dirección en el texto.
    @Test
    func aMentionIsErasedWhole() throws {
        let text = "[@lucia](cac:user/\(lucia.id)) ok"
        let painted = NSMutableAttributedString(
            attributedString: ComposerMarkup.painted(text, chips: try CacCore.withNobodyIn().composerChips(text: text), look: look))
        painted.deleteCharacters(in: NSRange(location: 0, length: 1))
        #expect(ComposerMarkup.written(painted) == " ok")
    }
}

extension CacCore {
    static func withNobodyIn() throws -> CacCore {
        let (_, notices) = AsyncStream.makeStream(of: Void.self)
        return try CacCore(
            config: MobileConfig(baseUrl: "http://127.0.0.1:9", allowPlainHttp: true), storage: EmptyStorage(),
            listener: CoreNotices(notices))
    }
}

private final class EmptyStorage: SecureStorage {
    func get(key: String) throws -> String? { nil }
    func set(key: String, value: String) throws {}
    func remove(key: String) throws {}
}
