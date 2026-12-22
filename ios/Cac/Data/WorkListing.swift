/// Qué enseña la lista de «Mi trabajo»: las tareas, o por qué no hay ninguna.
enum WorkListing: Equatable {
    case loading
    case groups([WorkGroup])
    /// Hay tareas, pero ninguna es la que se busca.
    case noMatch
    case failed(reason: String)
    case noOrganization
    case empty(reason: String)

    init(_ content: WorkContent?, of ready: Stage.Ready, query: String) {
        self = .loading
    }
}
