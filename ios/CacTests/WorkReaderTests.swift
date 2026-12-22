import Testing

@testable import Cac

@MainActor
struct WorkReaderTests {
    /// Atrapa: la lista de lo que se había escrito antes encima de la de ahora, y
    /// una que se queda para siempre con lo primero que leyó.
    @Test
    func anAnswerThatArrivesLateDoesNotReplaceTheNewerOne() async {
        let reader = WorkReader()
        let ready = Stage.Ready(orgs: .none, tree: .none, myWork: .none)
        let older = WorkContent(ready: ready, query: "", groups: [], emptyReason: "older")
        let newer = WorkContent(ready: ready, query: "", groups: [], emptyReason: "newer")
        await reader.update {
            await reader.update { newer }
            return older
        }
        #expect(reader.content == newer)

        await reader.update { older }
        #expect(reader.content == older)
    }
}
