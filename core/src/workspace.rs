//! Entrar a trabajar: lo que hay que traer cuando alguien está dentro, y al
//! cambiar de organización.
//!
//! Estaba repartido por los `useEffect` de la app de Tauri (`AppLayout.tsx`,
//! `useNavData.ts`, cada store). Aquí es un solo sitio, para que una app
//! nueva no tenga que redescubrir el orden.

use crate::Core;

impl Core {
    /// Al entrar, o al arrancar con sesión: abre el stream de eventos, trae
    /// las organizaciones y lo de la que se mira.
    pub async fn open_workspace(&self) {
        let me = &self.seated();
        // El stream primero: lo que cambie mientras llega lo demás ya se oye.
        me.stream().start();
        // Los pedidos no son de una organización: una vez, aparte.
        let requests = me.requests();
        crate::rt::spawn(async move { requests.refresh().await });
        // El muro, una vez: el punto de «nuevo» de su fila no espera a que se
        // abra comunicación.
        let wall = me.wall();
        crate::rt::spawn(async move { wall.refresh().await });
        me.orgs().load().await;
        me.load_current_org().await;
    }

    /// Cambia de organización y trae lo suyo. Una que no es de esta persona
    /// no se acepta, y entonces no se pide nada.
    pub async fn switch_org(&self, org_id: &str) -> bool {
        let me = &self.seated();
        // Con documentación a medio escribir no se cambia: se pregunta antes
        // (`doc_edit`), y cambiar es lo que se hace si contestan que sí.
        if me.docs().held_back(crate::doc_edit::DocLeave::Org { id: org_id.to_string() }) {
            return false;
        }
        if !me.orgs().set_current(org_id) {
            return false;
        }
        me.current_org_changed().await;
        true
    }

    /// Lo que se hace al pasar a otra organización, venga de donde venga
    /// (elegirla, borrar la que se miraba, que te saquen, aceptar la primera).
    pub(crate) async fn current_org_changed(&self) {
        // El documento y la tarea abiertos son de la organización que se deja.
        self.docs().close_now();
        self.tasks().close();
        self.org_skills().clear();
        self.load_current_org().await;
    }

    /// Cambia de lente («asignado a mí», «siguiendo»…) y trae sus tareas si
    /// lo cargado no responde ya a esa pregunta: cada lente es otra pregunta
    /// al servidor, no un filtro sobre lo descargado.
    pub async fn show_lens(&self, lens: crate::mywork::WorkLens) {
        let me = &self.seated();
        me.my_work().set_lens(lens);
        me.my_work().ensure_loaded(me.orgs().state().current_org_id).await;
    }

    /// Enseña también lo terminado, o sólo lo abierto. Lo terminado no se
    /// pide hasta que alguien lo quiere ver.
    pub async fn show_closed(&self, on: bool) {
        let me = &self.seated();
        me.my_work().set_include_closed(on);
        me.my_work().ensure_loaded(me.orgs().state().current_org_id).await;
    }

    /// Back to what "My work" shows before anyone chooses: the lens, where it
    /// looks and whether finished work is in.
    pub async fn clear_work_filters(&self) {
        let me = &self.seated();
        let work = me.my_work();
        work.set_lens(crate::mywork::WorkLens::default());
        work.set_scope(None);
        work.set_include_closed(false);
        work.ensure_loaded(me.orgs().state().current_org_id).await;
    }

    /// Asks again for what "My work" shows.
    pub async fn reload_my_work(&self) {
        let me = &self.seated();
        me.my_work().load(me.orgs().state().current_org_id).await;
    }

    /// Narrows "My work" to a space, folder, or list (or clears it with
    /// `None`) and reloads when the current rows do not already answer it.
    pub async fn show_scope(&self, scope: Option<crate::mywork::WorkScope>) {
        let me = &self.seated();
        me.my_work().set_scope(scope);
        me.my_work().ensure_loaded(me.orgs().state().current_org_id).await;
    }

    /// El árbol, sus marcas de documentación, «Mi trabajo», los contadores y
    /// las últimas líneas de los canales de la organización que se mira, a
    /// la vez.
    pub(crate) async fn load_current_org(&self) {
        let org_id = self.orgs().state().current_org_id;
        // Los pedidos ya están todos: sólo se reparten de otra manera.
        self.requests().org_changed();
        // Los servidores son la misma lista, filtrada por otra organización.
        self.platform().org_changed();
        // Quién anda por la voz es de una organización: la de ahora.
        self.voice().occupancy_soon();
        // Los contadores en su propia tarea, y también sin organización: a
        // quien todavía no es de ninguna hay que enseñarle sus invitaciones.
        let counters = {
            let (core, org_id) = (self.clone(), org_id.clone());
            crate::rt::spawn(async move { core.counters().load(org_id).await })
        };
        let Some(org_id) = org_id else {
            // Sacado de la única que tenía: lo suyo no se queda en memoria. Con
            // un fallo al pedirlas no se sabe, y no se toca nada.
            if self.orgs().state().error.is_none() {
                self.my_work().forget_org();
                self.tree().forget();
            }
            let _ = counters.await;
            return;
        };
        // Las últimas líneas de los canales, en la suya: la lista sale sin
        // adelantos mientras llegan.
        let comms = {
            let core = self.clone();
            crate::rt::spawn(async move { core.comms().load().await })
        };
        // «Mi trabajo» en su propia tarea, para que no espere al árbol.
        let my_work = {
            let (core, org_id) = (self.clone(), org_id.clone());
            crate::rt::spawn(async move { core.my_work().load(Some(org_id)).await })
        };
        // Las marcas después del árbol: son de él, y `load` las vacía al
        // cambiar de organización.
        self.tree().load(&org_id).await;
        self.tree().load_doc_marks(&org_id).await;
        self.docs().load_restored().await;
        let _ = my_work.await;
        let _ = counters.await;
        let _ = comms.await;
        // La bandeja es de la organización: si se ha mirado, la de ésta.
        self.inbox().refresh().await;
        // Y el resumen, si se está mirando.
        self.overview().refresh().await;
    }
}
