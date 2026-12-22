import Testing

@testable import Cac

struct ProseLinkTests {
    /// Atrapa: un fichero citado que no se abre porque el sistema le cambió la
    /// dirección al leerla (acentos, espacios, lo que ya venía escapado).
    @Test(arguments: [
        "https://example.test/a?b=1&c=2#d", "/api/v1/tasks/t12/attachments/a1/raw", "proteus-12", "https://example.test/año 🙂",
        "https://example.test/a%20b+c", "cac://tasks?task=1",
    ])
    func anAddressComesBackAsItWasWritten(href: String) throws {
        #expect(ProseLink.href(in: try #require(ProseLink.url(for: href))) == href)
    }
}
