/// Lo que hay que pintar. Es la única forma que tiene una pantalla de llegar al
/// estado del core, y sólo `Ready` lo lleva: una pantalla nueva que reciba un
/// `Ready` no puede enseñar lo de otra persona, ni una carga fallida como vacía.
enum Stage: Equatable {
    /// El core está arrancando.
    case starting
    /// No se pudo leer la sesión guardada: no hay nadie que pintar, y no se ha borrado nada.
    case locked
    case signIn
    case newPassword
    case inside(Inside)

    /// Alguien está dentro, durante una `visit`: lo que una pantalla guarde por su cuenta se va con ella.
    struct Inside: Equatable {
        let visit: UInt64
        let session: Session
        let content: Content
    }

    enum Content: Equatable {
        case opening
        /// No se pudieron cargar sus organizaciones, y no hay ninguna de antes.
        case failed
        case ready(Ready)
    }

    struct Ready: Equatable {
        let orgs: OrgsState
        let tree: TreeState
        let myWork: MyWorkState
    }

    var session: Session? {
        if case .inside(let inside) = self { inside.session } else { nil }
    }
}

extension Stage {
    /// `opened` es la última visita cuyo espacio terminó de cargar, bien o mal.
    init(_ now: Workspace, opened: UInt64?) {
        switch (now.gate, now.session) {
        case (.newPassword, _): self = .newPassword
        case (.signIn, _), (_, nil): self = .signIn
        case (.open, let session?): self = .inside(Inside(visit: now.visit, session: session, content: Content(now, opened: opened)))
        }
    }
}

extension Stage.Content {
    fileprivate init(_ now: Workspace, opened: UInt64?) {
        let ready = Self.ready(Stage.Ready(orgs: now.orgs, tree: now.tree, myWork: now.myWork))
        if !now.orgs.orgs.isEmpty {
            // Una recarga fallida deja lo que esta misma persona ya tenía.
            self = ready
        } else if now.orgs.error != nil {
            self = .failed
        } else if now.orgs.loading || opened != now.visit {
            self = .opening
        } else {
            self = ready
        }
    }
}
