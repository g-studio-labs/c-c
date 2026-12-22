/// Los avisos del core, que llegan en sus hilos y pueden adelantarse unos a
/// otros. Lo que traen no se usa: un aviso sólo dice «vuelve a leer».
final class CoreNotices: CoreListener {
    private let changed: AsyncStream<Void>.Continuation

    init(_ changed: AsyncStream<Void>.Continuation) {
        self.changed = changed
    }

    func sessionChanged(session: Session?) { changed.yield() }
    func orgsChanged(state: OrgsState) { changed.yield() }
    func treeChanged(state: TreeState) { changed.yield() }
    func myWorkChanged(state: MyWorkState) { changed.yield() }
    func connectionChanged(state: ConnectionState) { changed.yield() }
    func serverEvent(event: ServerEvent) {}
}
