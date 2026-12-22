/// Cuándo se abre el espacio de quien está dentro y cuándo se suelta.
struct WorkspaceWatch {
    enum Step: Equatable {
        case open(visit: UInt64)
        case close
    }

    /// La última visita cuyo espacio terminó de cargar, bien o mal.
    private(set) var opened: UInt64?

    /// Lo que toca hacer ahora, si algo ha cambiado.
    mutating func step(for now: Workspace, visible: Bool) -> Step? { nil }

    mutating func finishedOpening(_ visit: UInt64) {}
}
