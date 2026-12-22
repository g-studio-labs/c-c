import Observation

/// El único core del proceso y lo que hay que pintar de él. Vive más que
/// cualquier pantalla, así que sus tareas no son de ninguna.
///
/// `_Concurrency.Task` va con su módulo porque el core tiene una `Task` propia.
@MainActor
@Observable
final class CoreStore {
    private(set) var stage = Stage.starting
    /// El aviso de «sin conexión».
    private(set) var disconnected = false

    @ObservationIgnored private let storage: any SecureStorage
    @ObservationIgnored private var core: CacCore?
    @ObservationIgnored private var running: _Concurrency.Task<Void, Never>?
    @ObservationIgnored private var visible = false
    @ObservationIgnored private var followed: Presence?
    /// La última visita cuyo espacio terminó de cargar, bien o mal.
    @ObservationIgnored private var opened: UInt64?

    private struct Presence: Equatable {
        let visit: UInt64
        let visible: Bool
    }

    init(storage: any SecureStorage = KeychainStorage()) {
        self.storage = storage
    }

    /// Al abrir la app y, desde `Stage.locked`, al volver a intentar leer la sesión.
    func start() {
        guard running == nil else { return }
        running = _Concurrency.Task { await run() }
    }

    func appIs(visible: Bool) {
        self.visible = visible
        read()
    }

    private func run() async {
        let (notices, changed) = AsyncStream.makeStream(of: Void.self, bufferingPolicy: .bufferingNewest(1))
        do {
            core = try await Self.makeCore(storage: storage, listener: CoreNotices(changed))
        } catch CacError.Storage {
            stage = .locked
            running = nil
            return
        } catch {
            // Sin core no hay app, y sólo pasa con una dirección mal puesta al compilar.
            fatalError("the core did not start: \(error)")
        }
        read()
        for await _ in notices { read() }
    }

    /// Fuera del hilo principal: lee el llavero. De paso deja leído el catálogo,
    /// que si no se lee en el primer fotograma.
    @concurrent
    private nonisolated static func makeCore(storage: any SecureStorage, listener: CoreNotices) async throws -> CacCore {
        _ = text(locale: .en, key: "common:misc.signIn")
        return try CacCore(config: .ofThisBuild, storage: storage, listener: listener)
    }

    private func read() {
        guard let core else { return }
        let now = core.workspace()
        follow(now, on: core)
        let next = Stage(now, opened: opened)
        if next != stage { stage = next }
        let isDisconnected = connectionNeedsNotice(state: now.connection)
        if isDisconnected != disconnected { disconnected = isDisconnected }
    }

    /// Con la app a la vista y alguien dentro, el espacio está abierto; en
    /// segundo plano se corta el stream. Por visita: la sesión «cambia» también
    /// con cada token renovado.
    private func follow(_ now: Workspace, on core: CacCore) {
        let presence = now.gate == .open ? Presence(visit: now.visit, visible: visible) : nil
        guard presence != followed else { return }
        followed = presence
        guard let presence else { return }
        if presence.visible {
            _Concurrency.Task {
                await core.openWorkspace()
                finishedOpening(presence.visit)
            }
        } else {
            core.stopStream()
        }
    }

    /// La carga de quien ya salió puede acabar después que la de quien entró, y
    /// no puede borrar que la suya terminó.
    private func finishedOpening(_ visit: UInt64) {
        opened = max(opened ?? visit, visit)
        read()
    }
}

/// Lo que se le pide al core. Ninguna espera a la pantalla que la pidió: el core
/// la termina aunque la pantalla se vaya, y avisa.
extension CoreStore {
    func reopen() { ask { await $0.openWorkspace() } }
    func switchOrg(to id: String) { ask { _ = await $0.switchOrg(orgId: id) } }
    func show(_ lens: WorkLens) { ask { await $0.showLens(lens: lens) } }
    func showFinished(_ on: Bool) { ask { await $0.showClosed(on: on) } }
    func logOut() { ask { await $0.logout() } }
    /// Si falla sigue siendo la misma sesión, y la pantalla no cambia.
    func askAgainWhoIsIn() { ask { _ = try? await $0.me() } }

    func reloadMyWork() async { await core?.reloadMyWork() }
    func workContent(locale: Locale) async -> WorkContent? { await core?.workContent(locale: locale) }

    private func ask(_ work: @escaping @Sendable (CacCore) async -> Void) {
        guard let core else { return }
        _Concurrency.Task { await work(core) }
    }
}

extension CoreStore: SignInDoor {
    var session: Session? { core?.session() }

    func login(username: String, password: String) async throws {
        _ = try await core?.login(username: username, password: password)
    }
}
