import Observation

/// Lo que dice la lista, leído fuera del hilo principal. Una lectura puede
/// terminar después de otra que empezó más tarde, y sólo vale la más nueva.
@MainActor
@Observable
final class WorkReader {
    private(set) var content: WorkContent?

    @ObservationIgnored private var latest = 0

    func update(_ read: () async -> WorkContent?) async {
        latest += 1
        let turn = latest
        let next = await read()
        if turn == latest { content = next }
    }
}
