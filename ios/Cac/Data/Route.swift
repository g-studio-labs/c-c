/// Una pantalla encima de una pestaña.
enum Route: Hashable {
    /// El detalle de una tarea, por su id o por la referencia con que se la nombra (`proteus-12`).
    case task(String)
}
