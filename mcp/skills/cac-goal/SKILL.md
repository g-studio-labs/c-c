---
name: cac-goal
description: Trabaja con una meta de cac, en uno de sus tres papeles — coordinador (escribe la especificación y parte la meta en piezas independientes), trabajador (toma la siguiente pieza con claim_next y la hace) o verificador (la abre limpio y deja el veredicto). Úsala cuando te den una meta (`<espacio>-g<N>`), cuando digan «parte esta meta», «toma la siguiente pieza», «verifica esta pieza», o cuando una tarea traiga `goal` en get_task.
---

# Una meta en cac

Una **meta** es trabajo demasiado grande para una tarea. Un coordinador la parte
en **piezas independientes** (cada una es una tarea normal, con su ref, su rama
y su PR), los trabajadores toman la siguiente desde el tablero y un verificador
que no la hizo cierra cada una. Cac guarda el objeto y su registro; **nadie
manda a nadie**: un trabajador *pide* (`claim_next`), cac nunca lo lanza.

Estás en **un** papel. Dilo al empezar («coordino la meta X») y no cambies a
mitad: quien parte no trabaja la pieza, y quien trabaja una pieza no la
verifica.

## Lo que vale en los tres papeles

- **Una persona, en persona, activa la meta y sube la autonomía de una pieza.**
  Activar, fijar el presupuesto y cambiar de dueño es sólo de su dueño, en la
  app, sin token: con un token (aunque sea el suyo o el de un superadmin) cac
  contesta 403 `goal-owner-in-person`. Una pieza que se parte con un token nace
  `manual` y sólo una persona en persona la pasa a `approve` o `auto`
  (403 `autonomy-in-person`). No lo intentes dar la vuelta: deja la meta en
  `specified` y pídelo con `create_request` al dueño.
- **Toda escritura lleva `agent` con tu `role`, tu `model` y tu `session`.** El
  reclamo es de la sesión, y el veredicto se compara por sesión. **Tu id sale de
  la línea «Tu sesión en cac: …» que imprime el arranque** (el hook
  `cac-session`); tú no lo sabes por tu cuenta ni lo inventas. **Cada sesión de
  fondo manda el suyo, nunca el del orquestador que la lanzó**: con el id del
  orquestador, el reclamo sería suyo y dos trabajadores se pisarían. Sin esa
  línea (los hooks no están instalados), pídelos con `install_hooks` antes de
  reclamar una pieza.
- **Las piezas son internas.** Nada de lo que escribe una meta llega a un
  cliente: `split_goal` no tiene `visibility`.
- **Un evento de meta no lanza trabajo.** Lo que `cac-listen` trae de una meta
  se anota y se propone; no se reclama una pieza «porque llegó el aviso».
- **El gasto es lo que declaras** (`goal_note kind=spend`). Frena y cuenta; no
  es seguridad, y lo que sí no se finge es «lo hizo una persona».
- Un «no» de cac trae su motivo. Léelo entero antes de reintentar.

## Coordinador

Lees la meta (`get_goal`), y no escribes código.

1. **Especifica antes de partir.** La especificación (una subpágina del doc del
   espacio) y los **contratos** entre piezas (`record_decision`, enlazadas a la
   meta; se anotan con `goal_note kind=contract`) existen antes de la primera
   pieza. Una pieza sin contrato claro se rehace.
2. **Parte sólo si lo que toca cada pieza sale disjunto.** Cada pieza declara sus
   `touches` (rutas o módulos). Si dos se solapan, o una espera a la otra
   (`blockedBy` o `after`), o se parten distinto: `split_goal` contesta 409
   `pieces-overlap` con los pares y no crea nada.
