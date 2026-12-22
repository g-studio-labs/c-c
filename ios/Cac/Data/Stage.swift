/// Lo que hay que pintar. Es la única forma que tiene una pantalla de llegar al
/// estado del core, y sólo `Ready` lo lleva: una pantalla nueva que reciba un
/// `Ready` no puede enseñar lo de otra persona, ni una carga fallida como vacía.
enum Stage: Equatable {
    /// El core está arrancando.
    case starting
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
}

extension Stage {
    /// `opened` es la última visita cuyo espacio terminó de cargar, bien o mal.
    init(_ now: Workspace, opened: UInt64?) {
        self = .starting
    }
}
