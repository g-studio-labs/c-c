import Synchronization

@testable import Cac

/// Un core que sólo sabe decir cómo está, sin ninguna tarea abierta, y abrir el espacio. No tiene Rust
/// detrás: llamarle a cualquier otra cosa revienta.
final class FakeCore: CacCore, @unchecked Sendable {  // Lo único que cambia va con candado.
    private let now: Mutex<Workspace>

    init(_ now: Workspace) {
        self.now = Mutex(now)
        super.init(noPointer: NoPointer())
    }

    required init(unsafeFromRawPointer pointer: UnsafeMutableRawPointer) {
        fatalError("a fake has no pointer")
    }

    func becomes(_ next: Workspace) { now.withLock { $0 = next } }

    override func workspace() -> Workspace { now.withLock { $0 } }
    override func taskView(locale: Cac.Locale) -> TaskView { .of(nil, visit: workspace().visit) }
    override func openWorkspace() async {}
    override func stopStream() {}
}
