/// Lo que dice la lista de «Mi trabajo», todo del core y del mismo momento.
struct WorkContent: Equatable {
    let groups: [WorkGroup]
    /// Clave del catálogo que explica una lista sin filas.
    let emptyReason: String
}

extension CacCore {
    /// Fuera del hilo principal: agrupa y pone nombre al día de cada tarea.
    @concurrent
    nonisolated func workContent(locale: Locale) async -> WorkContent {
        let everything = TaskFilter(query: "", assignee: "", priority: "", tag: "", category: "", area: "")
        return WorkContent(groups: myWorkGroups(filter: everything, locale: locale), emptyReason: myWorkEmptyReason())
    }
}
