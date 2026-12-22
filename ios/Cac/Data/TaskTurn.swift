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
    private var wanted: String?

    func open(_ written: String, in core: some TaskOpening) async -> String? {
        wanted = written
        // Abrirla otra vez la vaciaría mientras llega.
        if core.isReading(written) {
            await core.refreshTask()
            return written
        }
        let id = await core.openTask(written: written)
        if wanted != written, let id, core.openTaskId == id { await giveBack(to: core) }
        return id
    }

    func close(in core: some TaskOpening) {
        wanted = nil
        core.closeTask()
    }

    /// Una que contestó tarde se quedó con el sitio de la que se ve.
    private func giveBack(to core: some TaskOpening) async {
        if let wanted { _ = await open(wanted, in: core) } else { core.closeTask() }
    }
}
