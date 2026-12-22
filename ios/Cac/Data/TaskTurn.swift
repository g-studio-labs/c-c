/// Lo que se le pide al core sobre la tarea abierta.
@MainActor
protocol TaskOpening: AnyObject {
    var openTaskId: String? { get }
    /// Si es la abierta y ya hay qué leer de ella.
    func isReading(_ id: String) -> Bool
    func openTask(written: String) async -> String?
    func refreshTask() async
    func closeTask()
}

/// De quién es el turno. El core tiene una tarea abierta y las pantallas se
/// tapan unas a otras: la que se ve es la que manda.
@MainActor
final class TaskTurn {
    func open(_ written: String, in core: some TaskOpening) async -> String? {
        await core.openTask(written: written)
    }

    func close(in core: some TaskOpening) {
        core.closeTask()
    }
}
