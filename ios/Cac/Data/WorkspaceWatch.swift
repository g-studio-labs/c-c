/// Cuándo se abre el espacio de quien está dentro y cuándo se suelta.
struct WorkspaceWatch {
    enum Step: Equatable {
        case open(visit: UInt64)
        case close
    }

    /// La última visita cuyo espacio terminó de cargar, bien o mal.
    private(set) var opened: UInt64?

    private var last: Step?

    /// Lo que toca hacer ahora, si algo ha cambiado. Por visita: la sesión
    /// «cambia» también con cada token renovado.
    mutating func step(for now: Workspace, visible: Bool) -> Step? {
        let step: Step? = now.gate == .open ? (visible ? .open(visit: now.visit) : .close) : nil
        guard step != last else { return nil }
        last = step
        return step
    }

    /// La carga de quien ya salió puede acabar después que la de quien entró, y
    /// no puede borrar que la suya terminó.
    mutating func finishedOpening(_ visit: UInt64) {
        opened = max(opened ?? visit, visit)
    }
}
