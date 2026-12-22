/// Los avisos del core, que llegan en sus hilos y pueden adelantarse unos a
/// otros. Lo que traen no se usa: un aviso sólo dice «vuelve a leer».
final class CoreNotices: CoreListener {
    private let again: AsyncStream<Void>.Continuation

    init(_ again: AsyncStream<Void>.Continuation) {
        self.again = again
    }

    func sessionChanged(session: Session?) { again.yield() }
    func orgsChanged(state: OrgsState) { again.yield() }
    func treeChanged(state: TreeState) { again.yield() }
    func myWorkChanged(state: MyWorkState) { again.yield() }
    func connectionChanged(state: ConnectionState) { again.yield() }
    func changed(what: Changed) { again.yield() }
    func serverEvent(event: ServerEvent) {}
}
