/// Un espacio y a qué se puede acotar «Mi trabajo» dentro de él: el espacio
/// entero y cada lista, con las de dentro de carpetas como «Carpeta / Lista».
///
/// La misma regla que `app/src/lib/scope-options.ts` y `ui/Sheets.kt`; su sitio
/// es el core.
struct ScopeArea: Equatable {
    struct Place: Equatable {
        let label: String
        let scope: WorkScope
    }

    let id: String
    let name: String
    let places: [Place]

    static func all(in tree: TreeState, wholeSpace: String) -> [ScopeArea] { [] }
}

extension [ScopeArea] {
    /// Las que se llaman así, enteras, y de las demás los sitios que se llaman así.
    func matching(_ query: String) -> [ScopeArea] { self }
}
