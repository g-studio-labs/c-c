import Synchronization
import Testing

@testable import Cac

/// Con el core de verdad: el llavero no se deja leer antes del primer desbloqueo.
@MainActor
struct LockedStartTests {
    /// Atrapa: la app que se cierra al arrancar, o que pide entrar a quien ya estaba dentro sin decirle por qué.
    @Test(.timeLimit(.minutes(1)))
    func aSessionThatCannotBeReadIsSaidAndCanBeRetried() async {
        let storage = ShyStorage()
        let store = CoreStore(storage: storage)
        store.start()
        await leaving(.starting, in: store)
        #expect(store.stage == .locked)

        storage.unlock()
        store.start()
        await leaving(.locked, in: store)
        #expect(store.stage == .signIn)
    }

    /// Atrapa: abrir la app con el teléfono recién desbloqueado y encontrarla todavía en el aviso.
    @Test(.timeLimit(.minutes(1)))
    func comingBackToTheAppTriesAgain() async {
        let storage = ShyStorage()
        let store = CoreStore(storage: storage)
        store.start()
        await leaving(.starting, in: store)

        storage.unlock()
        store.appIs(visible: false)
        store.appIs(visible: true)
        await leaving(.locked, in: store)
        #expect(store.stage == .signIn)
    }

    private func leaving(_ stage: Stage, in store: CoreStore) async {
        while store.stage == stage, !_Concurrency.Task.isCancelled { await _Concurrency.Task.yield() }
    }
}

private final class ShyStorage: SecureStorage {
    private let locked = Mutex(true)

    func unlock() { locked.withLock { $0 = false } }

    func get(key: String) throws -> String? {
        if locked.withLock({ $0 }) { throw HostError.Failed(reason: "OSStatus -25308") }
        return nil
    }

    func set(key: String, value: String) throws {}
    func remove(key: String) throws {}
}
