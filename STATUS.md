# STATUS

Tracking doc — open items, in-progress work, and decisions from rolling conversations. Update this file when you start/finish work or change direction.

## ⚠️ Los pendientes viven en cac

El 26-sep-2026 se auditó esta sección y **sus tres filas eran falsas**: pedía
verificar una versión que ya no era la última, hacer *merge* de un PR que nunca
existió (aquí se commitea directo a `main`), y un botón «Update Agent» que llevaba
en la app desde el 9-jun. Un pendiente tiene estado, dueño y fecha, y eso es un
tablero: **App** `ca0bfd49-0909-43eb-8135-bc8ecd0f282c` y **Backend**
`91abe433-4d90-4519-93ff-616109ce40c9`, en «Command and control».

## 🟢 Al día

**02-01, en qué navegadores corre la web** (command-and-control-714): mínimo
Safari 17.4, Chrome y Edge 119 y Firefox 128, con un aviso por debajo en vez de
una pantalla en blanco. Recorrida en Firefox y WebKit. **En Safari de verdad, dos
corridas y las dos en rojo**; lo que se cambió después no se ha corrido allí. Se
lanza a mano con `web-browsers.yml`. Detalle y porqué, en `docs/web-browsers.md`.

**2-ene, la web y la app de Tauri son un espejo del core**
(command-and-control-714; sin publicar): cada módulo se pide, se guarda y se
deshace en `cac-core` por una sola puerta, y los stores de React copian lo que
dice.
- **Tareas** (814, `core/src/task_asks.rs`): árbol, tablero, tarea abierta,
  canales de un cliente, colecciones y Actividad. Subir adjuntos sigue en React.
- **Comunicación** (815, `core/src/comms_page.rs`): canales, directos, campana,
  muro y «Por atender». Los grupos privados no se enseñan en la web
  (`Config.page`).
- **Documentos** (816, `core/src/library/`): documentos, sus páginas, los `.md`
  de los repos y las notas. El editor y su reloj de guardado siguen en React.
- **Llamadas** (817, `core/src/call_asks.rs`): quién llama, el timbre, la sala de
  espera, el chat, las grabaciones, las invitaciones y las reuniones. Se queda en
  la página el motor: micrófono, cámara, pantalla y LiveKit
  (`app/src/lib/voice-engine/browser.ts`; en Tauri, `voice.rs`). De paso, sacar a
  un invitado vuelve a funcionar: la identidad iba escapada y el servidor la
  rechazaba.
- **Organización y cuenta** (818, `core/src/org_asks.rs`): usuarios, invitaciones,
  organizaciones y sus permisos, skills, GitHub, perfil, contraseña, dispositivos,
  tokens, passkeys, avisos push, ⌘K e incidentes. Se quedan en la página las
  ceremonias del navegador (WebAuthn y suscribirse a push) y las páginas sin
  sesión (bienvenida, contraseña nueva).

El stream de Tauri no es del core: le pasa **todo** lo que oye (`core_heard`), sin
elegir en la página qué le toca.

**1-ene, grupos privados dentro de Directos: el servidor**
(command-and-control-798): una conversación de varias personas que sólo existe
para sus miembros; quien entra después no lee lo anterior. Sin desplegar y sin
pantalla: las apps instaladas no los reciben (`groups=1` los pide). Deshacer:
desplegar el servidor anterior, que arranca con grupos guardados y no los
enseña.

**1-ene, grupos privados: el core** (command-and-control-798): lista, hilo,
líneas de sistema, crear, renombrar, personas y salir, para todas las apps. Con
un servidor que no los conoce no se ofrecen. Sin pantalla todavía; la fachada
móvil va en `command-and-control-798-mobile`, sobre la línea de Android.

**24-dic, versión única: MCP 1.52.0 y app nativa 0.1.24** (command-and-control-762):
relaciones con tipo (764-766), ligar carpeta o repo a un espacio (760),
`listen wait` con «Mi PC» (761) y marcar «no se espera respuesta» (768). Subida
de versión en PR; publicar (`mcp-release.yml`, después `desktop-release.yml` con
los tres sistemas) lo hace una persona. La app de Tauri (`vX.Y.Z`) y la de
Android no salen en esta tanda. Deshacer el aviso de versión: revertir
`mcp/VERSION` y `desktop/VERSION` en `main`.

