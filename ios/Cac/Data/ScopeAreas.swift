import Foundation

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

    /// Sin la sala general, que no tiene tareas.
    static func all(in tree: TreeState, wholeSpace: String) -> [ScopeArea] {
        tree.spaces.filter { $0.kind != "general" }.map { space in
            let whole = Place(label: wholeSpace, scope: WorkScope(kind: .space, id: space.id, name: space.name, orgId: tree.orgId))
            let lists = places(space.lists, in: "", of: tree) + space.folders.flatMap { places($0, in: "", of: tree) }
            return ScopeArea(id: space.id, name: space.name, places: [whole] + lists)
        }
    }

    private static func places(_ folder: FolderTree, in path: String, of tree: TreeState) -> [Place] {
        let here = path + folder.name + " / "
        return places(folder.lists, in: here, of: tree) + folder.folders.flatMap { places($0, in: here, of: tree) }
    }

    private static func places(_ lists: [ListSummary], in path: String, of tree: TreeState) -> [Place] {
        lists.map { Place(label: path + $0.name, scope: WorkScope(kind: .list, id: $0.id, name: $0.name, orgId: tree.orgId)) }
    }
}

extension [ScopeArea] {
    /// Las que se llaman así, enteras, y de las demás los sitios que se llaman así.
    func matching(_ query: String) -> [ScopeArea] {
        let sought = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !sought.isEmpty else { return self }
        return compactMap { area in
            if area.name.saysLike(sought) { return area }
            let places = area.places.filter { $0.label.saysLike(sought) }
            return places.isEmpty ? nil : ScopeArea(id: area.id, name: area.name, places: places)
        }
    }
}

extension String {
    /// Sin mirar acentos ni mayúsculas, y sin depender del idioma del teléfono.
    fileprivate func saysLike(_ words: String) -> Bool {
        range(of: words, options: [.caseInsensitive, .diacriticInsensitive]) != nil
    }
}
