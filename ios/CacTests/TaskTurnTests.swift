import Testing

@testable import Cac

/// Abrir por una referencia pregunta antes cuál es, y la respuesta puede
/// llegar cuando ya se está en otra parte.
@MainActor
struct TaskTurnTests {
    private let turn = TaskTurn()

    /// Atrapa: la segunda tarea sin llegar nunca, porque la primera contestó
    /// tarde y se quedó con el sitio.
    @Test
    func aTaskThatOpensLateLeavesTheOneOnScreen() async {
        let core = SlowCore()
        core.whileOpening["first"] = { [turn] in _ = await turn.open("second", in: core) }
        _ = await turn.open("first", in: core)
        #expect(core.openTaskId == "second")
    }

    /// Atrapa: una tarea que el core sigue al día sin que nadie la lea.
    @Test
    func aTaskThatOpensAfterLeavingIsClosed() async {
        let core = SlowCore()
        core.whileOpening["first"] = { [turn] in turn.close(in: core) }
        _ = await turn.open("first", in: core)
        #expect(core.openTaskId == nil)
    }

    /// Atrapa: volver a pedir la que se ve sin que haga falta: se vacía
    /// mientras llega otra vez.
    @Test
    func aLateAnswerThatTookNothingChangesNothing() async {
        let core = SlowCore()
        core.overtaken = ["first"]
        core.whileOpening["first"] = { [turn] in _ = await turn.open("second", in: core) }
        _ = await turn.open("first", in: core)
        #expect(core.asked == ["first", "second"])
        #expect(core.refreshed == 0)
    }

    /// Atrapa: una tarea que se vacía al girar el teléfono. Abrirla otra vez la vacía; ponerla al día, no.
    @Test
    func aTaskAlreadyBeingReadIsNotEmptied() async {
        let core = SlowCore()
        _ = await turn.open("first", in: core)
        #expect(await turn.open("first", in: core) == "first")
        #expect(core.asked == ["first"])
        #expect(core.refreshed == 1)
    }

    /// Atrapa: «Reintentar» que no reintenta, porque la tarea que falló sigue siendo la abierta.
    @Test
    func aTaskThatFailedIsAskedForAgain() async {
        let core = SlowCore()
        core.isFailing = true
        _ = await turn.open("first", in: core)
        _ = await turn.open("first", in: core)
        #expect(core.asked == ["first", "first"])
    }
}

private final class SlowCore: TaskOpening {
    var whileOpening: [String: @MainActor () async -> Void] = [:]
    /// Las que contestan su id cuando el sitio ya es de otra.
    var overtaken: Set<String> = []
    var isFailing = false
    private(set) var refreshed = 0
    private(set) var asked: [String] = []
    private(set) var openTaskId: String?

    func openTask(written: String) async -> String? {
        asked.append(written)
        await whileOpening[written]?()
        if !overtaken.contains(written) { openTaskId = written }
        return written
    }

    func isReading(_ id: String) -> Bool { openTaskId == id && !isFailing }
    func refreshTask() async { refreshed += 1 }
    func closeTask() { openTaskId = nil }
}