**24-dic, `basecamp_mark_person` con token personal**
(command-and-control-768): la marca «no se espera respuesta» se puede poner con
`tasks:manage` y siendo admin de la organización; emparejar a una persona con un
usuario sigue pidiendo una sesión de persona. En `main` (#206); basta con
el backend desplegado.

**24-dic, enlaces con tipo de tarea a documentación** (command-and-control-764
y 765): `satisfies`, `planned_in` y `documents`, a página o sección, con la
versión leída; `get_task` trae primero lo que hay que cumplir, con su texto, y
si cambió. En `main` (#204, #207), revisado y con el backend desplegado; el MCP
y la nativa salen en la versión de arriba. Migración: columnas nuevas en
`graph_links` e índice `idx_graph_links_typed`, sola al arrancar. Deshacer:
`DELETE FROM graph_links WHERE rel IN ('satisfies','planned_in','documents'); DROP INDEX IF EXISTS idx_graph_links_typed; ALTER TABLE graph_links DROP COLUMN IF EXISTS linked_hash, DROP COLUMN IF EXISTS to_title, DROP COLUMN IF EXISTS to_heading, DROP COLUMN IF EXISTS reviewed_at, DROP COLUMN IF EXISTS reviewed_by;`

**23-dic, contexto de cac en el repo de un cliente** (command-and-control-760):
una carpeta o un repo se liga a un espacio en la máquina (`link_space`); los
hooks y `get_context` lo usan, y sin contexto se dice en una línea.
`install_skill` sigue la carpeta de skills enlazada dentro del home. En `main`
(#201): tras instalar el MCP 1.52.0 faltan `install_hooks` y ligar la carpeta.

**23-dic, «Mi PC», lo que dejó la revisión** (command-and-control-757): quitar
un teléfono o desconectar corta su stream al momento; la escucha aguanta un
registro cuya respuesta se perdió; el diálogo dice en el idioma de quien lee por
qué no puede comprobar, deja borrar un acceso dañado y enseña cuándo se vinculó
cada teléfono. En PR, sin publicar.

**22-dic, cac en iOS** (command-and-control-727): `ios/` es la app en SwiftUI
sobre la misma fachada, con lo mismo que Android: entrar, organizaciones, Mi
trabajo con su búsqueda y sus ámbitos, y «Más». La sesión va en el llavero y no
sale del teléfono. Probada en el simulador contra un servidor de mentira, no en
un teléfono; sin firma ni publicar. `ios/scripts/build-core.sh` compila el core
en una Mac, y las pruebas las corre `ios.yml`.

**22-dic, «Mi PC» desde la computadora** (command-and-control-738): el
escritorio tiene «Conectar esta PC» (QR, confirmar el teléfono, quitarlo,
desconectar) y `cac-mcp pc listen|take|reply|status` recibe y contesta. Sale con
el escritorio 0.1.23 y el MCP 1.51.0, sin publicar. El 0.1.23 no se publica
hasta que «Dispositivos» (#187) esté en producción y `/api/v1/auth/sessions`
conteste 401: antes, un teléfono quitado sigue entrando hasta 60 min.

**22-dic, «Dispositivos»** (command-and-control-743/744, en PR, sin fusionar):
ver dónde está abierta la cuenta y cerrar una sesión o las demás, en la web y en
la nativa. Cerrar tiene efecto en la siguiente petición. Migración: tabla
`session_families` y `linked_pcs.connected_by`; se deshace con
`backend/rollback/device_sessions.sql`. Android manda su nombre cuando su
fachada ponga `Config.device`.

**22-dic, passkeys** (command-and-control-745 y 746), en PR: entrar y autorizar
el escritorio con passkey en la web, administrarlas en el perfil y, en la
nativa, el navegador como botón principal. El RP ID y el origen salen de
`PUBLIC_WEB_URL`; tablas nuevas `passkeys` y `passkey_ceremonies`, con
`backend/rollback/passkeys.sql`. Sin desplegar.

**21-dic, la web usa el core** (command-and-control-728): la app de React en el
navegador arranca `cac-core` y sus stores de sesión, conexión, organizaciones y
«Mi trabajo» son espejo suyo, por el mismo puente que el escritorio
(`app/src/lib/core/`). Toda petición con sesión pasa por él y hay un solo stream
por pestaña. **Sin fusionar: `web.yml` despliega al entrar en `main`.**

**21-dic, el core en el teléfono** (command-and-control-726): `mobile/`
(`cac-mobile`) exporta el core a Kotlin y Swift con UniFFI, y `android/` es la
app en Compose con entrar, organizaciones y Mi trabajo. Probada en un emulador
contra un servidor de mentira; sin publicar. Quién está dentro lo decide el core
(ver la nota de abajo), sin regla propia en la fachada, y va sin el módulo de
servidores. Si la sesión caduca con un documento o una nota a medio escribir,
el texto espera en el proceso y vuelve sólo con esa persona. Las pruebas las
corre `mobile.yml`.

**21-dic, el core en el navegador** (command-and-control-725): `cac-core`
compila y corre en wasm sin el módulo de servidores (feature `servers`), y
`wasm/` (`cac-web`) lo expone con `wasm-bindgen`: sesión, organizaciones, «Mi
trabajo», stream y un `request` genérico. En la segunda vuelta, un solo concepto de quién está
dentro (`core/src/person.rs`): al cambiar de persona se cambia todo su estado de
una vez, y la web guarda la sesión donde la guardaba la app de React.

**7-dic, los backlinks salen de `graph_links`** (command-and-control-685):
«Referenciado desde» de una página ya no hace un `LIKE '%page=<id>%'` en cada
lectura; lee las aristas de texto que se escriben al guardar. Las pestañas
(`doc=…&tab=`) y las secciones (`&section=`) pasan a ser destinos, un enlace a
una página en la papelera se conserva, y el relleno al arrancar es por versión
(`graph_link_backfills`). `get_related` del MCP filtra por `rel` y `dir`.

**7-dic, «En vivo» en el resumen** (command-and-control-670): tabla `pins`
por espacio (`/api/v1/pins`, `/pins/working-now`, evento `pin:changed`, que
también salta al guardar una página fijada), el panel en el Resumen de la
nativa (fijados y «trabajando ahora»), fijar desde la cabecera de una tarea y
el menú de una página, y `pin_item`/`unpin_item` en el MCP. La web, después.

**13-dic, el brief de la mañana, encendido y en la nativa**
(command-and-control-601, fases 2 y 3). Encendido en producción para la org
G Studio (`organizations_bk_601`; la vuelta atrás, en la tarea). MCP:
`get_brief` y `mark_brief_seen`; `cac-listen` enseña `brief:ready` sin
actuar; el hook de arranque dice las cuentas del brief sin ver (`cac-hooks
v9`). Nativa: «Hoy» encima de la lista de «Mi trabajo» (`core/src/mywork/today.rs`,
`desktop/src/today.rs`), con los apartados no vacíos en orden fijo, un pedido
que abre «Por atender» y «Visto». Faltan las fases 4 (cierre del día) y 5
(reporte a TCG).

**1-dic, el brief de la mañana en el backend** (command-and-control-601,
fase 1), ya en `main` y desplegado. `day_briefs` (uno por
persona, día y tipo), `users.timezone`, `organizations.daily_brief` (apagado),
el armador cada 5 min en cada réplica (`service/brief.go`, 08:00 locales,
días hábiles), `GET /me/brief`, `POST /me/brief/seen` y el campo `brief` de
`/context?only=inProgress`. Se enciende por organización con el protocolo de
la tarea; faltan las fases 2 (MCP, escucha y hook) y 3 (la nativa).

**27-nov, escuchar a cac** (command-and-control-558): el diario por persona
en el backend, `cac-mcp listen run/follow/ack/install` y la skill `cac-listen`
con las herramientas `install_listener` y `basecamp_awaiting` (MCP 1.34.0, sin
soltar: la release `mcp-v1.34.0` se pregunta a jose). Cómo se escucha, en
`CLAUDE.md` («El MCP es su propio crate»).

**24-nov, «Por atender»: los pedidos de los agentes a una persona**
(command-and-control-500 y 504), en la rama `wt-requests` (worktree
`cac-wt-requests`), sin fusionar. Backend (`domain/request.go`, rutas
`/api/v1/requests`, eventos `request:*`, «espera a…» en la tarea, el tablero y
`get_context`), MCP (`create_request` … `open_request`, `wait_request`) y la
pantalla de Tauri (`/requests`). La app nativa, en la rama
`wt-requests-native`: `core/src/requests.rs` (lista, número, marcas «espera
a…», contestar, `request:open` con su `/opened`) y `desktop/src/requests.rs`
(la fila del panel con el número, la pantalla, la marca en las filas y
tarjetas). Falta que la skill `inbox` y el hook de la escucha lean la bandeja,
y adjuntar captura en «Probar» desde la nativa.

**23-nov, las pestañas de un canal en la app nativa** (command-and-control-489,
subtareas 490–494), en la rama `wt-comms` (worktree `cac-wt-comms`), sin
fusionar. Multimedia, Grabaciones (sólo si el servidor graba), Enlaces y
«Buscar en #canal» funcionan; «Llamar con invitados» crea la llamada y copia
el enlace web —los invitados siguen entrando por la web, decisión de jose—.
Ver una grabación la abre en el navegador con un pase de adjuntos; descargarla
la guarda donde se elija. Lógica en `core/src/channel_tabs.rs`, pantalla en
`desktop/src/channel_tabs.rs`.

**20-nov, Plataforma entra en la app nativa: fase 0, los cimientos**
(command-and-control-450, de la 444), en la rama `wt-platform` (worktree
`cac-wt-platform`), sin fusionar. Diseño en cac: «Diseño · Plataforma en la
app nativa».
- **Core:** `core/src/platform/` — `Core::platform()` (servidores de la
  organización que se mira, entrar/salir, abrir uno; sólo un módulo en
  pantalla a la vez) y `Core::agent()`, el cliente del agente con las reglas
  de `app/src/lib/agent.ts` (pase por servidor con 60 s de margen, un
  reintento en 401, 10 s de plazo, sonda a `/nodes` en 4 s; a los agentes sin
  identidad se les sondea y se escribe `agent-status`). El número del riel
  sale de la misma lista.
- **Escritorio:** el riel abre Plataforma; panel con «Servidores» y sus puntos
  de estado (Actividad, Diagnóstico, Usuarios —superadmin— y DevTools,
  apagadas); tabla de servidores en lectura. `desktop/src/platform.rs` (lo del
  sistema operativo) pasa a llamarse `system.rs`.
- **`ops/` (`cac-ops`):** SSH y llavero, fuera de Tauri y sin interfaz; Tauri
  los envuelve. CI `ops.yml`; `scripts/test-changed.sh` lo conoce.

**18-nov, `cac-mcp` se reparte, se instala con una línea y avisa de sus
versiones** (command-and-control-388, paso 2), en la rama `wt-mcp2`, sin
fusionar. **Nada publicado todavía: ni etiqueta, ni release, ni se ha lanzado
el workflow.** Cortar la primera es decisión de jose.
- **Dónde sale:** releases de este mismo repo, etiqueta `mcp-vX.Y.Z`, **nunca
  «latest»** (el actualizador de la app de Tauri lee `releases/latest`). Un
  binario suelto por plataforma (`cac-mcp-linux-x86_64` estático con musl,
  `cac-mcp-macos-arm64`, `cac-mcp-macos-x86_64`, `cac-mcp-windows-x86_64.exe`)
  y `SHA256SUMS`. Workflow `mcp-release.yml`, sólo a mano, con las pruebas por
  delante; se niega si la etiqueta existe.
- **La última versión** se lee de `mcp/VERSION` en `main`. El MCP lleva su
  propia línea de versiones desde 1.33.0.
- **Instalar:** `curl -fsSL https://raw.githubusercontent.com/g-studio-labs/c-c/main/scripts/install-mcp.sh | sh`
  (Windows: `irm …/scripts/install-mcp.ps1 | iex`). Comprueba el SHA-256 y, si
  no coincide, no instala. A `~/.local/bin/cac-mcp`, sin root, sin tokens.
- **Actualizar:** nunca solo. `cac-mcp` pregunta una vez al día, de fondo, y se
  lo dice al agente con la orden (`cac-mcp update`); `update --check` sólo
  informa; `--version` dice la instalada y, si la sabe, la que hay.
- **En la app nativa:** «Claude Code» del menú de la cuenta abre una ventana
  que dice si está, qué versión, si hay otra, y lo instala o actualiza con la
  misma lógica (`cac_mcp::update`); un punto en el menú cuando hay versión
  nueva. No crea ni enseña tokens.
- **Sin correr nunca:** el script de PowerShell, los binarios de macOS y
  Windows, el build con musl (no hay `musl-gcc` en esta máquina; `mcp.yml` lo
  compila en cada push) y el workflow de la release.
- **Hasta que exista la primera release**, la línea de instalar contesta
  «could not download … (is version 1.33.0 published?)»: `mcp/VERSION` ya dice
  1.33.0 y esa release no existe.
- **Sin tocar, a propósito:** `ConnectMcpDialog.tsx` de la app de Tauri sigue
  registrando `cac --mcp`.

**17-nov, el MCP es su propio binario, `cac-mcp`** (command-and-control-388), en
la rama `wt-mcp`, sin fusionar, sin release y **sin repartir todavía**. El
servidor MCP sale de la app de Tauri a su crate, `mcp/` (como `core/` y
`desktop/`: sin workspace), que no enlaza Tauri, GTK ni WebKit.
- **Hecho:** `cac-mcp` sin argumentos sirve MCP por stdio y `--version` dice la
  suya (empieza en 1.33.0, la de la última app). `cac --mcp` sigue igual para
  quien ya lo tiene instalado: la app usa el crate por ruta y anuncia su propia
  versión. Mismas herramientas, mismos esquemas, mismos textos; las pruebas del
  MCP se mudaron con él y ahora **corren en el CI** (`mcp.yml`), que antes no.
- **Lo que se mudó con él**, porque lo necesita y no es de Tauri: Ansible y
  `cac provision` (el binario suelto hace `request_provisioning` entero: el
  ensayo corre en la máquina), `op read`, el agente SSH, comprimir imágenes y
  PDF, leer un fichero soltado y limpiar el entorno de la AppImage. La app los
  usa desde `cac_mcp::…`; en `app/src-tauri` quedan los comandos de Tauri.
- **Quién sirve:** sólo `cac --mcp` se fía de `APPIMAGE` y `OWD`; el binario
  suelto vigila su propio ejecutable para avisar de que quedó viejo.
- **El paso siguiente** (repartirlo, instalarlo, actualizarlo) está hecho en
  `wt-mcp2`: ver arriba. Los textos que decían «this cac app ships» dicen
  ahora «this MCP server ships», que vale en los dos anfitriones.
- **A mano:** `rust-platforms.yml` compila y prueba `cac-mcp` en macOS y
  Windows; no se ha lanzado.

**17-nov, cac de escritorio nativo en GPUI** (command-and-control-373), en la
misma rama del core (`command-and-control-366-rust-core`, sin fusionar y sin
release). Desde el 14-nov todo el trabajo va a esta app y la de Tauri queda
congelada: lo que se le vea se anota como requisito, no se arregla. Vive en
`desktop/` (`cac-desktop`, GPUI Kit 0.9.1 fijado) y no decide nada: toda regla
va a `core/` con su prueba. Primera entrega: «Mi trabajo» completo.
- **Hecho, en la rama** (cada fase con su «dónde quedó» en cac; ninguna está
  `done` porque nada se ha publicado):
  - **Viabilidad (374) y core (375):** organizaciones, árbol, detalle y
    cambios de tarea, stream de eventos, textos, contadores.
  - **Carcasa (376):** entrar, «olvidé mi contraseña», cambio obligado; el
    sidebar entero de la app de siempre (riel con sus módulos, organización,
    árbol con filtro, menú de la cuenta, barra de arriba), el panel que se
    pliega y se asoma, y la campana y el riel contando lo pendiente.
  - **«Mi trabajo» (377, 379, 382):** lista, tablero con arrastre entre
    columnas (respeta el flujo de cada tarea) y calendario (mes con el detalle
    del día, semana, «Por programar», arrastrar para poner fecha). Pulsar un
    espacio, una carpeta o una lista acota sin cambiar de vista, y la
    documentación del nodo está a un clic con cualquier ámbito (372).
  - **Detalle de tarea (378):** página completa; estado, prioridad, fecha,
    etiquetas (también crear una), responsables, título en el sitio,
    descripción y comentarios en un editor de markdown con la barra de la app
    de siempre, menciones, adjuntos con miniaturas, subtareas, y los avisos de
    sistema aparte, en «Actividad» (decisión 216e3391).
  - **Instaladores (380):** identidad propia («CAC Nativa», provisional),
    `.deb` y `.tar.gz` en Linux, `.dmg` y NSIS escritos sin ejecutar, y
    `desktop-release.yml` sólo a mano, sin publicar nada.
- **Como la app de siempre:** texto a 14 con Inter e Iosevka dentro del
  binario (decisión 8fc8ce7b), `text-xs` a 13/18 y las alturas de línea de
  Tailwind (`theme::Leading`), y una pasada de estilos con capturas sobre
  todas las pantallas. Lo que la de Tauri tiene y aquí no tiene pantalla
  detrás se pinta en su sitio y dice «Todavía no está en esta app».
- **Toca el servidor, sin desplegar (383):** cambiar de estado una tarea
  interna deja una línea de sistema interna con quien lo hizo, y esas líneas
  no salen en las búsquedas. Sólo sale al fusionar a `main`, y el backend va
  antes que la app.
- **Toca el servidor, sin desplegar (387):** un padre no se termina ni se
  cierra con subtareas abiertas, en toda organización y por las dos puertas
  (tablero y reportes): 409 `subtasks-open` con el motivo y la cuenta en la
  frase. Deja sin efecto la opción «terminar pide subtareas terminadas» de la
  organización (el campo se guarda y ya no se consulta; el interruptor de la
  app de Tauri queda sin hacer nada). El core lo sabe antes de pedir, y el
  escritorio dice siempre por qué: columna en rojo y aviso al soltar, motivo
  bajo la opción en el selector de estado. Borrar una tarea con subtareas lo
  avisa en una caja aparte. El MCP pasa la frase del servidor además del
  código, y eso sólo sale con una release de la app de Tauri.
- **Comunicación, en lectura (394–397):** el riel cambia el panel por los
  canales y directos de la organización, y elegir uno deja delante su
  conversación: páginas de 50 hacia arriba sin saltos, en vivo por el stream
  (nuevos, editados, retirados, reacciones), turnos y días, líneas de cac,
  citas que llevan a su mensaje, imágenes con la sesión, palomitas en
  directos y «Mensajes nuevos» leyendo arriba. Se marca leído al abrir y al
  llegar algo estando abajo; leyendo arriba, al bajar.
- **Comunicación, escribir (406–410):** la caja es el campo del kit con
  fichas dentro del texto: `@` pone a la persona como ficha que vale su
  enlace, y un fichero pegado, soltado o elegido con el clip queda como ficha
  que vale su cita. Enter manda y baja al final, un borrador por
  conversación, responder con su barra, corregir en el sitio, retirar
  preguntando, reacciones con su selector y pastillas pulsables, y un visor
  de imágenes sobre la ventana que recorre las del chat con las flechas.
  Fuera: `#` para citar tarjetas y fichas al corregir. Las reacciones van
  con su imagen de Noto, en color (411); un ❤️ dentro del texto sigue gris
  (trampa ca5c0caa). La caja va en una línea: clip, texto y Enviar.
- **Comunicación, avisos (412–416):** un mensaje nuevo sale como aviso del
  sistema —mención o respuesta siempre, lo demás si el canal se sigue y no
  se tiene delante, sin repetir por correcciones ni retiros— y pulsarlo
  lleva a su organización y conversación. Suena (gota o dos notas, `cpal`,
  sin salida de audio sale igual). Cada canal se sigue o se silencia desde
  su cabecera, y silenciado calla de verdad salvo menciones y respuestas. La
  campana abre la bandeja plegada por conversación, con pestañas, marcar
  leído y el interruptor del sonido. La puerta local: `scripts/test-changed.sh`
  (417).
- **Llamadas, ver vídeo (437–440, 20-nov):** la sala enseña las cámaras de
  los demás sobre su cara y la pantalla compartida en el escenario, con la
  tira de caras, foco por clic y pantalla completa; minimizada no recibe
  vídeo. Los fotogramas van del motor (`voice/src/video.rs`, ya reducidos y
  en BGRA) a la vista (`desktop/src/voice_video.rs`) sin pasar por el core.
  Una cámara silenciada desde el navegador vuelve a la cara (en Tauri se
  quedaba congelada). Publicar cámara y pantalla, todavía no. Falta probarlo
  con jose y una segunda cuenta (442) y medir los 60 fps en ventana (441).
- **En curso:** dar comportamiento a lo pintado sin él en el detalle (editar
  «dónde quedó», añadir subtarea, mover de lista, borrar, retirar) y en la
  carcasa (⌘B y panel recordado, idioma del sistema en macOS y Windows, crear,
  renombrar y borrar nodos del árbol).
- **Falta decidir (jose):** nombre definitivo, firma de los instaladores y
  dónde se publican; cuándo se fusiona a `main` y se corta la release.
- **No entra en la primera entrega:** llamadas, servidores, notas, buscador global y el panel de avisos; siguen
  en la de Tauri.
- **Cómo se mira:** `cd desktop && cargo run --release`. Su sesión va aparte
  de la de Tauri (`~/.local/share/cac-desktop`): se entra una vez en cada una.

**14-nov, empieza el core en Rust compartido** (command-and-control-366), en
la rama `command-and-control-366-rust-core`, que no se fusiona hasta tener la
base, la sesión y «Mi trabajo». La lógica del cliente se muda por rebanadas a
`core/` (`cac-core`, sin interfaz) para que la consuman el escritorio, Android
y el MCP. Diseño y lo decidido (Android primero, la web se retira al llegar el
móvil, GPUI al final), en cac: «Diseño · Core en Rust compartido», en App.
- **Hecho, en la rama:** el crate y su `cargo test` en `app.yml` (367); la
  sesión en el core, con refresh único por proceso y el par guardado antes de
  usarse (368); el escritorio usándola, sin tokens en `localStorage` (369);
  «Mi trabajo» en el core con su contrato contra el backend (370); y
  `mywork.store.ts` de espejo, más la feature `uniffi` comprobada en el CI
  (371).
- **Falta antes de fusionar:** probarlo a mano con la app abierta (la sesión,
  la migración desde `localStorage` y «Mi trabajo»). Lo que no se portó:
  `scope-options` y las opciones de los desplegables del filtro, que dependen
  del árbol y siguen en TypeScript.
- **Después:** Android, y decidir qué pasa con el MCP (propuesta en la página
  de diseño).

**14-nov, publicada la v1.33.0** (sólo app): los vencimientos con el día de la
organización (363), el clic en un espacio del árbol enseña sus tareas en «Mi
trabajo» y su documentación queda en el menú (command-and-control-364), y
cambiar una tarea de lista desde su detalle pregunta siempre
(command-and-control-365). Falta la revisión visual de jose de las tres, y
poner la zona de cada organización.

**13-nov: un vencimiento se mide con el día de la organización**
(command-and-control-363). «Hoy» es el de la zona de la organización (sin
zona, el reloj de quien mira); lo que vence hoy va en ámbar y rojo desde
ayer, igual en tarjetas, lista, «Mi trabajo» y calendario; a quien está en
otra hora se le dice de quién es el día (escrito en el detalle, al pasar el
cursor en tarjetas y filas).
- **Publicado en la v1.33.0**; falta la revisión visual de jose.
- **Falta:** poner la zona en Dwit México, G Studio y Nuke AI (hoy vacía en
  las tres: hasta entonces nada cambia salvo el ámbar de «hoy»).

**13-nov, en `main`: las notas de agentes no las lee el cliente y van aparte**
(command-and-control-359, decisión 2c342250; salió de Portento, donde el
cliente ve el tablero: 252 comentarios a su vista, ninguno interno).
- **Desplegado (backend):** un comentario que entra con un token es interno
  si no dice nada y queda marcado `via: mcp`. Vale con cualquier versión del
  MCP. Comprobado en producción.
- **Publicado en la v1.32.0:** la pestaña «Notas de agentes» del hilo de una
  tarea, con de quién es el agente (falta la revisión visual de jose), y
  `visibility: public` en `add_task_comment` / `commentVisibility` en
  `update_task` para hablarle al cliente a propósito.
- **Sin resolver:** los comentarios anteriores no se pueden separar (no quedó
  guardado cuáles escribió un agente) ni pasar a internos.

**12-nov, en `main`: Jira y fuentes externas en cac, parte 0 y fuentes del espacio**
(command-and-control-352; diseño «Jira y fuentes externas en cac» en el
espacio, decisión 0caaffbe: cac es la fuente, Jira y Notion son copias).
- **Publicado en la v1.31.0:**
  - la clave de un tracker de fuera (`PROTEUS-165`) lleva a la tarea de ese
    ticket, con la línea **Jira:** por delante del título y de las citas;
    `proteus-165` sigue siendo la ref. También desde el MCP (`get_task`);
  - el tablero y el detalle de una tarea llevan sus `keys`;
  - una decisión copiada de fuera guarda `sourceUrl` y `sourceAuthor`, y la
    misma fuente no entra dos veces.
- **Desplegado (backend), 354:**
  - `GET`/`PUT /task-spaces/{id}/sources`: las fuentes de un espacio (su
    tablero de Jira, las páginas de Notion, su registro de reglas) y
    `POST …/sources/{id}/synced`, hasta cuándo se leyó cada una;
  - con un registro apuntado (`role: rules`, la página de cac y su patrón,
    `R-\d+`), una regla citada en un texto del espacio es una arista a la
    sección que **es** esa regla, y `GET /graph/rule/R-012` la encuentra.
- **Desplegado (backend), 355:** el detalle de una tarea dice cuál es su
  ticket (`tickets`: el de su línea **Jira:**, o el de su título).
- **Espera release de la app:** `get_space_sources`, `set_space_sources` y
  `get_related R-012` en el MCP; `tracker` en `get_task` y la skill
  cac-work v27, que lee el ticket, su épica y los comentarios posteriores al
  handoff y propone sus decisiones con la fuente.
- **Desplegado (backend), 356:** `rules-copy` como fuente (la copia del
  registro que lee el cliente en Notion), y la corrección de un comentario
  ya copiado entra sustituyendo a la que había (`supersedes` + la misma
  `sourceUrl`).
- **Espera release de la app, 356:** la skill `cac-catch-up` (puesta al día
  de un espacio: lee Jira y Notion desde el cursor, propone todo en una
  tabla, escribe sólo lo aprobado, nunca en el tracker, y mueve el cursor
  sólo si terminó). `install_skill` la instala con las otras dos. Probada en
  seco contra PROTEUS (sólo lectura), no con un agente de punta a punta.
- **Falta:** el registro de reglas de TCG como página (357, lo carga jose desde
  la sesión de TCG) y decidir el webhook con una semana de datos (358).

**11-nov, en `main`: cac como segundo cerebro, fases 0 y 1**
(command-and-control-346; diseño «cac como segundo cerebro» en el espacio,
decisión 7b3cc169).
- **Desplegado (backend):**
  - el mapa de `get_context` sólo lleva los incidentes abiertos y cuenta los
    arreglados (de ~45 000 a 23 066 caracteres en Command and control);
  - `/agents/usage` cuenta las llamadas del MCP por herramienta y lo que
    enseñan los hooks frente a lo que se abre;
  - `GET /graph/{kind}/{id}`: lo relacionado con cualquier cosa, en los dos
    sentidos, con `graph_links` para lo que nombra cada texto.
- **En el repo, ya corriendo aquí:** hooks v3, que sólo enseñan incidentes de
  la org del repo, no leen los avisos del sistema y no vuelven a enseñar lo ya
  recortado.
- **Sale con la próxima release de la app:**
  - el MCP en JSON compacto, con `annotations`;
  - `update_task comment`, `get_related` y `agent_usage`;
  - la skill cac-work v26.
- **Después:** una semana de datos de `agent_usage` antes de la Fase 2 (temas
  con alias) y la 4 (vigencia); la Fase 3 (app) se revisa por rebanadas.

**5-nov, en `main`: cac sin que nadie lo recuerde** (command-and-control-314,
plan aprobado por jose). Medido en las 3 sesiones de crossfire: 16 «usa cac»
con 317 llamadas a cac hechas; 12 eran escrituras que no se veían.
- **Desplegado** (backend + web): un superadmin en persona ata una
  instalación de GitHub que llegó sin org (`e2b9db2`; la de
  `CrossfireTheChilamGroup` está así en producción), y `inProgress` lleva las
  claves de Jira que nombra cada tarea (`fd6c5ce`).
- **En el repo, ya corriendo aquí**: `cac-wrote` (cada escritura en cac, una
  línea en la terminal) y `cac-prompt` trae el «dónde quedó» de la tarea o el
  ticket que nombras.
- **Sale en la próxima release de la app**: `install_hooks` (los hooks globales
  para todos los repos, más `cac-mirror` con Jira y el handoff sin commits),
  skill `cac-work` v23.

**3-nov, en `main`: gstd como servidor de cac, fases A y B**
(command-and-control-300; diseño en la página «Diseño · gstd como servidor
de cac» del espacio). Lo que pixel-vps enseñó, corregido en `infra/ansible`:
- **A** (301, `acf1674`): kubeconfig para el usuario de operación (antes sólo
  root), `local-path` como StorageClass por defecto, `metrics-server`, y los
  addons a su última versión con el mismo menor de k8s que pixel-vps (1.35.10,
  Cilium 1.19.10, MetalLB 0.16.1, Envoy Gateway 1.9.3, CNPG 1.30.1, helm 3.22).
  La compatibilidad de cada addon con el menor de k8s es una tabla en la prueba
  `every_addon_supports_the_kubernetes_minor`: una versión fuera de ella no
  compila.
- **B** (302, `b1139c4`): **un certificado por zona** (`certificates`), por
  DNS-01, nunca uno compartido con una lista de hosts; el wildcard de la zona
  se emite antes de mudar nada. `certificates` no crea DNS (incidente
  80e773bb). Rutas desde cualquier namespace, solver http01 para dominios de
  fuera, listener TLS del TURN y puertos UDP opcionales.
- En cac: plantilla «Kubernetes (kubeadm)» y gstd con ella, `certificates:
  [gstd.guz-studio.dev, guz-studio.dev]`. Decisiones: S3 para CNPG, el
  estándar del runner dwit-kb replicado para G Studio, y la definición del
  runner en `g-studio-labs/actions-runner`.
- **C** (303) **aplicada el 3-nov**: CNPG 1.30.1 con plugin barman-cloud,
  clúster `postgres` de una instancia en `data` (base `cac`, rol `cac_user`),
  WAL y backup diario al bucket `guz-cnpg-backups` (Terraform). Restauración
  probada: un Cluster temporal desde S3 trajo una marca escrita después del
  backup. El verify espera 30 min (`29c13ed`): el primer arranque tardó 19.
- **D** (304) **aplicada el 4-nov**: Valkey 9.0.7 oficial por digest en
  `data` (`08d2cfb`), contraseña por config montado, AOF en un PVC de 2Gi,
  sin Sentinel. Persistencia probada borrando el pod.
- **E** (305) **aplicada el 4-nov**: `c-c` pasa a la org `g-studio-labs`
  (imágenes en `ghcr.io/g-studio-labs/c-c`, `bbb361a`); runner `gstd` de ARC
  con la GitHub App de la org, definido en `g-studio-labs/actions-runner` e
  instalado con el playbook `runner` (`b394677`). Smoke en verde. La salida
  IPv6 de gstd cortaba las descargas de GHCR: `block_ipv6_egress` (`5e0a4c1`).
- **F** (306) **aplicada el 4-nov**: cac corre en gstd (namespace `cac`,
  base aún vacía) desplegado desde el runner `gstd` (`deploy-gstd` en
  backend/web/transcriber, `GSTD_DEPLOY=true`). **Ningún secreto en GitHub**:
  los pone el playbook `cac-secrets` desde el ítem «cac prod» de 1Password
  (la cuenta Familia no permite service accounts; decisión ace5261d). pixel-vps
  sigue en producción hasta la mudanza (G, 307).
- Una petición cuya verificación falló se puede **volver a verificar**
  (backend `9c0b2f3`, desplegado; botón en la app `42fb580`, sin release).
- **C** (303, `ff815c9`): Postgres como playbook propio `cnpg` (operador
  1.30.1, plugin barman-cloud, una instancia en `data`, WAL y backup diario a
  S3 con verify) y `infra/terraform/cnpg-backups`. Sin aplicar: faltan el
  bucket y los secretos.
- **309** (`b573cc8` backend desplegado, `1e938fd` app sin release): una
  ejecución que muere antes de arrancar Ansible (1Password no contesta) ya no
  gasta la autorización: la petición vuelve a aprobada; y `op read` insiste
  tres veces si 1Password rechaza la conexión.
- **A y B aplicadas en gstd** (petición `93bed71b`, verify en verde): k8s
  1.35.10, addons al día, `local-path`, metrics-server, y los certificados
  `*.gstd.guz-studio.dev` y `*.guz-studio.dev` emitidos. Dos incidentes más
  por el camino (ee440236, 6ac2ad5d), arreglados.
- Pendiente: aplicar C (bucket y secretos de jose), y D–H.

**2-nov (noche), en `main`: la tanda antes de la release** (295–299, un
commit por pieza; el backend ya está desplegado).
- **Releases** (295, decisión «marca y avisa»): el evento `release` guarda
  sus commits; cada commit trae `releasedIn`, lo que salió entero lleva
  `shipped` en el mapa y en los incidentes, la tarea recibe una línea, y la
  sesión arranca con «Ya salieron: ciérralas». cac-work **v22**. **Falta que
  jose suscriba el evento Release en la GitHub App.**
- **`cac-edit`** (296): al editar un fichero, los incidentes cuya prueba
  guardián vive ahí. Los `guards` viajan en el listado.
- **Subtareas** (297): la búsqueda dice de qué tarea cuelga una; «Mi
  trabajo» trae las de una persona con su madre.
- **kubernetes** (298): su consola y la pestaña Provisioning (sale con la release).
- **`host-mismatch`** (299): el ensayo avisa si `public_ip` ≠ host.

**2-nov, en `main`: lo que mordió se registra y se encuentra al tocarlo**
(command-and-control-289). Un **incidente** es un registro, como una
decisión: cuelga de un nodo y se ata a **servidores** y **áreas**, con los
commits que lo arreglan, la prueba que lo guarda, su tarea y su estado
(abierto/arreglado). Título y cuerpo no se editan (se sustituye); el estado
cambia y lo demás se añade. Lo encuentran la búsqueda (por el nombre del
servidor aunque el cuerpo no lo diga), el mapa (`incidents` de cada nodo),
`list_incidents`, `get_server_config` / `request_provisioning` y la pantalla
del servidor. Hooks: la sesión enseña las trampas abiertas, y `cac-prompt`
inyecta los incidentes de lo que nombra el prompt. Además, el lector de
`search_misses` (sólo admin) para la revisión del 4-nov. Skill cac-work
**v21**: `remember as:"trap"` deja de anunciarse. Migrados los 16 de la 283 y
las Trampas (20 incidentes, 2-nov). Falta la release.

**2-nov, en `main`: la búsqueda de un agente, sin embeddings**
(command-and-control-294, decisión 0069081d, que sustituye a la 82f9678a). La
revisión de `search_misses` no encontró ningún fallo por sinónimos. Lo que
fallaba de verdad: un **id pegado** ahora encuentra lo que nombra; cada palabra
larga se busca también por su **raíz** (`spanish_stem`, sólo en la consulta:
«publicación» encuentra «publicar»); y si todas las palabras juntas no dan
nada, sale lo que casa con **alguna**, marcado `partial` (el MCP lo avisa) y
guardado también como búsqueda fallida.

**31-oct (noche), en `main`: un agente pide aplicar y cac sigue el protocolo**
(command-and-control-283, decisión 4d28f4ab). Cada playbook declara su riesgo
(`read`/`change`/`destructive`) con su `verify` y su `rollback`. Un agente pide
(`request_provisioning` o `cac provision request`), su máquina corre el ensayo
(`--check --diff`) y el backend lo evalúa con banderas. **Sólo una lectura
limpia va pre-autorizada**; lo que cambia lo aprueba una persona **en persona**
en la pestaña Provisioning (lo destructivo, escribiendo el nombre del
servidor), **también en un servidor de pruebas, como simulacro**. Se corre con
`cac provision run --grant`: autorización de un uso, 15 minutos, atada a
playbook y versión de la config, y después su `verify`. Un token ya no abre
una ejecución sin autorización. Backend **desplegado**; la app, **sin
release**. Falta el simulacro en gstd (E).

**31-oct (tarde), en `main`: la config de un servidor vive en cac**
(command-and-control-272). Plantillas de servidor (una secuencia de playbooks
de `infra/ansible` + variables + los nombres de los secretos que exige) y una
config versionada por servidor, con sus secretos **sólo** como referencias de
1Password; cada ejecución guarda la versión y la foto de lo aplicado. Se edita
igual en la pestaña Provisioning y por MCP (`servers:manage`), que configura
pero no aplica. `infra/ansible` ya no lleva inventario ni referencias
(manifiesto v2); la app y la nueva `cac provision run|plan` generan el
inventario de un host con la config de cac. Backend **desplegado**; la app,
**sin release**. Falta registrar gstd en cac y crear su plantilla y config.

**31-oct, en `main`: `infra/ansible`, lo que cac sabe aprovisionar**
(command-and-control-260). Roles y playbooks para dejar un servidor como Swarm +
Traefik (wildcard `*.<dominio>` por DNS en Cloudflare) o como Kubernetes con
kubeadm igual que pixel-vps (Cilium, MetalLB, Envoy Gateway, cert-manager, a sus
versiones), cada uno con verificar y desmontar; `cac.playbooks.yml` para la
pestaña Provisioning y un `Makefile` con `op run` para la terminal. El primer
servidor es **gstd** (VPS de pruebas): ya tiene ufw, Docker y Swarm, aplicados
dos veces (la segunda, sin cambios). **Falta** el token de Cloudflare para
Traefik, probar R7 desde la app (nunca se había corrido contra un servidor de
verdad), y después la fase de Kubernetes. Una prueba de Rust guarda que el
manifiesto se pueda correr y que sus referencias de 1Password sean las de
`secrets.env`. Decidido: kubeadm, no k3s, para un Kubernetes nuevo. Y la skill
**cac-work v18** (command-and-control-270): diseño escrito en cac antes de
construir, un brief por subtarea para que otra sesión la ejecute, y evidencia
corrida antes de decir «hecho».

**29-oct, en `main`, esperando release: secciones con identidad y decisiones
enlazadas** (MCP #91). Cada título de una pestaña o una página tiene un id en
el servidor (`doc_sections`), reconciliado en **toda** escritura dentro de su
transacción (`domain.ReconcileSections`: pista declarada, mismo título, texto
parecido ≥0,6). Renombrar, mover o restaurar conserva el id; quitar una
sección la marca con su último título. Una decisión se enlaza a varias tareas
y secciones (`decision_links`, append-only: quitar marca, no borra); la
sección dice qué decisiones la sostienen (`get_doc`, `get_context`, la marca
junto al título en la app), y la tarea las suyas (cajón, `get_task`). MCP:
`sectionId`, `renameTo`, `link_decision`; skill v17. El backend ya está
desplegado. Trampa encontrada: casar títulos pintados con secciones **por
orden de pintado** falla en el modo estricto de React (pinta dos veces); se
casa por la línea del título (`sectionsByLine`).

**27-oct, v1.24.0: las notas se escriben como en Notion** (App #238). Los
```` ```mermaid ```` se dibujan dentro del editor (`code-block.tsx`; antes sólo
en el modo lectura, que las notas no tienen). `/page` crea una subpágina de la
nota abierta, deja un bloque de página (`page-block.ts`, el título se pone al
día al abrir: `lib/page-titles.ts`) y entra con el título seleccionado; las
hijas sin enlazar salen en «Subpáginas». **Un clic abre un enlace en todos los
editores** (antes Ctrl+clic), y una burbuja al pasar el ratón lo edita o lo
quita (`link-bubble.tsx`). Plegar por encabezado desde el asa
(`heading-fold.ts`, sólo vista), chevron grande en los colapsables y el bloque
arrastrado atenuado (`drag-source.ts`). Trampa encontrada: tiptap **enfoca el
editor al montarlo salvo con `autofocus: false` explícito**; el `undefined` por
defecto le robaba el foco al título.

**23-oct, v1.21.0: el build en el servidor ve las redes del servicio**
(agente v12, Backend #224). El constructor `cac-build` se une a las redes
*attachable* del servicio mientras construye y corre con `--network host`,
así que un `RUN` llega a `boaty-postgres:5432` por dentro. Se separa al
acabar, bien o mal, y avisa en el log de las redes que no son *attachable*.
Medido en local: el buildx de `docker:27.5-cli` ya da el entitlement
`network.host`, y sin `--network host` el `RUN` no resuelve. La cola por
servidor ya existía (`ClaimNext` + un trabajo a la vez). Falta: «Update agent»
en boaty y un build de «web boaty staging». De paso: `claim` con un token
personal daba `endpoint-not-scoped` (arreglado, #212).

**22-oct, en `main`, esperando release: un agente escribe en canales y
directos** (MCP #221). Permiso nuevo `chat:write` (escribir en un canal, abrir
un directo y escribir en él; ni editar ni retirar). Cada mensaje de un agente
queda con `via: mcp` y la app lo enseña «vía agente», también cuando sigue a
uno de la misma persona (`lib/same-voice.ts`: antes se agrupaba y perdía la
cabecera). MCP: `send_message` (a un canal por nombre o id, o a una persona por
usuario) y `read_messages` (lo último, sin abrir nada). Skill v14. Para usarlo
hay que dar `chat:write` al token del MCP.

**22-oct, en `main`, esperando la próxima release de la app: los agentes y
cac como memoria** (MCP #205, con quince subtareas; el plan ordenado en la
tarea). Primera tanda: `get_context` sin argumentos **nunca funcionó desde la
AppImage** (el AppRun hace `cd $APPDIR/usr`; ahora usa `OWD`), los avisos de
commit de GitHub salen del hilo de `get_task` (van en `git.commits`), las
instrucciones del MCP en cuatro frases, y la skill `cac-work` **v8**: para una
pregunta `search` primero, cómo buscar, y leer «Trampas que ya han mordido» y
«Antes de dar algo por hecho» antes que nada. **Segunda tanda** (backend
desplegado con el push; la app en la misma release): la tarea lleva un
**`handoff`** («dónde quedó»: se reemplaza entero, con fecha y autor; en el
cajón antes que la descripción, en `get_task` arriba del hilo y en el
`inProgress` del mapa con `ref` y `assignees`); las **decisiones se leen**
(`GET /api/v1/docs/decisions/{id}`, `get_decision`, `get_doc tab: decisions`
da el registro), **se buscan** (columna `search` en `decisions`, aciertos de
kind `decision`) y una nueva puede **sustituir** a otra (`supersedes`: la vieja
queda tachada; el mapa y la búsqueda enseñan sólo las vigentes). **Tercera
tanda:** `search` con `expand` (el texto de la sección de los tres primeros
aciertos, una pregunta en una llamada); `get_task` por referencia
(`proteus-12`, `GET /api/v1/tasks/by-ref/{ref}`); `get_doc` por ruta
(«Proteus › Plataforma»); `get_context` con `since` (`changes`: tareas,
decisiones, docs y `.md` desde una fecha), `only` y `node`, y `chars` en cada
`.md`; skill **v10**. **Cuarta tanda** (con las decisiones de jose del
22-oct): **hooks de cac en el repo** (`.claude/hooks/cac-session` mete en el
contexto el espacio y lo en curso con su «dónde quedó» al arrancar;
`cac-handoff` no deja parar sin el handoff de la tarea que nombran los commits
de la sesión; el `settings.json` va en la raíz, `app/` y `backend/`; pruebas
en `hooks_test.py`); **`remember`** (una línea con fecha en la página «Notas de
agentes» del espacio); **espejos**: una página idéntica a un `.md` atado se
marca `mirrorOf` en el mapa y no sale en la búsqueda (manda el repo); skill
**v11**; `CLAUDE.md` para Proteus en un PR de pocna-handover (#27). **Quinta
tanda** (jose dijo sí a las dos): **reclamar** una tarea (`POST
/api/v1/tasks/{id}/claim`, `update_task claim: true`: responsable sin quitar a
nadie y en curso de una vez; si es de otro, la respuesta lo dice con quién y
su handoff), `ifStatus` en editar y mover (409 `task-status-changed`),
**dependencias** (`item_blocks`, `blockedBy` por ref o id, en el detalle con
si siguen abiertas, en el cajón, en el mapa, y `get_context only: ["ready"]`
= lo pendiente que no espera a nada abierto); y la skill **`cac-consolidar`**
(el pase semanal, manual: propone qué sube a Trampas, qué decisión falta, qué
quedó viejo y qué notas ya cumplieron; `install_skill` la instala junto a
`cac-work`); skill `cac-work` **v12**. Con esto el plan del 22-oct queda
entero menos #219 (versiones), que espera a que duela.

**15-oct, v1.6.101: responder, mudar la llamada y el eco** (App #156, #157,
#158). Responder a un mensaje con su cita, en canales, directos y el chat de
la llamada; la cita se lee al pintar, no se copia (`domain/reply.go`). Invitar
por enlace desde una llamada se lleva a todos, y quien entra al canal en los
30 s siguientes acaba en la reunión (`domain.CallMoveWindow`). El escritorio
cancela el eco con una sola salida que mezcla y da la referencia; sin control
de ganancia, que deshacía la supresión (`docs/voz.md`). Falta probar las tres
con la app de verdad. Los permisos de micrófono repetidos en el Mac de
Alexander esperan datos (#158). Los enlaces del chat de la llamada ya se
pulsan. Las tandas 2–4 del chat propio de la llamada (#146) siguen pendientes.

**14-oct, sin soltar la app (backend y agente v6 publicados): desplegar sin
GitHub Actions** (Backend #155). La cuenta dwit-mexico se quedó sin minutos.
Cada servicio dice su **rama** (un aviso o push de otra no lo toca), y con
**«Construir en el servidor»** un push a esa rama, por la GitHub App, hace que
el agente v6 construya la imagen del commit con un job de buildx en el host y
la despliegue, sin registro. Los build args son secrets del servicio marcados
«build» o «los dos» (desde 1Password, por la rotación). `DATABASE_URL` se queda
en el build de un Next con prerender: es SEO. Ver `docs/integrations/deploys.md`
§6–7. Falta la primera vez de verdad, con `staging` de Boaty. De paso: el
backend ya no se cae un minuto en cada deploy (rolling update en vez de
Recreate; era el «503 del agente») y «Update agent» espera al agente nuevo y
dice qué versión quedó.

**13-oct, sin soltar (sólo app, #147): toda la navegación en un sidebar.**
Riel de módulos (Trabajo, Documentación, Comunicación, Plataforma; ⌘1–⌘4) y un
panel que cambia con el módulo; ⌘B lo pliega al riel. Sólo la rama de lo que
se tiene abierto va desplegada, y lo que se pliega a mano se recuerda por
organización. Comunicación lleva Canales y Directos en el panel, y
Documentación el árbol con las páginas de cada doc; se fueron las columnas
propias de chat, directos y páginas (el riel de iniciales del 9-oct de abajo
ya no existe). En el teléfono, nada cambia salvo un botón «Páginas» en el
documento. Un módulo nuevo es una línea en `MODULES` (`lib/nav.ts`) y otra en
`PANELS` (`components/sidebar/panels.ts`). Commits S0–S3 en `main`; falta
verlo en la app con datos reales y soltar (la siguiente a la v1.6.98).

**Hecho, sin commitear (7-oct): Diagnóstico para ver bien la telemetría de
cualquier app** (tarea `8709d4d4`, en TDS; análisis de los 9 puntos comentado
ahí). Genérico: lo propio de cada app lo dice el lote (`device.label`,
`device.subject`, nunca un correo) o el proyecto (Integraciones › Telemetría:
retención 1–90 días, reglas de salud, latido con `activeWhen`). Backend:
`telemetry_devices` (búsqueda, paginación, versión del último lote), gravedad
única (`domain.CrumbSeverity`), ficha con alertas, timeline con filtros, purga
por proyecto y el **vigilante** (cada 5 min, compare-and-swap para que dos
réplicas no avisen dos veces; campana + aviso en vivo, interruptor
`telemetryQuiet`). App: pantalla nueva (lista, ficha en árbol, tira de
latidos con huecos, timeline plano por `ts`). MCP: `list_devices` con
`query`, `get_device_timeline` con `since`/`types`/`minSeverity` y resumen de
ficha y latidos. Contrato en `docs/integrations/telemetry.md`. **Falta**: el lado de
GEOCHECK (su API Go: quitar `firebaseEmail`, mandar `label`/`subject`, los
`warn` de dispositivo como `lifecycle`), commitear y soltar (backend primero).

**En curso (30-sep, #106 con R0–R8 en #107–#115): módulo de servidores** —
deploys desde cac, GitHub App, Ansible desde la app y secrets por referencia a
1Password, con adopción gradual por proyecto. **R0–R2 publicadas** (v1.6.76 y
v1.6.77, agente `:v3`): desplegar un commit y volver atrás desde cac, con
historial y log en vivo, por `service update`. **R3 publicada** (`4f954cc`,
backend desplegado; la UI en la v1.6.78): el CI avisa con una llave por
servicio (`POST /ingest/v1/deploys`); en «Apuntar» cac lista las versiones, en
«Desplegar» las despliega. Contrato en `docs/integrations/deploys.md`. **R4
commiteada** (`82c7fb2`, sale en la v1.6.79): cada servidor se abre por su URL
con pestañas, sin `state` del router. **R5 publicada en backend** (`7dc58d3`):
la GitHub App; los commits y PRs que nombran una tarea dejan una línea
interna. **R6 publicada en backend** (`b9781f5`): la App escribe en GitHub —cada deploy es
un Deployment que sigue su estado, y uno que sale bien avisa a las tareas que
trae— y el workflow que publica la imagen cuenta como el aviso del CI. R4–R6
publicadas en la v1.6.79. La App está registrada (`command-and-control-rv`, App ID
5155881) y sus cuatro variables y secrets están en el repo.
**Hecho, sin commitear (1-oct), lo que pidió jose tras la v1.6.79:**
acuñar la llave del CI la guarda sola como `CAC_DEPLOY_KEY` en el repo (con el
PAT de la app; el repo, del servicio o deducido de la imagen), y el deploy se
elige de los últimos commits del repo, marcando los que tienen imagen. Y el
error de `op read` cuando 1Password no contesta ahora dice qué hacer. Y una
ventana de una copia de cac que el actualizador ya borró lo avisa con un botón
de reiniciar (`StaleBinaryNotice`): 1Password le corta con `InvalidClientInfo`.
Y los servicios con tags cortos (RRHH etiqueta con `--short=7`): el aviso de
la App llega con el sha entero, y cac recorta al tag que existe
(`Deployable.ShortTags`). Publicado en la v1.6.80.

**R7 publicada en la v1.6.81:** Ansible desde la app. Pestaña
«Provisioning» del servidor: se elige la carpeta del repo de Ansible, el
playbook (de su `cac.playbooks.yml` o de sus carpetas), contra qué host o grupo
y sus variables. Corre aquí (hoy `mcp/src/ansible.rs`, ver 388): lo de 1Password se lee
en Rust y se tacha de la salida, y variables y contraseña de sudo van en un
fichero `0600` (`-e @fichero`), nunca en la línea de comandos. A cac sólo llegan
nombres, el PLAY RECAP y la cola. Manifests escritos (sin commitear, en sus
repos): `ansible/contabo/cac.playbooks.yml` y
`valkey/infra-valkey-swarm/cac.playbooks.yml`.

**R8a publicada en backend** (`5812751`)**: secrets por referencia a
1Password.** En la pestaña Secrets, por servicio: `NOMBRE` ← `op://…` (se
importan de un ítem), «Probar» y «Rotar en el servidor». Rotar lee en Rust y
manda un guion por `bash -s` (stdin): secrets de Docker versionados por HMAC
(clave en `~/.cac/` del servidor), `service update --secret-rm/--secret-add`,
conserva la versión anterior y sólo imprime nombres. Sólo en servicios que
despliega cac. A cac llegan nombres (`DeployableSecretRef`, `SecretRotation`;
una petición con un valor se rechaza). **Falta la R8b:** migraciones antes del
deploy (agente v4). Backend primero.

**R8b publicada (v1.6.82, agente `:v4`): migraciones.** Un
comando por servicio que corre antes de cada deploy como job de Swarm
(`replicated-job`) copiado del servicio, con la imagen nueva; si falla, el
servicio no se toca. A un agente < v4 no se le encola. Publicar: backend →
agente `:v4` (`swarm-manage.yml`) → app v1.6.82 (R8a + R8b), y luego «Update
agent». Ver `docs/integrations/deploys.md` §5.

**En curso (4-oct, #124 backend / #125 app): R9 — Actividad de CI.** jose
pidió aviso de **cualquier** GitHub Action de los repos de la org (quién,
cuándo, qué desplegó) y ver su estado en cac. Decisiones: todos los runs
completados a la campana, plegados por repo y con interruptor «CI y deploys»;
página propia `/activity` (runs y deploys por tiempo, filtrable por repo y
servicio, con acceso directo desde el servicio); aviso a toda la org; sólo
repos con org. **Backend hecho, sin commitear:** cada `workflow_run` de un repo
de la org se apunta en `workflow_runs` (una fila por intento, upsert por rango
de estado: un webhook tardío no deshace un `completed`), el deploy que encola
la App nace con `WorkflowRunID`, `GET /organizations/{id}/activity` mezcla las
dos tablas en el servidor con cursor `(at, id)`, y la campana recibe `ci:run`
(al terminar, a toda la org, plegado por repo) y `deploy:done` (al acabar, a
todos menos quien lo pidió, plegado por servicio), con `CIQuiet` invertida
como `WorkQuiet`. Límite conocido: no hay mapa login↔usuario, así que un run
avisa también a quien hizo el push. Plan en
`~/.claude/plans/joyful-dazzling-meteor.md`. **App hecha, sin commitear
(#125):** página `/activity` (entrada «Actividad» en Plataforma; filtros
`?repo=` y `?deployable=`; `?run=`/`?deployment=` resaltan la fila; en vivo por
`ci:run` y `deploy:status`), clases `ci:run`/`deploy:done` en la campana
plegadas por repo y por servicio, interruptor «CI y deploys» (`ciQuiet`,
invertido), accesos directos desde el diálogo de deploy, la sección del CI y
la pestaña GitHub de la org, y la lista del `EventSource` del navegador
completada. Sale **después** de desplegar el backend, en la siguiente versión.

**En curso (5-oct, #127): cac en el navegador.** Plan en
`~/.claude/plans/joyful-dazzling-meteor.md`: el mismo React de `app/` con un
segundo build (`bun run build:web`, `base: /app/`) servido por nginx en
`cac.guz-studio.dev/app`; después push al teléfono (W2), invitados a llamadas
(W3) y enlaces públicos de lectura (W4). **W0 y W1 hechos, sin commitear:**
refresh con estado (`RefreshSession`: se canjea una vez, margen de 1 min,
reúso fuera del margen revoca la sesión, `/auth/logout` la cierra, los de
antes se adoptan una vez), sólo un 401 del refresh cierra sesión en la app,
`lib/platform.ts` (`isTauri`, `isWebBuild`, `openExternal`), páginas de
escritorio en `lazy` y fuera del build web, menú web sin servidores ni
herramientas, voz desactivada en web hasta W3; `app/web/` (Dockerfile, nginx,
k8s con HTTPRoute propia en `/app`) y `.github/workflows/web.yml`.
**W0 y W1 publicados** (`e30709b`, `69494e8`): la web ya vive en `/app`.
**W2 hecho, sin commitear:** la campana al teléfono por Web Push (VAPID;
`PushSubscription`, `PushAllows`, envío desde `Notify` y desde el timbre,
service worker, manifiesto instalable, botón «Avisos en este dispositivo»,
`pushQuiet`/`pushCi`). Ver `docs/notifications.md` §3 ter. **W2 publicado**
(`3c1acc7`, `d9adfe1`).
**W3 publicado (8-oct, tarea cac #142): invitados a llamadas, llamadas desde la
web y TURN.**
- **Commits:** `40cfc73` (backend, docs e infra), que ya está desplegado, y
  `3829183` (app y web), con la web ya desplegada.
- **Release:** v1.6.93, publicada con los instaladores de las tres plataformas y `latest.json` completo.
- **Diseño:**
  - Sala `meet:<id>` por invitación.
  - Identidad `guest:<id>`.
  - Puerta pública `/api/v1/public/calls/{inspect,join}`.
  - Motor `livekit-client` sólo en el build web.
  - Páginas `/call/:id` y `/join#token`.
- **TURN aplicado y medido:**
  - Listener `turn-tls` en el Gateway (443, Terminate) y `TCPRoute` hacia
    LiveKit:5349 con `external_tls`, más UDP 3478.
  - Un STUN Binding real contestó por `turns` 443 y por el 3478/udp.
  - Los demás dominios del 443 están intactos.
  - Detalle en `docs/voz.md` §6 bis.
- **Falta:** la prueba de punta a punta con un invitado real, con el relé
  forzado.

**Barrido de seguridad (6-oct), tanda 2 hecha, sin commitear.** Regla: crear
una org sigue abierto a cualquiera, así que nada peligroso depende sólo de ser
admin de una org. Servidores kubernetes y vistas del clúster: sólo superadmin;
cambiar host/usuario/puertos de un servidor y registrar o reconfigurar un
servicio desplegable: admin; pase al agente: miembro (no viewer); llave y
webhook de un canal: admin. Sesión web marcada en el token (`client: "web"`):
no llega a `/servers` ni a `/auth/tokens`. Proxy de integraciones en su propio
dominio (`tools.guz-studio.dev`; en el de cac contesta 404). Adjuntos con
`nosniff` y HTML/SVG como descarga. Cambiar la contraseña cierra todas las
sesiones. Push: sólo servicios reales, tope de 10, nunca cambia de dueño. El
backend no arranca en el clúster sin sus secretos. La web: CSP y cabeceras,
sin trozos de escritorio, y salir olvida el navegador. **Publicada**
(`f662bd4`, `10c7456`, `394cfa4`). **Agente v5, hecho:** el pase lleva el rol
dentro del sujeto firmado (`usuario|w` / `usuario|r`, el v4 lo sigue
aceptando); el agente no deja reiniciar a un pase de lectura; un viewer sólo
recibe pase si el agente del servidor ya es v5; la app esconde reiniciar y
desplegar al viewer e instala `:v5`. Orden: backend → imagen del agente → app.
**Publicado en la v1.6.88.** **Tanda 3 (6-oct), hecha, sin commitear:** por la URL
sólo viaja un pase corto con alcance (`media`/`events`, 30 min, otra llave), nunca
el token de acceso; HSTS en backend y web; meter a alguien en una org sin que
acepte sólo si ya es de tu gente (si no, `invite-required` y la app lo invita);
fuera de tus orgs sólo encuentras a alguien por su usuario exacto; cambiar la
contraseña cuelga los streams abiertos (`session:revoked`); el login cuenta
también por IP (la última de `X-Forwarded-For`) y barre lo viejo. Queda para
después: tokens en `localStorage` → cookies `httpOnly`. **Tanda 3 publicada**
(`e0590f7`, `1726efe`, `e2e7054`). **v1.6.89 (6-oct):** CSP en el escritorio
(probada a mano, tarea en App), el visor de PDF por fin abre (CORS en `cacmedia`,
y no choca con React), los PDF como tarjeta con su primera página en todos los
sitios, adjuntos en directos (sólo los dos de la conversación). **Pendiente:**
en canales la guarda de adjuntos sólo mira la org (un canal privado no la
estrecha); quitar la compatibilidad transitoria de grabaciones
(`legacyDesktopRecordingViewer`) cuando la v1.6.89 lleve tiempo.

**Módulo de servidores completo (3-oct):** R0–R8 publicadas (#106 en Done).
v1.6.83: un playbook que falla en el acto ya no se queda «aplicando» (#116).
v1.6.84: la pantalla compartida desde Mac ya no sale inclinada (#98: se
ignoraba el stride de cada fila); falta verlo en un Mac de verdad.
Y con dos monitores, compartir pregunta cuál (#117); antes era siempre el
primero que listaba el sistema. En Wayland sigue preguntando el portal.

**Publicado (v1.6.75):** #96 (crear usuario pide nombre y correo; ojo en toda
contraseña) y #97 (auditoría de estados al recargar y al cambiar de org). Para
después: #98, arreglado en la v1.6.84.

La app va por la **v1.6.78** (30-sep; los instaladores compilándose al
escribir esto).

**La v1.6.71 (27-sep) lleva:**

- **#80 — un vencimiento cae en el día elegido en cualquier zona.** jose (UTC−6)
  soltó una tarea en el 30 y se pintó en el 29: lo guardado estaba bien y
  `ItemCalendar` lo leía con captadores locales. `CalendarItem` distingue ahora
  `day` de `at` por tipo. Verificado a mano el 26-sep con la build local.
- **#69 — el CI corre las pruebas de la app**, bajo las tres zonas, y frena la
  release si fallan. Para poder encenderlo hubo que tapar el error huérfano de
  tiptap que hacía salir la suite con código 1 con todo en verde.
- **#70 — cambiar la bandeja desde Integraciones** (backend). Decía «esa lista es
  de otra organización» con cualquier lista: la guarda preguntaba por
  `task_lists.deleted_at`, que no existe, e ignoraba el error. Y detrás,
  `Update` no guardaba `list_id`. Pruebas contra Postgres.
- **#81 — el detalle de una tarea por debajo de 1024 px** aplastaba la
  descripción a una letra de ancho.

## 📄 Documentación por proyecto

El handoff de `.design-project-docs/` entero salvo el PR 7. Un documento por nodo
con cuatro pestañas fijas (resumen, runbook, decisiones, enlaces), responsable y
frescura a 90 días, autoguardado con historial, plantillas, decisiones con
procedencia, compartir al chat y volver desde él, e índice de la organización.

| Abierto | Por qué |
|---|---|
| PR 7 — GitHub (reflejar un `.md` del repo en una pestaña) | Sustituido el 13-oct-2026 por *docs as code* (#152), **hecho el 14-oct-2026**: todos los `.md` del repo atado a un espacio, por carpetas y de sólo lectura, en el panel de Documentación; enlaces e imágenes relativas resueltos; la URL de GitHub de un `.md` se abre en cac y, sola en su línea, se incluye con su contenido; salen en la búsqueda y el MCP los lee (`list_repo_docs`, `get_repo_doc`). Después: un `.cacignore` en la raíz del repo dice qué no entra; cada fichero guarda quién lo cambió, sacado del webhook de push sin preguntar a GitHub; el panel se pone al día en vivo (`repo-docs:changed`); y el HTML de los README (logos, insignias, centrado) se ve bien. Probado con `RomanshkVolkov/c-c` atado al espacio de cac. Ver `docs/integrations/github.md` §7. Sale con la v1.6.100. |
| `DocView.tsx` sigue en el repo | Se borra cuando las pestañas estén verificadas a mano contra el backend desplegado. |
| `/doc` en el compositor | El menú `/` está escrito contra el DOM, no contra React: meter ahí un selector de documento es un PR propio, no una línea. |

El MCP ya escribe documentación: seis herramientas con dos permisos separados
(`docs:write` sólo añade, `docs:manage` puede pisar), y guardar a la vez ya no
borra lo del otro.

**En curso (8-oct-2026): páginas tipo Confluence, búsqueda de texto completo y
PRs/commits en la tarea.** Plan: `~/.claude-dwit/plans/shimmering-crunching-kitten.md`;
tarea cac #143 (lista Backend). Por qué: en Proteus (dwit) se crearon cuatro
listas vacías sólo para tener más docs, y la portada de «Apps» llegó a 133 000
caracteres. Las cuatro pestañas quedan como **portada** de cada nodo y debajo
cuelga un árbol de páginas.

- **Tandas 1 y 2 publicadas sin release** (8-oct): backend `a1d892b` (con
  `CREATE EXTENSION unaccent` corrido en prod) y app/web `76b53fc`. Probado de
  punta a punta con `c-c` vinculado a «Command and control»: una rama
  `cac-143-…` y su PR quedan en el panel «Desarrollo» de la #143 (borrador →
  abierta → cerrada, rama borrada), y el hilo sólo lleva la línea de
  «enlazada». La contraseña de `cac_user` se rotó el mismo día (ver memoria).
- **Tanda 3, hecha sin commitear:**
  - Árbol: arrastrar con las tres zonas de Notas (encima, dentro, debajo;
    lo prohibido en rojo), y menú por fila con renombrar, «Mover a…» (diálogo
    que no ofrece el propio subárbol) y papelera.
  - Mover es optimista y vuelve atrás si el servidor lo rechaza.
  - Papelera del documento: cuándo se tiró y cuántas páginas se fueron con
    ella (backend: `deletedAt` y `subpages` en `?trashed=1`), y restaurar.
  - Historial por página (`VersionMenu`, el mismo menú que las pestañas).
  - Plantillas de página: componente y procedimiento.
  - «Esta página» al compartir; columna «Páginas» en el índice.
  - `&tab=` por fin abre su pestaña (desde un enlace pegado y desde la paleta).
- **v1.6.94 cortada** (8-oct) con las tres tandas y la sala de espera de W3.
- **Lo opcional, hecho sin commitear** (toca backend → backend primero):
  - `[[` en el editor de documentos enlaza una página (las del documento
    abierto y, desde dos letras, las de toda la org por la búsqueda).
  - «Referenciado desde» en cada página: otras páginas, pestañas y
    descripciones de tareas que la enlazan, calculado en cada lectura.
  - Búsqueda de texto completo también en tareas (título > descripción >
    comentarios, con fragmento sólo de la descripción) y en notas.
  - Historial con lo que cambió: diff por líneas contra el texto de ahora.
  - GitHub: al vincular un repo se traen sus PRs abiertas; y «Enlazar una
    PR» pegando su URL (`POST /tasks/{id}/git/prs`, MCP `link_pull_request`).
- **Proteus:** la migración la hace su gente (guía en Claude Docs); no se
  tocó su documento.
- **9-oct, sin commitear (sólo app):** en Documentación, el clic en una lista
  abre su documento y no saca a «Mi trabajo» (`lib/doc-mode.ts`); el árbol de
  páginas se pliega a un riel (sale plegado si no hay páginas; la preferencia
  se recuerda); el índice «En esta página» es fijo, al lado desde xl y un botón
  por debajo. Y Canales y Mensajes directos se pliegan a un riel con las
  iniciales de cada canal o persona (`RailItem`, `store/layout.store.ts`).
- **v1.6.96 publicada.** Después, **sin commitear (sólo app)**: el escritorio
  mandaba el micro crudo —las opciones de la fuente nativa no se aplican—;
  ahora `Procesador` (APM del SDK: ruido, graves, ganancia) en cada trama, con
  interruptor «Supresión de ruido». Eco = fase 2 (mezclador único). Falta la
  medida antes/después con una llamada real (`docs/voz.md`). Pendientes
  anotados: #144 (almacenamiento) y #145 (Mermaid en la doc).
  Mermaid ya hecho (carga perezosa, `securityLevel: "strict"`).
- **10-oct, sin commitear (va en la v1.6.97):** darle play a un vídeo en la
  AppImage tumbaba `WebKitWebProcess` (núcleo GStreamer 1.20 de la AppImage +
  plugins 1.28 del sistema → sin `autoaudiosink` → abort) y dejaba la ventana
  en negro. Arreglo: `bundleMediaFramework` + plugins en el build de Linux.
  Y un guardián fuera de la página (`webview_crash.rs`): si su proceso muere,
  Rust recarga (tope 3/min) y la app lo ficha en cac al volver
  (`use-webview-crash.ts`, una tarjeta por motivo+ruta sin ids). Falta probar
  el vídeo en la AppImage nueva.
  Y botón «Descargar» en cada grabación (Rust la baja a Descargas por trozos,
  `save_attachment`; el botón gira y no admite un segundo clic). Medida «antes»
  del ruido apuntada en `docs/voz.md` (ruido −42,5 dB, voz −24,3 dB).
- **v1.6.97 gastada** (una prueba daba por hecha la hora de México y en UTC
  fallaba); la misma versión sale como **v1.6.98**.
- **11-oct, sin commitear: reacciones (tanda 1 de #146)**. Plan del chat de la
  llamada en `~/.claude/plans/shimmering-crunching-kitten.md`. Tabla
  `chat_reactions` única para los tres chats (`target`), juego cerrado de 8
  emojis validado en el servidor (y comparado con la app por una prueba), rutas
  `POST …/chat/{messageId}/reactions` y `POST /dm/{id}/messages/{mid}/reactions`
  que comprueban que el mensaje es del canal/conversación autorizados, eventos
  `chat:reaction`/`dm:reaction` sin aviso ni no leídos. App: pastillas, selector
  al pasar el ratón, optimista con vuelta atrás. Sale backend primero.
- **Reacciones publicadas en el backend** (`ae8091c`); la app sale en la v1.6.99.
- **11-oct, sin commitear: menú inferior en el móvil.** Tres botones —Mi
  trabajo, Comunicación (selector Canales | Directos arriba de cada lista), Más
  (hoja desde abajo con el resto de pantallas de `lib/nav.ts`, los espacios, la
  organización y la cuenta)—, sin hamburguesa. Dentro de la columna, se esconde
  en una conversación y con el teclado, zona segura del iPhone
  (`viewport-fit=cover`), avisos arriba en el móvil, la llamada encima del
  menú. De paso: Directos ya no abre solo el último hilo en el teléfono, y
  `useIsMobile` acierta desde el primer render. Falta verlo en un teléfono.

## 🎙️ Grabar la reunión (antes: transcribirla)

Plan: `~/.claude/plans/precious-sleeping-sonnet.md`.

**El rumbo cambió el 16-sep-2026.** La transcripción en CPU no salía a cuenta
(`large-v3-turbo` por debajo de 0,45× en el nodo) y jose la aparcó: *«me basta
con lograr grabar la reunión»*. Grabar vale por sí solo y deja la puerta
abierta — las pistas `.ogg` por persona que guarda son exactamente la entrada
que la transcripción pedía, así que ese camino pasa a costar cero.

Se graba **voz y pantalla compartida. Las cámaras no**, por decisión de
producto. Con **Track Egress**: cada pista se escribe tal como llega, sin
decodificar (~0,1 núcleo), y al colgar un servicio mezcla el audio y lo pega a
la pantalla. Componer en vivo habría costado ~3 núcleos durante toda la llamada
para montar caras que nadie va a mirar.

| Fase | Qué | Estado |
|---|---|---|
| 0 | Grabar por pistas y montar **a mano**, antes de escribir backend | **pasada** — ver abajo |
| 1 | Backend: dominio `Recording`, cliente Twirp, reloj, rutas | **hecha y probada contra el SFU** |
| 2 | Mux (`recordings-mux`) + proxy con `Range` | **escrita y probada de punta a punta** |
| 3 | App: consentimiento, chip REC, panel de grabaciones | **hecha**, sin verificar a mano en la app |
| 4 | Endurecer, y el puente a la transcripción | no empezada |
| 5 | La grabación en el canal, las pestañas y buscar dentro | **escrita**, sin verificar a mano |

### La grabación en el canal, y las pestañas (21-sep-2026)

Grabar funcionaba de punta a punta y **no avisaba a nadie**: una grabación sólo
existía si alguien abría el panel a buscarla. Y el panel era una alternancia con
el hilo, un apaño que lo decía en su propio comentario.

| # | Qué | Dónde |
|---|---|---|
| 0 | Pestañas —Conversación / Multimedia / Grabaciones / Enlaces— en vez de la alternancia | `ChannelView.tsx` |
| 1 | `ChatMessage.Kind` (`user\|system`), `PostSystem`, y las guardas de `Edit`/`Withdraw` | `domain/chat.go`, `service/chat.go` |
| 2 | `MuxReady` lo cuenta en el canal, **detrás** de `Transition` | `service/recording.go` |
| 3 | La app ramifica por `kind`: sin firma, sin desplegable | `ChannelView.tsx` |
| 4-5 | Multimedia y Enlaces, sacados de los cuerpos al leer | `domain/refs.go`, `repository/chat.go` |

Lo que decidió el diseño, y no cabía en un comentario suelto:

- **`kind` del mensaje, no del autor.** El veto de `domain/chat.go` es al autor
  discriminado (`user|reporter|tenant`), que sugeriría que un cliente puede
  escribir aquí. `ItemComment.Kind` es el precedente exacto.
- **`AuthorUserID` sigue siendo quien grabó.** No por el `not null`: porque una
  app vieja ignora `kind` y pinta la línea firmada por esa persona, y así se lee
  bien. Eso es lo que la hace desplegable antes que la app.
- Y de ahí sale la guarda: con ese autor, `mine` es cierto para quien grabó, así
  que **vería Editar y Retirar sobre el mensaje del sistema**. Se rechaza antes
  de mirar la autoría, y el superadmin tampoco pasa — esto es un registro.
- **Multimedia y Enlaces no tienen tabla.** Se leen de los cuerpos: un borrador
  abandonado es invisible por construcción, y retirar un mensaje retira sus
  imágenes. El `LIKE` de la consulta sólo descarta barato; lo que define un
  enlace es la regex, **en el servidor** — extraer en el cliente rompería la
  paginación, la deduplicación y el rótulo de `[texto](url)`.

**46 mutantes muertos**, por planes de `/mutar`:

| Dónde | Nº | Los que más dicen |
|---|---|---|
| `domain` | 9 | el paréntesis del enlace, el uuid abierto a `.+`, la deduplicación, el anuncio en primera persona |
| `service` + `repository` | 14 | `m.kind` fuera del `Select` literal, las dos guardas **y su orden**, el prefijo de autor, el `deleted_at`, el `space_id`, el cursor |
| la búsqueda (servidor) | 7 | buscar saliéndose del canal, el acierto del enlace confundido con el del mensaje, multimedia estrechando por el cuerpo |
| `card-menu` | 3 | el prefijo laxo, el uuid abierto |
| `ChannelView` | 6 | el desplegable gobernado sólo por `mine` |
| `Markdown` | 2 | quitar el `urlTransform`, o abrirlo a cualquier protocolo |
| la búsqueda (app) | 5 | filtrar en el cliente en vez de mandar `q` |

Y de paso, un fallo que llevaba ahí desde las menciones: **react-markdown vaciaba
el `href` de todo lo que empezara por `cac:`**, así que `onInternalLink` nunca
veía una mención y el clic se caía a la rama de los adjuntos. Guardián en
`enlaces.test.tsx`.

**Paso 6, buscar dentro del canal**: hecho, y en el servidor. Una caja en la
fila de pestañas que modifica la activa, con `?q=` sobre el hilo, multimedia y
enlaces. `LOWER(…) LIKE`, que es la decisión ya tomada en `note.go:250`; nada
de esto la revisa. Dos matices que tienen guardián: el acierto de un enlace lo
decide **el enlace**, no el mensaje que lo contiene (el `LIKE` del cuerpo es
sólo descarte barato, y casa de más), y multimedia se busca por el **nombre del
fichero**, que no está en el texto — estrechar ahí la ventana por el cuerpo
perdería aciertos en silencio. La consulta se vacía al cambiar de pestaña:
«factura» quiere decir otra cosa en Multimedia que en la conversación.

Buscar **globalmente** sigue fuera: eso es la paleta, es org-wide y sin ancla,
y contesta otra pregunta.

Lo que ya está desplegado y no se toca: SFU y Egress con la versión pineada por
digest, bus Valkey propio con su `CiliumNetworkPolicy`, y un usuario IAM que
**sólo escribe bajo `recordings/*`**. Todo con fecha en `docs/grabacion.md`.

De la transcripción sobrevive lo puro y probado —`merge.py` y el filtro de
`stt.py`, 20 mutantes muertos— esperando a la fase 4. Y la medida que la aparcó
está anotada en `docs/transcripcion.md`.

### Lo que la fase 1 dejó escrito (17-sep-2026)

Backend entero menos el mux y el proxy de media, que son la fase 2. Apagado por
defecto: `RECORDINGS_ENABLED=false` en `2-deployment.yaml`, y con eso el reloj
**ni siquiera arranca**.

| Pieza | Dónde |
|---|---|
| Dominio y estados | `domain/recording.go` — una sola máquina, dicho a propósito |
| Repositorio y el índice parcial | `repository/recording.go`, `db.go` |
| Cliente del SFU | `adapters/livekit/client.go` — clientes Twirp **generados** |
| Servicio y reloj | `service/recording.go`, `adapters/http/recording.go` |
| Rutas | `policy`, `list`, `start`, `get`, `stop` |

Tres decisiones que cuestan explicarse y se quedaron escritas al lado del
código: el tick es de **10 s** (en 30 cabe un «hola, ¿me oyes?» entero, y una
sala vacía tardaría un minuto en cortarse); una **pista muteada se graba igual**
(saltarla obligaría a detectar el unmute y perder los primeros segundos de quien
vuelve a hablar); y el 503 de «no está encendido» sólo sale en lo que escribe —
una instalación a la que se le apagó la grabación sigue enseñando lo que ya
grabó.

**37 mutantes muertos** repartidos en dominio (9), cliente del SFU (5), servicio
(21) y las etiquetas JSON (2). Los que más importan: quitar el filtro de cámaras,
ignorar quién ganó el `ClaimTrack` —un egress por tick sobre la misma pista—,
tratar `ENDING` como terminal, guardar la clave que se pidió en vez de la que
Egress escribió, y `json:"-"` convertido en `json:"objectKey"`.

Y el grabador dejó de salir en «quién está en el canal»: entra a la sala como un
participante más, y sin filtrarlo una llamada donde sólo queda él parecería
ocupada. Con respuesta real del SFU capturada, como el resto de ese fichero.

**Probada contra el SFU y el S3 de verdad**, y sin necesitar a nadie dentro de
la llamada: la claqueta de la fase 0 aprendió a publicar también una pista de
**cámara** (`tools/clapper.py --camera`), así que hace de participante completo
y el filtro se comprueba en vivo en vez de contra un doble. El guion está en
`TestLiveSFURecordsWhatIsInTheRoom`, que se salta solo salvo que se le dé
`RECORDINGS_LIVE_ROOM` — así no molesta al CI y queda para repetirlo cuando
LiveKit suba de versión.

Lo que contestó el SFU de verdad: micro y pantalla **se graban**, cámara **se
descarta**, los dos ficheros salen `complete` con la clave que Egress escribió
(`.ogg` y `.webm`), y la grabación cierra con su `FirstMediaAt` y su
`EgressDoneAt`. Veinticinco segundos de punta a punta.

**Y encontró un fallo que ningún doble podía encontrar.** `keySegment` se
aplicaba también al prefijo, así que `RECORDINGS_PREFIX=recordings/gate` se
convertía en `recordings-gate`: no es que no funcionara, es que escribía **fuera
del rincón** que la credencial de Egress tiene permitido, y cada pista moría con
un `AccessDenied` que sólo se ve minutos después de colgar. Arreglado con
`keyPrefix`, que conserva las barras del prefijo y sigue quitándoselas a lo que
viene de fuera.
→ Guardián: `domain.TestANestedPrefixKeepsItsSlashes`.

**Y la última puerta —matar el pod de Egress a mitad— también pasa, pero
obligó a rediseñar el cierre.** El primer intento dejó las pistas en `active`
157 segundos sin que nada se enterara: una grabación así no cierra nunca y el
mux no la ve. De las cuatro señales que LiveKit ofrece para distinguir un egress
vivo de uno muerto, **tres no valen** y se midieron una a una — el estado se
queda en `ACTIVE` para siempre, `updated_at` no late ni estando sano, y el
participante del egress no se va de la sala al morir el pod. La única que sirve
es `StopEgress`, que contesta 408 en 3,4 s cuando nadie lo posee.

Pero preguntar **es** parar, así que sólo se pregunta al cerrar. El reparto
honesto: mientras se graba, un pod que muere **no se detecta** (lo escrito antes
está en S3, lo de después se pierde); al parar, se detecta en **25 s** y la
grabación cierra en vez de colgarse.

Y no vale contar cualquier error: «ya terminó» es un 412 y es buena noticia.
Confundirlo con el 408 tiraría la grabación que salió bien.
→ Todo con sus números en `docs/grabacion.md`, y cinco guardianes nuevos.

Detalle que costó un intento: `kubectl delete pod` **no** reproduce el fallo —es
una baja ordenada y Egress termina sus ficheros bien—; hace falta `--force
--grace-period=0`.

### Y la fase 2: el montador (18-sep-2026)

La cadena entera contra el SFU y el S3 de verdad —grabar, cerrar, montar,
`ready`, servir un trozo— con el montador **de verdad**, su ffmpeg y su boto3:

| | |
|---|---|
| Con pantalla | 26 s montados en **1,2 s** · `final.mp4` |
| Sólo voz | 24,8 s montados en **0,3 s** · `final.m4a` |
| El rango | `bytes 0-99/87679` → 206, o sea que se puede buscar en el vídeo |

Dos cosas que sólo aparecieron al ejecutar, no al leer:

**El lienzo del vídeo no terminaba nunca.** `color=` es una fuente infinita y
`eof_action=pass` le quita la otra forma de acabar: quince minutos de CPU y
cincuenta megas para tres minutos de grabación. Arreglado con un `d=` calculado
y `-shortest` de cinturón.

**La política de red del plan habría tirado la API.** En Cilium, una regla de
entrada sobre `cac-service` lo vuelve denegar-por-defecto, incluido el tráfico
del Gateway. Está escrita al revés: salida sobre el montador, que sólo puede
hablar con el DNS, con el 8081 y con S3.

Y el montador tiene **su propio usuario de IAM**, sin `DeleteObject`: ante un
fallo no puede llevarse por delante las pistas originales.

**Encendido en producción el 20-sep-2026.** Usuario de IAM creado, los tres
secretos puestos, `RECORDINGS_ENABLED=true` desplegado y el montador arriba
—«mux up, polling …:8081 every 15s», sin un solo aviso, que es como se ve que la
llave casa en los dos lados—.

Y la frontera del puerto interno, comprobada desde fuera: `/internal/…` contesta
el `404 page not found` del enrutador **público**, igual que cualquier ruta
inventada. La única `HTTPRoute` que llega a `cac-service` nombra el puerto 80
explícitamente. El Gateway **sí sabe llevar TCP crudo** —ya lo hace con Postgres
en el 5432—, así que lo que protege el 8081 no es que no pueda, es que **hoy no
hay ninguna ruta que lo nombre**; detrás están la llave y la política de salida
del montador.

Falta **mirarlo en la app con una llamada de verdad**. Todo tiene prueba, pero
«el botón está donde se espera y se entiende» no lo dice ninguna.

### Un guardián que llevaba meses ciego (18-sep-2026)

Al pasar la puerta de la fase 2 saltó `api-errors.test.ts`, que exige que cada
código de error del backend tenga frase en los dos catálogos. Sólo cazó **dos**
de los siete códigos nuevos, y mirando por qué salió lo otro: el guardián
buscaba con `grep` **línea a línea**, y una llamada a `SendErrorResponse` ocupa
dos o tres líneas casi siempre. Veía una minoría.

Arreglado —lee cada fichero entero— aparecieron **treinta y un códigos sin
traducir, veinticuatro de ellos anteriores a esta rama**: `bad-transition`,
`ring-outsider`, `subtasks-open`, `superadmin-only`, `general-space-protected`…
Todos salían en inglés aunque la app estuviera en castellano, y nadie lo había
reportado porque el toast dice algo razonable, sólo que en el idioma que no es.

Los treinta y uno traducidos en los dos catálogos, menos los dos del puerto
interno: ésos sólo los lee el montador, y pedirles una frase sería traducir algo
que no ve ninguna persona.

Y de paso cayó una prueba que **daba el fallo por bueno**: `voice.test.ts`
comprobaba que al rechazar una llamada saliera `ring-outsider` **crudo** — lo
cual pasaba justamente porque no tenía traducción. Ahora comprueba que sale la
frase.
→ Tres mutantes muertos sobre el guardián arreglado, incluido «vuelve a mirar
línea a línea».

### La fase 3, en curso (18-sep-2026)

El lado de la app. Lo que ya está y está probado:

| Pieza | Qué |
|---|---|
| `voice.rs` | `VoiceEvent::Recording` + `recording_from_metadata` — puro, 6 pruebas, 3 mutantes |
| `voice.store.ts` | `grabacion` en `VACIO`, para que salir de la llamada apague el chip |
| `recordings.store.ts` | política, empezar, parar, lista, borrar, `alCambiarEstado` — 13 pruebas, 8 mutantes |
| `RecChip` | «REC · Ana», `role="status"`, parpadeo con `motion-safe` |
| `RecordingConsentDialog` | siempre pregunta, y **dice que las cámaras no se graban** |
| `RecordingsPanel` | `<audio>` si es sólo voz, `<video>` si hay pantalla, `src` por el proxy |
| catálogos `recordings.json` | en los dos idiomas, con espacio de nombres registrado |

**El botón no enciende el chip.** Lo enciende el motor cuando el SFU dice que el
metadata de la sala cambió, así que aparece en todas las pantallas a la vez —y
en la de quien entra tarde. Pintarlo al pulsar parece más ágil y miente: si el
servidor rechaza, la pantalla de quien pulsó diría que se está grabando y las
demás dirían que no.

Dos cosas que salieron por el camino:

**`NAMESPACES` vive en tres sitios y yo toqué dos.** El propio comentario de
`i18n.ts` lo avisa; faltaba `i18next.d.ts`, y el compilador lo cazó. De ahí salió
un guardián nuevo, `catalogos.test.ts`: paridad de claves entre los dos idiomas,
ninguna frase en blanco, y que **ningún fichero de catálogo se quede fuera de la
lista** — tres mutantes muertos.

**Una prueba montaba la tienda a medias** y `gente` llegaba sin definir, así que
mi `gente.find` reventaba la barra entera. Arreglado con `?? []`, que además
cubre el caso real: quien graba puede haberse ido de la llamada.

Montado lo que faltaba:

**El panel va dentro del canal, no en otro carril.** `ChannelView` ya *es* el
carril derecho —lo dice la cabecera del fichero—, y abrir otro al lado pedía un
rail de dos columnas, que es un cambio de maqueta mayor que la función. Así que
alternan: o se lee la conversación, o se ven las grabaciones. El botón sólo se
pinta si el servidor graba.

**El aviso al que entra tarde** (`RecordingBanner`) es una franja, no un modal:
el acuerdo es «aviso + quedarse», no «acepta para poder hablar», y un modal en
mitad de una reunión interrumpe a la persona equivocada. Ofrece irse, y colgar
de verdad. Se enseña **una vez por grabación, por id**: parar y volver a empezar
es otra y vuelve a avisar — con un booleano, la segunda pasaría en silencio.

**El toast es para quien minimizó la llamada**, que es el único que no ve ni la
franja ni el chip. Se calla con el escenario abierto: el mismo hecho anunciado
dos veces se lee como dos grabaciones.

Un mutante se quedó vivo y tenía razón: la prueba del toast comprobaba que
avisara, no **qué decía** sin nombre — e interpolar un hueco vacío deja una
frase que empieza en blanco. Hay una frase distinta para ese caso y ahora se
comprueba.

**Lo que no se ha hecho: mirarlo en la app.** Todo lo de arriba tiene prueba,
pero «el botón está donde se espera y se entiende» no se prueba con vitest.

## 📮 Reports — cac as the single home for bug reports

Consolidating three independent report modules (portento's `bug-tickets`, cac's
own, and trans-ops' "Fallas y Mejoras") into cac, with each app as a tenant.
Plan: `~/.claude/plans/compressed-cooking-pond.md`.

**cac's side (Parte A) is done and deployed** as of 1-ago-2026:

| | What shipped |
|---|---|
| Status vocabulary | `open / in_progress / done / closed`. The old `pending`/`resolved` are **permanently accepted** on input — the console is an installed binary, so server and clients can't change at once |
| Taxonomy | `category`, `priority`, `area`; valid sets served by `GET /api/v1/reports/taxonomy` so no client keeps a copy |
| `reporterId` filter | Lets a tenant build "my reports" without cac indexing per user |
| Outbound webhook | Per project, HMAC-signed (`X-Cac-Signature`), all five report events |
| Provisioning | In the console (*Reports → Projects*): integration type, rate limit and webhook |

**Open items:**

| Item | Owner |
|---|---|
| Merge `a1-step3-rename` — renames what's *stored* to `open`/`done`. Gated on **v1.5.1 being installed everywhere**: an older console would show an empty board | jose confirms, then cac session |
| Create the portento tenant in the console → yields the credentials the portento repo needs | jose |

## ✅ El CI ya corre las pruebas del backend

Tarjeta #38, cerrada. `backend.yml` lleva un trabajo `test` con Postgres 16 por
delante de `build-push`, así que **rojo no despliega**. Antes este workflow
empujaba a producción solo, sin que nadie mirase.

Al encenderlo salió lo que la tarjeta avisaba que saldría:
`TestSearchNeverReturnsSomebodyElsesDirectMessages` llevaba roja desde el día que
aterrizaron los documentos. El test se construye su propio esquema a mano y esa
lista es **la huella de la consulta de búsqueda**, no de los datos que escribe:
le faltaban `docs`, `doc_tabs` y `task_folders`, que la búsqueda une. Nadie podía
verlo porque sin base la prueba se salta.

Lo que sigue sin red: `app/` y `transcriber/` no corren sus suites en ningún
sitio. Es un workflow corto y aparte, no una línea más en éste.

## 🔢 El orden de un tablero ya no depende de cómo se instaló Postgres

`rank` pasó de `varchar` en base 62 a `NUMERIC`. Salió tirando del hilo de la
tarjeta #38: el CI nuevo, con Postgres de Debian/glibc, hacía fallar la
ordenación de carpetas, y debajo estaba esto — `core/rank` reparte claves sobre
`0-9A-Za-z` y da por hecho el orden de bytes, pero quien las ordena es Postgres
con `ORDER BY rank`, y ahí manda la colación. Con una de locale, **el segundo
elemento de cualquier contenedor se pinta antes que el primero** (los primeros
rangos eran «U» y «k»).

**Producción no estaba rota**: comprobado en `dwit_kb`, todas las bases están en
`C` y ordenaban bien. Pero por suerte, no por diseño — nada en el esquema lo
pedía. A un número no hay colación que aplicarle.

| Qué | Dónde |
|---|---|
| Alfabeto `0-9`, una clave es el número que escribe | `core/rank` — el algoritmo no cambió, era agnóstico del alfabeto |
| Migración de datos, antes de `AutoMigrate` | `repository/rank_migration.go` — conserva el orden que la gente ve hoy |
| La columna, con `default:0.5` | Una fila sin rango tiene sitio en vez de reventar la inserción |
| Un reporte ya no nace sin rango | `CreateWithSeq` — antes se guardaban con `''`, **todos empatados**, y el orden entre ellos lo decidía Postgres de una consulta a otra |

La suite entera pasa con las dos colaciones, que es la prueba de que la
dependencia se fue. 16 mutantes muertos entre el paquete (8), la migración (6) y
el guardián de tipo (2); dos salieron vivos y se investigaron.

La app no se toca: nunca calcula un rango. Arrastrar manda ids de vecinos
(`afterId`/`beforeId`) y el rango lo deriva el servidor.

## 🧹 El widget, retirado — y con él la credencial pública

Ya no se hacen apps con widget: todo entra server-to-server. Borrado `widget/`
(11 ficheros, ~1.774 líneas) y, lo que importaba de verdad, **el modelo de
credencial que arrastraba**.

Había dos clases de proyecto. La `web` entregaba su llave dentro del navegador
—pública por diseño— y sólo la guardaba una lista de orígenes que la
comprobación **se saltaba entera** para cualquier petición sin cabecera
`Origin`, o sea para cualquier `curl`. Por eso una llave así no podía leer ni
clasificar. Y la columna tenía `default:'web'`: un proyecto creado sin decir
nada nacía con la credencial débil.

Ahora hay una sola clase, y ninguna llave anda suelta por un navegador.
→ Guardián: `middleware.TestNoSecondClassOfProjectKeyComesBack`.

Comprobado en producción antes de tocar nada: los 3 proyectos vivos son `app`
con la lista de orígenes vacía, y para ellos la comprobación ya devolvía `true`
sin mirar nada. **El borrado no cambia comportamiento de nadie.**

| Se fue | Se queda |
|---|---|
| `platform`, `allowed_origins` (columnas borradas con migración propia) | `projectKeyMayReach` — acota la llave a rutas de reportes, no era del widget |
| La lista de orígenes, su CORS por proyecto y sus dos errores | El CORS reflejado y el `?token=`: los usa la vista del reportero |
| `OriginsEditor`, el aviso de «llave pública», 6 claves de idioma | |

**La frontera que no se cruzó, y por qué.** Las rutas para que el reportero vea
su propio reporte parecían del widget. No lo son: **170 comentarios han entrado
por ahí** — portento 113, salud-en-casa 38, boaty 7 — y los tres son
server-to-server. Pintan su propia pantalla con el `token` que la ingesta les
devuelve. Quitarlas habría roto tres integraciones vivas.

| Abierto | |
|---|---|
| `tds-geolocation` | El único proyecto `web`, app abandonada, 0 reportes. Al irse la distinción su llave pasaría a poder leer. Dejarla inerte con `is_active = false` es reversible y de una línea. |
| npm | `@g-studio/report-widget` sigue publicado, sin tocar, por si se refina más adelante. |

## 🎙️ La fase 0 de grabación, pasada (17-sep-2026)

**La puerta que podía tumbar el diseño era la alineación, y no la tumba.** Todo
en `docs/grabacion.md`; lo corto:

**Se monta, y sale barato.** Tres pistas a la vez (dos micros y una pantalla),
las tres `EGRESS_COMPLETE`. Montar 3 minutos costó **4,9 s** —36× tiempo real—
y salieron 6,67 MB: **~130 MB/hora**, contra ~3,6 GB/hora de componer en vivo.
El texto pequeño de la pantalla se lee a 10 fps y CRF 18.

**El DTX no rompe la línea de tiempo.** Era el riesgo que más pintaba. El `.ogg`
del micro enseña el valle de 17 dB donde la persona se calló, y sigue midiendo
180,03 s contra 180,3 s de pared: el hueco se conserva donde estaba.

**`started_at` es un ancla de verdad**, y eso hubo que medirlo dos veces. Con
una persona diciendo «tres» frente a un cronómetro **no se puede**: su tiempo de
reacción es del tamaño de la medida. Así que la fuente pasó a ser una máquina —
`tools/clapper.py` publica micro y pantalla movidos por el mismo reloj, un
pitido y un destello **a la vez**— y `egress_tracks.py --stagger` arranca los
dos egress con segundos de diferencia a propósito:

| Toma | `started_at` micro − pantalla | Desfase medido tras alinear |
|---|---|---|
| `clap2` | +60 ms | +75 ms |
| `clap3` | **−5 777 ms** | **+64 ms** |

Los egress arrancaron con 5,8 segundos de diferencia y los golpes siguieron
coincidiendo dentro de 73 ms. La puerta pedía ≤ 300 ms. Y los ~74 ms que quedan
no son del grabador: contra el horario que la claqueta imprime, el vídeo llega
con 0–5 ms y el audio con +74 ms constantes — la cola del emisor, no la
grabación.

Lo que queda por medir no puede tumbar nada: coste del mux con la máquina
cargada, techo de Egress con seis personas, y Valkey caído a mitad. Mueven un
límite de un `Deployment` o un número de un `values`.

**De la transcripción**: el bot participante recibe media desde un pod sin
tocar `rtc.tcp_port` (119,52 s de 120, medido el 12-sep-2026), y el `rtf` del
modelo se quedó sin medir porque el rumbo cambió antes. El guardián que impide
que `mint` acabe pudiendo publicar sigue en pie:
`test_el_grabador_no_puede_publicar_le_pases_lo_que_le_pases`.

## ⏳ Planned (next iterations)

### App UI for container stats

Backend endpoint exists (above). Now consume it from `app/src/pages/ServerManage.tsx`:

- Per-service stats table: CPU%, RAM (used / limit), Net Rx/Tx, Block R/W per task.
- Poll `/api/v1/services/{id}/stats` every ~5s while the panel is open. Stop polling on navigation away.
- Show a per-row error badge when the agent returned `error` for that task (means Docker stats call failed but task exists).
- Pre-requisite: the new `swarm-manage` image (built from the in-progress endpoint) must be rolled out to each server via the "Update Agent" button.

## 💭 Future / nice-to-have

- **Quitar las llaves estáticas de AWS del clúster (IRSA).** Los tres usuarios
  de IAM —image-service, Egress y el montador— usan pares de llaves de larga
  duración metidos en Secrets de Kubernetes: sin caducidad, sin rotación
  automática, y rotarlas a mano obliga a reiniciar el pod que las use. Las de
  `recordings` se rotaron una sola vez, y fue por una filtración.
  Lo que lo arregla es que cada ServiceAccount asuma un rol por OIDC. **No sale
  gratis aquí**: el clúster es autogestionado (Contabo, no EKS), así que hay que
  publicar el documento de descubrimiento OIDC del clúster en un endpoint
  público y registrarlo como proveedor OIDC en IAM. Es un trabajo propio con su
  propio riesgo; separar usuarios por workload —que es lo que se ha hecho— no lo
  arregla, sólo evita empeorarlo y deja el rastro de CloudTrail utilizable.


- **File upstream bug at `tauri-apps/tauri-action`.** The inconsistent sanitization in `upload-version-json.ts` (uses `[ ()[\]{}]` → `.`) vs. `ghAssetName` (uses `[^a-zA-Z0-9_-]` → `.`) means any `productName` with chars like `&`, `+`, `@`, etc. breaks `latest.json` upload silently. Worth a PR to align the sanitizers.
- **Existing C&C installs won't auto-migrate** to the new `CAC` install path. On a new release tag, users will end up with two installs side by side (old `C&C` and new `CAC`). Document the manual cleanup step when we cut the release.
- **Scrub rotated DB password from git history** (`git filter-repo` + force push). Credentials in `78d0129` and `769e592` are already rotated and inert; only do this for hygiene if it matters. Destructive — rewrites public SHAs.
- **Audit other places that may rely on go-keyring on the backend.** Removed for SSH keys; none known to remain.
- **Per-server PATs.** Today the GitHub PAT is shared globally (`PATK_global_usage`). When multi-server / multi-org becomes a thing, the 1Password reference should be stored per `server_id` rather than once globally. The keychain layer already supports that (the `ref_account(server_id)` function in `lib.rs`); only the UI assumes a single global key.

## ✅ Done (this thread)

| Commit | What | Why |
|---|---|---|
| `8f0fad1` | `createUpdaterArtifacts: true` in Tauri config + trailing slash on collections list/create calls | Updater was 404-ing because no `latest.json`/`.sig` artifacts were being produced; collections list/create were 404-ing because chi registers `r.Get("/", ...)` with trailing slash. |
| `7133059` | Untrack `backend/.env` and `backend/tmp/`; add `backend/.gitignore` covering `.env` + `tmp/` | Stop accidental commits of secrets and Air's build artifact. Existing credentials in history were already rotated. |
| `54d5840` | `workflow_dispatch` on the backend workflow | Enables manual re-deploys without dummy commits to `backend/**`. |
| `94c450c` | Per-folder READMEs (root, app, backend, swarm-manage), `STATUS.md`, groups proposal under `docs/proposals/` | Replace default Tauri stub README; document architecture and CI/CD; sketch multi-user evolution. |
| `a667a4a` | Remove backend SSH key storage + `deploy-agent`/`update-agent` endpoints; drop `zalando/go-keyring` and `golang.org/x/crypto/ssh` | Keyring path was dead on a Linux k8s pod; SSH-from-app will replace it. |
| `36c870e` | Drop frontend deploy/update-agent UI (hook fns, dialog field, dashboard buttons) | Backend endpoints gone — UI followed. |
| `47dcae7` | Tauri commands `load_github_token_from_1password` / `refresh_*` / `get_op_reference` / `clear_op_reference`; UI in Stack Secrets for "Load from 1Password" + "Refresh" using `op read`. Reference stored in OS keychain as `op-reference:<server_id>`. | Streamline PAT entry — user no longer copy-pastes from 1Password. |
| (manual) | Rotated GitHub secret `DATABASE_URL` + redeployed backend via `workflow_dispatch` | `/health` returns 200 again. |
