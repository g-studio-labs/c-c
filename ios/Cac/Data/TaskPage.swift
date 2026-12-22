/// Lo que la pantalla de una tarea sabe de la suya.
struct TaskAsk: Equatable {
    enum Answer { case pending, opened, unknown }

    /// Como la nombra quien la abre: su id, o una referencia (`proteus-12`).
    let written: String
    /// El id que contestó el core.
    var id: String?
    /// De la última vez que se pidió: mientras otra la tapa, vuelve a `pending`.
    var answer = Answer.pending
}

/// Qué pinta la pantalla de una tarea. El core tiene una sola abierta, así que
/// lo que diga puede ser de otra persona o de otra tarea: aquí se decide, y la
/// pantalla no vuelve a mirarlo.
enum TaskPage: Equatable {
    case loading
    case sheet(TaskSheet)
    /// Lo último que se supo de ella, mientras vuelve a ser la abierta.
    case stale(TaskSheet)
    /// No llegó. La clave del catálogo que dice por qué.
    case failed(reason: String)
    /// No hay ninguna que se llame así.
    case unknown
    /// Alguien la borró mientras se leía.
    case deleted
}

extension TaskPage {
    /// `kept` es la última ficha que enseñó esta misma pantalla.
    init(_ view: TaskView?, for ask: TaskAsk, visit: UInt64, kept: TaskSheet?) {
        let waiting = kept.map(Self.stale) ?? .loading
        if ask.answer == .unknown {
            self = .unknown
        } else if let view, view.visit == visit, view.taskId == ask.id ?? ask.written {
            self = Self.of(view) ?? waiting
        } else if let view, view.visit == visit, view.taskId == nil, ask.answer == .opened {
            self = .deleted
        } else {
            self = waiting
        }
    }

    /// La suya. Una recarga que falla no pasa por aquí: el core deja la ficha que había.
    private static func of(_ view: TaskView) -> TaskPage? {
        if let sheet = view.sheet { return .sheet(sheet) }
        guard !view.loading, let reason = view.waiting else { return nil }
        return .failed(reason: reason)
    }
}
