import Testing

@testable import Cac

@MainActor
struct WorkReaderTests {
    /// Atrapa: la lista de lo que se había escrito antes encima de la de ahora.
    @Test
    func anAnswerThatArrivesLateDoesNotReplaceTheNewerOne() async {
        let reader = WorkReader()
        let older = WorkContent(query: "", groups: [], emptyReason: "older")
        let newer = WorkContent(query: "", groups: [], emptyReason: "newer")
        await reader.update {
            await reader.update { newer }
            return older
        }
        #expect(reader.content == newer)
    }
}
