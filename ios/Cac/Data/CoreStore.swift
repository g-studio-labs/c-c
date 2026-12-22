import Foundation
import Observation

/// El único core del proceso y lo que hay que pintar de él. Vive más que
/// cualquier pantalla, así que sus tareas no son de ninguna.
///
/// `_Concurrency.Task` va con su módulo porque el core tiene una `Task` propia.
@MainActor
@Observable
final class CoreStore {
    private(set) var stage = Stage.starting
    /// La tarea abierta en el core. De quién es y cuál, lo mira `TaskPage`.
    private(set) var task: TaskView?
    /// Cuántas veces ha avisado el core: para volver a leer lo que no está aquí.
    private(set) var notices = 0
    /// El aviso de «sin conexión».
    private(set) var disconnected = false

    /// Aparte para que una prueba ponga su core.
    typealias MakeCore = @MainActor @Sendable (any SecureStorage, any CoreListener) async throws -> CacCore

    @ObservationIgnored private let storage: any SecureStorage
    @ObservationIgnored private let makeCore: MakeCore
    @ObservationIgnored private(set) var core: CacCore?
    @ObservationIgnored let turn = TaskTurn()
    @ObservationIgnored let files = SharedFiles()
    @ObservationIgnored private var running: _Concurrency.Task<Void, Never>?
    @ObservationIgnored private var visible = false
    @ObservationIgnored private var visit: UInt64?
    @ObservationIgnored private var watch = WorkspaceWatch()
    @ObservationIgnored private let backgroundTime: BackgroundTime

    init(
        storage: any SecureStorage = KeychainStorage(), backgroundTime: BackgroundTime = BackgroundTime(),
        makeCore: @escaping MakeCore = CoreStore.realCore
    ) {
        self.storage = storage
        self.backgroundTime = backgroundTime
        self.makeCore = makeCore
    }

    /// En el idioma de quien está dentro; si no hay nadie, en el del teléfono.
    var texts: Texts {
        Texts(locale: pickLocale(preferred: stage.session?.locale, system: Foundation.Locale.preferredLanguages.first))
    }

    /// Al abrir la app y, desde `Stage.locked`, al volver a la app o a pulsar el botón.
    func start() {
        guard running == nil else { return }
        running = _Concurrency.Task { await run() }
    }

    func appIs(visible: Bool) {
        self.visible = visible
        // Haya quien haya: también desde una puerta puede haber un token en camino.
        if visible { backgroundTime.release() } else { backgroundTime.hold() }
        if visible, stage == .locked { start() }
        read()
    }

    private func run() async {
        let (changes, changed) = AsyncStream.makeStream(of: Void.self, bufferingPolicy: .bufferingNewest(1))
        do {
            core = try await makeCore(storage, CoreNotices(changed))
        } catch CacError.Storage {
            stage = .locked
            running = nil
            return
        } catch {
            // Sin core no hay app, y sólo pasa con una dirección mal puesta al compilar.
            fatalError("the core did not start: \(error)")
        }
        read()
        for await _ in changes {
            notices += 1
            read()
        }
    }

    /// Fuera del hilo principal: lee el llavero. De paso deja leído el catálogo,
    /// que si no se lee en el primer fotograma.
    @concurrent
    nonisolated static func realCore(storage: any SecureStorage, listener: any CoreListener) async throws -> CacCore {
        _ = text(locale: .en, key: "common:misc.signIn")
        return try CacCore(config: .ofThisBuild, storage: storage, listener: listener)
    }

    func read() {
        guard let core else { return }
        let now = core.workspace()
        follow(now, on: core)
        if now.visit != visit {
            visit = now.visit
            _Concurrency.Task { await files.belong(to: now.visit) }
        }
        let next = Stage(now, opened: watch.opened)
        if next != stage { stage = next }
        let open = core.taskView(locale: texts.locale)
        if open != task { task = open }
        let isDisconnected = connectionNeedsNotice(state: now.connection)
        if isDisconnected != disconnected { disconnected = isDisconnected }
    }

    /// Con la app a la vista y alguien dentro, el espacio está abierto; en
    /// segundo plano se corta el stream.
    private func follow(_ now: Workspace, on core: CacCore) {
        switch watch.step(for: now, visible: visible) {
        case .open(let visit):
            _Concurrency.Task {
                await core.openWorkspace()
                watch.finishedOpening(visit)
                read()
            }
        case .close: core.stopStream()
        case nil: break
        }
    }
}

/// Lo que se le pide al core. Ninguna espera a la pantalla que la pidió: el core
/// la termina aunque la pantalla se vaya, y avisa.
extension CoreStore {
    func reopen() { ask { await $0.openWorkspace() } }
    func switchOrg(to id: String) { ask { _ = await $0.switchOrg(orgId: id) } }
    func showLens(_ lens: WorkLens) { ask { await $0.showLens(lens: lens) } }
    func showScope(_ scope: WorkScope?) { ask { await $0.showScope(scope: scope) } }
    func showFinished(_ on: Bool) { ask { await $0.showClosed(on: on) } }
    /// Si falla sigue siendo la misma sesión, y la pantalla no cambia.
    func askAgainWhoIsIn() { ask { _ = try? await $0.me() } }

    /// Contesta cuando ha salido, para que se vea la espera.
    func logOut() async { await core?.logout() }
    func reloadMyWork() async { await core?.reloadMyWork() }
    func workContent(of ready: Stage.Ready, query: String, locale: Locale) async -> WorkContent? {
        await core?.workContent(of: ready, query: query, locale: locale)
    }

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
