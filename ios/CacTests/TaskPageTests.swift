import Testing

@testable import Cac

struct TaskPageTests {
    private let mine = TaskAsk(written: "t1", id: "t1", answer: .opened)

    /// Atrapa: la tarea de Ana pintada a Bob, que entró en el mismo teléfono.
    @Test
    func aSheetOfAnotherVisitIsNotPainted() {
        #expect(page(.of("t1", visit: 1, sheet: .named("t1")), mine) == .loading)
    }

    /// Atrapa: el detalle de una tarea debajo del título de otra, o la que se
    /// estaba leyendo cambiada por la que la tapó.
    @Test
    func aSheetOfAnotherTaskIsNotPainted() {
        let other = TaskView.of("t2", sheet: .named("t2"))
        #expect(page(other, mine) == .loading)
        #expect(page(other, mine, kept: .named("t1")) == .stale(.named("t1")))
    }

    /// Atrapa: una tarea que no llegó enseñada como una sin nada escrito, o
    /// con lo que decía antes y sin avisar.
    @Test
    func aFailureIsSaidAndIsNotAnEmptyTask() {
        let failed = TaskView.of("t1", waiting: "why")
        #expect(page(failed, mine) == .failed(reason: "why"))
        #expect(page(failed, mine, kept: .named("t1")) == .failed(reason: "why"))
    }

    /// Atrapa: «no se pudo» un momento antes de que llegue.
    @Test
    func nothingIsSaidOfATaskThatIsStillLoading() {
        #expect(page(nil, mine) == .loading)
        #expect(page(.of("t1", waiting: "why", loading: true), mine) == .loading)
        #expect(page(.of("t1", waiting: "why", loading: true), mine, kept: .named("t1")) == .stale(.named("t1")))
    }

    /// Atrapa: una pantalla que se cierra sola nada más abrirla, o al volver
    /// de otra, porque el core todavía no tiene ninguna abierta.
    @Test
    func onlyATaskThatWasOpenCanBeDeleted() {
        #expect(page(.of(nil), TaskAsk(written: "t1")) == .loading)
        #expect(page(.of(nil), TaskAsk(written: "t1", id: "t1", answer: .pending), kept: .named("t1")) == .stale(.named("t1")))
        #expect(page(.of(nil), mine, kept: .named("t1")) == .deleted)
    }

    /// Atrapa: a Ana le cierran la tarea porque Bob, que entró después, no tiene ninguna abierta.
    @Test
    func anotherVisitWithoutATaskDeletesNothing() {
        #expect(page(.of(nil, visit: 1), mine, kept: .named("t1")) == .stale(.named("t1")))
    }

    /// Atrapa: una tarea abierta por su referencia que carga para siempre, y
    /// una que no existe que también.
    @Test
    func aReferenceIsFollowedToItsTask() {
        let opened = TaskView.of("t1", sheet: .named("t1"))
        #expect(page(opened, TaskAsk(written: "demo-1", id: "t1", answer: .opened)) == .sheet(.named("t1")))
        #expect(page(.of(nil), TaskAsk(written: "demo-99", answer: .unknown)) == .unknown)
    }

    /// Atrapa: esperar a la última petición para enseñar lo que ya llegó.
    @Test
    func aSheetIsShownAsSoonAsItArrives() {
        #expect(page(.of("t1", sheet: .named("t1"), loading: true), TaskAsk(written: "t1")) == .sheet(.named("t1")))
    }

    private func page(_ view: TaskView?, _ ask: TaskAsk, kept: TaskSheet? = nil) -> TaskPage {
        TaskPage(view, for: ask, visit: 2, kept: kept)
    }
}
