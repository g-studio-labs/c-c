import Testing

@testable import Cac

/// Lo que hace la tienda con lo que dice el core, sin servidor.
@MainActor
struct CoreStoreTests {
    /// Atrapa: dos ventanas que arrancan dos cores con el mismo refresh token; el
    /// segundo que renueve lo gasta por segunda vez y el servidor saca a la persona.
    @Test(.timeLimit(.minutes(1)))
    func startingTwiceMakesOneCore() async {
        var made = 0
        let store = CoreStore { _, _ in
            made += 1
            return FakeCore(.of(.none, session: nil, gate: .signIn))
        }
        store.start()
        store.start()
        await until { store.stage == .signIn }
        #expect(made == 1)
    }

    /// Atrapa: irse de la app con una renovación en camino y que iOS la congele
    /// con el token gastado, también desde la puerta de la contraseña nueva; y un
    /// rato pedido que no se devuelve, por el que iOS mata la app.
    ///
    /// Que iOS conceda ese rato sólo se ve a mano: con XCTest delante no congela.
    @Test(.timeLimit(.minutes(1)), arguments: [Gate.open, .newPassword])
    func whatIsOnItsWayGetsTimeWhileTheAppIsAway(gate: Gate) async {
        let time = BackgroundTime()
        let store = CoreStore(backgroundTime: time) { _, _ in FakeCore(.of(.none, gate: gate)) }
        store.appIs(visible: true)
        store.start()
        await until { store.stage != .starting }
        #expect(!time.isHeld)

        store.appIs(visible: false)
        #expect(time.isHeld)
        store.appIs(visible: true)
        #expect(!time.isHeld)
    }

    /// Atrapa: a quien no es de ninguna organización, un esqueleto que no acaba nunca.
    @Test(.timeLimit(.minutes(1)))
    func aWorkspaceThatFinishedOpeningIsNoLongerOpening() async {
        let store = CoreStore { _, _ in FakeCore(.of(.none)) }
        let ready = Stage.Content.ready(Stage.Ready(orgs: .none, tree: .none, myWork: .none))
        store.appIs(visible: true)
        store.start()
        await until { store.content == ready }
        #expect(store.content == ready)
    }

    /// Atrapa: quedarse sin conexión sin que nadie lo diga, y un aviso que sigue puesto cuando ya volvió.
    @Test(.timeLimit(.minutes(1)))
    func aLostConnectionIsSaidUntilItComesBack() async throws {
        let core = FakeCore(.of(.none, connection: .lost))
        var listener: (any CoreListener)?
        let store = CoreStore {
            listener = $1
            return core
        }
        store.start()
        await until { store.stage != .starting }
        #expect(store.disconnected)

        core.becomes(.of(.none))
        try #require(listener).connectionChanged(state: .fine)
        await until { !store.disconnected }
        #expect(!store.disconnected)
    }

    private func until(_ condition: () -> Bool) async {
        while !condition(), !_Concurrency.Task.isCancelled { await _Concurrency.Task.yield() }
    }
}

extension CoreStore {
    fileprivate var content: Stage.Content? {
        if case .inside(let inside) = stage { inside.content } else { nil }
    }
}