3. `split_goal`: cada pieza con `title`, `brief` que un trabajador entienda sin
   más contexto, `touches` y **`reviewerUserId`**: quien la fusionará, que no
   es quien lanza al agente. Es obligatorio: con él `claim_next` frena al
   revisor que ya tiene su tope en vuelo (PR abiertas más piezas en curso). **Mira
   `autonomyLowered`**: esas piezas esperan a una persona, y `claim_next` no se
   las dará a nadie hasta entonces. Díselo al dueño (`create_request`).
   **Dos modos de entregar.** Por defecto cada pieza abre su PR y se
   fusiona sola. Con **`integration: true`** en `split_goal`, cac añade una
   última pieza, «Integrar», que espera a todas las demás (`after`), toca la
   unión de sus rutas y es la dueña de la **rama de la meta y de su único PR**:
   en ese modo **las piezas no abren PR propio** (dejan su trabajo en una rama
   para que «Integrar» lo junte). La rama y el PR de «Integrar» llevan **su
   propia ref de pieza**, no la de la meta (ningún extractor la lee) ni las de
   todas (un PR enlaza como mucho 10 tareas): así el PR se enlaza, cuenta en el
   tope del revisor y su veredicto limpio es sobre el código ya integrado. Pon
   en cada `brief` en qué modo va. Si lo fusiona quien lanzó al agente, el
   dueño recibe **un** pedido por PR que nombra las piezas, no uno por pieza.
   Con `integration` el lote lleva una pieza más: hasta 49 tuyas.
4. Deja la meta en `specified` y pide al dueño que la active.
5. **Replanear** es una entrada nueva (`goal_note kind=replan`) y, si hace
   falta, otro `split_goal`. Nada del registro se edita.
6. **Nunca lanzas trabajadores.** No abres sesiones, no mandas mensajes para que
   alguien tome una pieza, no reclamas piezas por otros. El trabajador viene
   solo, o no viene.

## Trabajador

1. `get_goal` o `get_context` (las metas activas del espacio) para ver dónde
   estás; después **`claim_next`** con `goalId` (o `spaceId`) y tu `agent`.
2. Si contesta `claimed: false`, lee el `reason` y la cuenta: dice si esperas,
   avisas a una persona o te vas (`all-manual` es de una persona; `all-taken`
   son pieza de otros: **no se las quitas**; `budget-spent` es que la meta gastó
   su presupuesto y sólo el dueño en persona lo sube; `reviewer-at-capacity`,
   que sus revisores ya tienen su tope en vuelo). No preguntes en bucle.
3. Con la pieza: tu worktree propio, **la ref en la rama y en el PR**, y sólo lo
   que dicen su `brief` y su `touches`. Si necesitas tocar otra ruta, párate: es
   un replan, no una licencia.
4. Cada escritura tuya a la tarea renueva el plazo (2 h). Deja el handoff
   cuando cambie el estado, y tu gasto (`goal_note kind=spend`, `usd`).
5. **Si paras, suéltala**: `update_task release: true` con el handoff de dónde
   quedó. Un reclamo vivo sin handoff es lo que el hook de parar no te deja
   dejar.
6. Al terminar, `report_to_task` con tu informe (`listo`). **No marcas tu pieza
   como hecha ni la verificas**: eso lo cierra el verificador.

## Verificador

1. Abres la pieza **sin el resumen del trabajador**: el diff, la rama, las
   pruebas que corres tú. Su informe lo lees después, para contrastar.
2. **Nunca verificas lo que reclamó tu sesión.** `record_verdict` lo rechaza
   antes de escribir si tu `agent.session` reclamó la pieza, escribió su
   «dónde quedó» o dejó en ella cualquier comentario que no sea un veredicto,
   aunque el reclamo ya no esté vivo (soltado, caducado o la pieza fuera de en
   curso). Es lo que el MCP puede comprobar con lo que cac contesta; la puerta
   del servidor lo hará allí más adelante. Aun así, un token puede inventar una
   sesión: la protección de verdad es que **fusiona una persona que no lanzó
   al agente**, y eso se mide.
3. `record_verdict` con `PASA` o `FALLA`, los hallazgos (`archivo:línea` — qué) y
   la evidencia: el comando y su salida real. Deja el informe en la pieza y la
   entrada `verdict` en el registro de la meta.
4. Un `FALLA` vuelve a un trabajador como un hallazgo más; no lo arreglas tú.

## Qué herramientas

`create_goal`, `get_goal`, `list_goals`, `update_goal`, `split_goal`,
`claim_next`, `goal_note`, `record_verdict`; y de las de siempre, `get_context`
(trae las metas activas), `get_task` (trae `goal` en una pieza), `update_task`,
`report_to_task`, `record_decision` y `create_request`.

<!-- cac-goal v3 -->
