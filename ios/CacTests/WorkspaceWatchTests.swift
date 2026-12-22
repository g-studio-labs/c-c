import Testing

@testable import Cac

struct WorkspaceWatchTests {
    private let inside = Workspace.of(.none, visit: 2)

    /// Atrapa: volver a la app y ver lo de hace horas, o un stream abierto con la app guardada.
    @Test
    func theWorkspaceClosesInTheBackgroundAndOpensOnReturn() {
        var watch = WorkspaceWatch()
        #expect(watch.step(for: inside, visible: true) == .open(visit: 2))
        #expect(watch.step(for: inside, visible: false) == .close)
        #expect(watch.step(for: inside, visible: true) == .open(visit: 2))
    }

    /// Atrapa: pedirlo todo otra vez con cada aviso del core, que también avisa al renovar un token.
    @Test
    func theSameVisitIsOpenedOnce() {
        var watch = WorkspaceWatch()
        _ = watch.step(for: inside, visible: true)
        #expect(watch.step(for: inside, visible: true) == nil)
    }

    /// Atrapa: a Bob sin su espacio porque Ana acababa de abrir el suyo.
    @Test
    func thePersonWhoComesNextGetsTheirOwn() {
        var watch = WorkspaceWatch()
        _ = watch.step(for: inside, visible: true)
        #expect(watch.step(for: .of(.none, visit: 3, session: nil, gate: .signIn), visible: true) == nil)
        #expect(watch.step(for: .of(.none, visit: 3), visible: true) == .open(visit: 3))
    }

    /// Atrapa: abrirle el espacio a quien sigue con la contraseña que le puso otra persona.
    @Test
    func nobodyOpensAWorkspaceFromTheDoor() {
        var watch = WorkspaceWatch()
        #expect(watch.step(for: .of(.none, session: nil, gate: .signIn), visible: true) == nil)
        #expect(watch.step(for: .of(.none, gate: .newPassword), visible: true) == nil)
    }

    /// Atrapa: Bob esperando para siempre porque lo de Ana acabó de cargar después que lo suyo.
    @Test
    func aLoadThatEndsLateDoesNotHideTheNewerOne() {
        var watch = WorkspaceWatch()
        watch.finishedOpening(2)
        #expect(watch.opened == 2)
        watch.finishedOpening(3)
        watch.finishedOpening(2)
        #expect(watch.opened == 3)
    }
}
