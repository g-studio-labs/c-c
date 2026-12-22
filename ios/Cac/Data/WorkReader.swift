import Observation

/// El último contenido leído del core.
@MainActor
@Observable
final class WorkReader {
    private(set) var content: WorkContent?

    func update(_ read: () async -> WorkContent?) async {
        content = await read()
    }
}
