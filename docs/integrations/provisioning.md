# Configurar un servidor desde cac: plantillas, versiones y secretos por referencia

Cómo se deja configurado un servidor —qué se le monta, con qué valores y de
dónde salen sus credenciales— sin que esa configuración viva en la carpeta de
quien lo aprovisiona. Decidido el 31-oct-2026; el diseño entero está en cac, en
la página «Diseño · Config de servidores en cac» del espacio Command and
control.

> Contrato estable. Si algo de aquí no coincide con el comportamiento real, es
> un bug del documento o del código.

---

## 1. Quién tiene qué

| Dónde | Qué |
|---|---|
| El repo de Ansible (`infra/ansible` en el monorepo) | El **cómo**: playbooks, roles y, en `cac.playbooks.yml`, el esquema de las variables que pide cada playbook. |
| cac, en la base | El **qué**: las plantillas de la organización y la configuración versionada de cada servidor, con sus defaults. |
| 1Password | Los **valores** de los secretos. Nunca salen de ahí salvo en la máquina de quien aplica, al aplicar. |

## 2. Las piezas

- **Plantilla de servidor** (de una organización, versionada): una lista
  **ordenada** de playbooks del manifiesto —«Swarm con Traefik y Valkey» es
  `[baseline, swarm, valkey]`—, las variables que comparten (versiones,
  imágenes, CIDRs, el email de ACME…), los **nombres** de los secretos que un
  servidor con ella tiene que traer (`requires`) y cuáles de ésos son de cada
  máquina (`perServer`: la contraseña de sudo de un servidor no es la de otro).
- **Config de un servidor** (versionada): la plantilla clavada a una versión,
  las variables propias del servidor (dominio, puerto SSH, llaves autorizadas,
  y lo que pise de la plantilla) y sus secretos como `NOMBRE → op://bóveda/ítem/campo`.
  Guardar crea una versión nueva y nunca pisa la anterior; restaurar es guardar
  una vieja como nueva.
- **La efectiva**: la plantilla con lo del servidor encima, más cómo se entra
  (host, puerto y usuario del registro del servidor), y qué secretos de
  `requires` faltan todavía. La calcula el backend para que la app, el MCP y la
  terminal vean lo mismo.
- **Lo aplicado**: cada ejecución de un playbook lanzada con una versión de la
  config guarda esa versión y una foto de la efectiva (variables y
  referencias). Cambiar la config después no la toca: se puede leer con qué se
  configuró de verdad una máquina.

**Basar un servidor en otro** copia su última config —plantilla, variables y
referencias— menos las `perServer`, y la versión nueva dice de dónde salió.
Sólo entre servidores de la misma organización.

## 3. Los secretos, sólo por referencia

Es el principio, y está construido para que no se pueda romper sin que se note:

- Ningún tipo tiene un campo donde guardar un valor
  (`TestNoSecretTypeCarriesAValue`, `TestProvisioningCarriesNoValues`).
- Una referencia que no es `op://…` ni `op-env://…` se rechaza (`bad-op-ref`):
  casi seguro es el secreto pegado.
- Un secreto disfrazado de variable se rechaza (`secret-in-vars`): por el
  nombre —uno de los `requires` de la plantilla, o uno que termina en
  `_password`, `_token`, `_secret`…— o por la forma, un valor que es una
  referencia.

**Las variables se validan** al guardar, y otra vez antes de correr:

- De las `ansible_*` sólo valen
  [las de conexión](https://docs.ansible.com/ansible/latest/inventory_guide/intro_inventory.html#connecting-to-hosts-behavioral-inventory-parameters)
  `ansible_host`, `ansible_port`, `ansible_user`, `ansible_become`,
  `ansible_become_user`, `ansible_become_method` (`sudo` o `su`) y
  `ansible_python_interpreter`
  ([ruta a un Python o `auto*`](https://docs.ansible.com/ansible/latest/reference_appendices/interpreter_discovery.html)).
  Otra da `ansible-var-not-allowed`; un valor sin la forma esperada,
  `bad-ansible-value`.
- `public_ip` es una IP o un nombre de host; `base_domain`, un dominio;
  `ops_user`, un usuario, y `ssh_port`, un puerto (`bad-ansible-value`).
- Ningún texto ni clave, a ninguna profundidad, puede ser una plantilla
  (`template-in-vars`).
- Las peticiones son estrictas: un campo que no existe (un `secrets`, un
  `values`) da 400 en vez de descartarse.

## 4. Las rutas

| Método y ruta | Quién | Qué |
|---|---|---|
| `GET /api/v1/servers/{id}/config` | viewer | La actual y la lista de versiones |
| `GET /api/v1/servers/{id}/config/versions/{seq}` | viewer | Una versión |
| `GET /api/v1/servers/{id}/config/effective[?seq=N]` | viewer | La efectiva, de la actual o de la N |
| `PUT /api/v1/servers/{id}/config` | admin | Guarda una versión nueva (`basedOnServerId` para copiar de otro) |
| `GET /api/v1/organizations/{id}/server-templates` | viewer | Las plantillas, cada una con su última versión |
| `POST /api/v1/organizations/{id}/server-templates` | admin | Crea una plantilla con su versión 1 |
| `GET /api/v1/organizations/{id}/server-templates/{tplId}` | viewer | Una plantilla con todas sus versiones |
| `PUT /api/v1/organizations/{id}/server-templates/{tplId}` | admin | Guarda una versión nueva |
| `POST /api/v1/servers/{id}/provisioning-runs` | member | Abre una ejecución; con `configSeq`, guarda lo aplicado. Con un token, sólo con `requestId` de una petición autorizada |
| `GET /api/v1/servers/{id}/provisioning-requests[/{rqid}]` | viewer | Las peticiones de ejecución, o una |
| `POST /api/v1/servers/{id}/provisioning-requests` | member | Pide aplicar un playbook (`risk`, `verify`, `rollback`, `configSeq`, `reason`) |
| `PUT /api/v1/servers/{id}/provisioning-requests/{rqid}/check` | member | El ensayo, una vez; cac lo evalúa |
| `POST /api/v1/servers/{id}/provisioning-requests/{rqid}/decision` | admin, **en persona** | Aprobar o rechazar. Ningún token llega |

Las de los paquetes están en §7.

## 5. Con un agente (MCP)

Un token con el permiso **`servers:manage`** («Configurar servidores» en
Connect Claude Code) guarda configs y plantillas:

| Herramienta | Qué hace |
|---|---|
| `get_server_config` | La versión actual (o la `seq`), la efectiva y la lista de versiones |
| `set_server_config` | Guarda una versión nueva; por defecto combina con la actual por clave |
| `list_server_templates` / `get_server_template` | Las plantillas de la org, y una con sus versiones |
| `set_server_template` | Crea una plantilla, o guarda una versión nueva de una |
| `list_provisioning_runs` | Lo que se le aplicó a un servidor, con la foto de cada ejecución |

**Lo que no hace, a propósito:** aplicar. Un agente **pide**
(`request_provisioning`) y lee cómo va (`get_provisioning_request`); la
ejecución corre en la terminal de una persona, con su 1Password, y sólo con
una autorización. Tampoco cambia cómo se entra al servidor (host, usuario,
puerto), que es la ficha del servidor, ni toca ningún valor de un secreto.

## 6. Pedir una ejecución: el protocolo

Decisión 4d28f4ab (jose, 31-oct-2026), que sustituye a «un token configura, una
persona aplica». **Se sigue siempre, también en un servidor de pruebas**: allí
es un simulacro, y no se relaja nada.

Cada playbook del manifiesto declara su `risk` —`read` (no cambia nada),
`change` o `destructive`— y los que cambian nombran su `verify` (un playbook de
lectura) y su `rollback` (otro playbook, o `manual`).

| Paso | Quién | Qué |
|---|---|---|
| 1 · Ensayo | quien pide (`cac provision request`, `request_provisioning` o «Ensayar» en la app) | `--check --diff` en su máquina; la salida, tachada |
| 2 · Evaluación | cac | Banderas: un host que no es uno, una lectura que cambiaría algo, tocar SSH o el firewall fuera de `baseline`, un ensayo fallido, lo destructivo |
| 3 · Aprobación | una persona en la app | Ve el ensayo y las banderas. Una roja se reconoce a propósito; lo destructivo se confirma escribiendo el nombre del servidor |
| 4 · Ejecución | `cac provision run --grant`, o «Correr ahora» en la bandeja de la app | Autorización de un solo uso, 15 minutos, atada a playbook + servidor + versión de la config |
| 5 · Verificación | el mismo `run` (o la app, después de correr) | Corre su `verify`; si falla, propone el `rollback` como otra petición (nunca corre solo) y avisa |
| 6 · Registro | cac | Cada paso con quién y cuándo, en la petición y en las ejecuciones |

**Sólo una lectura con un ensayo limpio va pre-autorizada.** Ninguna
configuración ni ningún token cambia eso. Si aun así una ejecución autorizada
como lectura cambia algo, su recap la delata al cerrar y la petición queda
`violated`.

**Una ejecución que no llega a arrancar Ansible no gasta la autorización.**
Si la app o la CLI mueren antes de lanzar `ansible-playbook` (1Password no
contestó, el venv, el inventario), el servidor no se tocó: cierran la
ejecución con `notStarted` y cac devuelve la petición a `approved` con la
misma autorización (o la deja «verificando» si era la verificación), para
correrla otra vez sin ensayar ni aprobar de nuevo. Antes, un rechazo de
1Password en el primer segundo obligaba a rehacer todo (jose, 3-nov-2026). Y
`op read` insiste tres veces, con dos segundos entre medias, cuando 1Password
rechaza la conexión: suele contestar a la segunda. Lo vigilan
`handler.TestARunThatNeverStartedKeepsTheGrant`,
`provision_cli::tests::a_run_that_never_started_says_so`,
`op::op_retry_tests::a_refused_1password_is_asked_again_but_nothing_else_is` (los
tres de Rust en `mcp/`) y
`ServerProvision.test.tsx` («una que muere antes de arrancar Ansible»).

**En la app también.** Con un manifiesto v2, «Aplicar» ya no aplica: ensaya y
deja la petición, igual que un agente. Una persona no se salta el protocolo
por estar en persona; sólo la aprobación tiene que ser suya. (Un manifiesto
v1, sin `risk`, sigue aplicando directo con su confirmación.)

Lo vigilan `handler.TestAnAgentAsksAndOnlyAPersonApproves` (y sus hermanas en
`provisioning_request_test.go`), `domain.TestOnlyACleanReadIsPreAuthorized`,
`middleware.TestATokenConfiguresButNeverDeploys` (decidir no se abre a un
token) y, en el crate del MCP (`mcp/`, que es donde vive Ansible desde
command-and-control-388), `provision_cli::tests::a_request_only_ever_dry_runs`,
`ansible::tests::the_app_rehearses_through_the_check_parameter` y
`server::tests::the_server_config_tools_configure_but_never_apply`; en la app,
`ansible::tests::the_window_command_hands_the_check_parameter_to_the_engine` (el
comando de la ventana le pasa `check` al motor) y `ServerConfig.test.tsx`
(«aplicar es ensayar y pedir»).

## 7. Paquetes: los playbooks guardados en cac

Un **paquete** es de una organización: la carpeta de playbooks, subida a cac,
para aprovisionar desde una computadora que no la tiene. Sus **versiones** son
inmutables y se identifican por el hash de su contenido. Una config de servidor
puede apuntar a un paquete y una versión; sin paquete, la carpeta local
funciona como siempre.

Publicar no corre nada. Correr sigue siendo §6.

### 7.1 Rutas

Todas bajo `/api/v1/organizations/{id}/provisioning-packages`. Publicar pide lo
mismo que guardar la config de un servidor: admin, o un token con
`servers:manage`. Las respuestas van en el sobre de siempre
(`{success, message, data, error}`).

| Método y ruta | Quién | Cuerpo → `data` |
|---|---|---|
| `GET /` | viewer | → `[{id, orgId, name, description, createdBy, current}]`; `current` es la última versión sin `files` ni `changes`, o `null` |
| `POST /` | admin | `{name, description?}` → el paquete (201) |
| `GET /{pkgId}` | viewer | → el paquete con `versions` (la más nueva primero, sin `files` ni `changes`) |
| `POST /{pkgId}/versions` | admin | `{archive, repo?, commit?, note?}` → la versión y `created` (201 nueva, 200 si ese contenido ya estaba) |
| `GET /{pkgId}/versions/{seq}` | viewer | → la versión con `files` y `changes` |
| `GET /{pkgId}/versions/{seq}/archive` | viewer | El `tar.gz` (`application/gzip`, cabecera `X-Package-Hash`), sin sobre |

Una **versión**: `{id, packageId, seq, hash, size, fileCount, repo, commit,
note, source, createdBy, createdByName, createdAt, playbooks, files, changes}`.
`playbooks` es la lista para elegir, sacada del manifiesto:
`[{id, name, file, description?, hosts?, risk, verify?, rollback?}]` (también
en `current` y en `versions`). `files` es `[{path, mode, size, sha256, target?}]`; `changes` es
`[{path, change}]` con `added`, `modified` o `removed`, contra la que era la
última al publicar. `source` es `app` (una persona) o `mcp` (un token).

### 7.2 Qué se sube

`archive` es un **tar.gz** de la carpeta, en base64 (el `[]byte` de JSON). Los
nombres son relativos a la raíz de la carpeta (`./` delante se admite). Se
empaqueta **lo que git tiene en ese `commit`** para la carpeta, no lo que haya
en el disco; con cambios sin guardar (modificados, borrados o nuevos sin
ignorar) el cliente rechaza publicar y dice cuáles. El
cliente **deja fuera** `.git`, `.venv`, sus `.env` y lo que diga `exclude`: el
servidor no filtra nada, rechaza la subida.

**Manifiesto, obligatorio.** `cac.playbooks.yml` en la raíz, un fichero (no un
enlace), de un solo documento YAML, hasta 256 KiB. Se valida como lo lee
`cac-mcp` (`parse_manifest`): los booleanos (`become`, `secret`, `required`)
son `true` o `false` (ni `yes` ni `"true"`) y no hay claves `<<`. Y además:

- `version: 2`; `venv` es `.venv`, y ausente equivale a `.venv`;
- de 1 a 200 playbooks, con `id` único (`[a-z0-9][a-z0-9_-]{0,63}`), `name`,
  `file` que esté en el paquete y `risk`;
- un `change` o `destructive` nombra un `verify` que es un playbook `read` y un
  `rollback` que es un playbook o `manual`;
- `become_password_from` y `from` son nombres de secreto; una variable secreta,
  o con nombre de secreto (`*password`, `*token`, `*secret`…), no tiene un
  `default` literal; `type` sólo es `list` y su `default` una lista.

**Dependencias.** Quien corre las instala en **su copia**; no se publican.

| Fichero en la raíz | Qué | Reglas |
|---|---|---|
| `requirements.txt`, obligatorio | Lo de Python, en `.venv` | Sólo `nombre==versión` (con extras), comentarios y líneas vacías; incluye `ansible-core`. Ni opciones, ni URLs, ni índices propios |
| `requirements.yml`, si hace falta | Las collections y roles de Galaxy, en `collections/` | Claves `collections` y `roles` (o una lista de roles); cada entrada con `version` exacta (`X.Y.Z` o un sha de 40) |

Antes del primer ensayo de una versión, el cliente:

```sh
python3 -I -m venv .venv
.venv/bin/pip install --only-binary=:all: -r requirements.txt
.venv/bin/ansible-galaxy collection install -r requirements.yml -p ./collections
```

(y `ansible-galaxy role install -r requirements.yml -p ./roles` si declara
`roles`; el último paso sólo si existe `requirements.yml`). Hace falta un
`python3` con `venv` que admita ese `ansible-core` (2.20 pide 3.12). Si algo
falta o falla, **no se ensaya ni se corre**, y nunca se usa el Ansible del
sistema en su lugar. Si el `ansible.cfg` del paquete no fija
`collections_path`, el cliente pone `ANSIBLE_COLLECTIONS_PATH=./collections`.

**`exclude`.** Una lista (hasta 100) de patrones en el manifiesto, para lo que
no se publica: pruebas, `collections/`, `.venv/`. Quien empaqueta los aplica
antes de subir; si uno llega, 400 `excluded-file`. Lo que se queda fuera no se
puede filtrar, y tampoco está al correr.

- Con una `/` en medio, el patrón se compara desde la raíz; sin ella, contra
  cada nombre, a cualquier profundidad.
- `*` y `?` no cruzan una `/`. No hay `**` ni `[…]`.
- Si casa una carpeta, se va todo lo de dentro. Con `/` al final sólo casa
  carpetas.
- Distingue mayúsculas.

`repo` (300) es de dónde salió y no puede llevar credenciales; `commit` es
hexadecimal en minúsculas, de 7 a 64. Si el contenido ya estaba publicado se
devuelve aquella versión, con su `repo`, `commit` y `note` originales.

| Tope | Valor |
|---|---|
| El `tar.gz` | 3 MiB |
| Todo descomprimido | 10 MiB |
| Un fichero | 2 MiB |
| Entradas del tar, carpetas incluidas | 2000 |
| Una ruta / un segmento | 400 / 255 bytes |

cac no guarda lo que llegó: reconstruye el `tar.gz` sólo con ficheros y enlaces,
ordenados, con modo `644`, `755` (si traía algún bit de ejecución) o enlace, y
sin fechas ni dueños. Las carpetas vacías desaparecen.

### 7.3 El hash

SHA-256, en hexadecimal, de una línea por entrada, **ordenadas por los bytes de
la ruta**:

```
<modo> <sha256 del contenido> <ruta>\n
```

`modo` es `644`, `755` o `link`; en un enlace el contenido es el texto de su
destino. La ruta va sin `./`. Ejemplo (el vector de
`domain.TestPackageHashVector`): `site.yml` con `- hosts: all\n`, `bin/run`
ejecutable con `#!/bin/sh\n` y `latest.yml` enlazando a `site.yml` dan
`b4f61434bf0aad9dc374a8937258e6a344470505e446e3d541ac1a5170fef2d8`.

Al descargar, el cliente extrae así, y si algo no se cumple borra la copia y no
corre nada:

1. en una carpeta nueva y vacía, de la que no salga nada;
2. sólo ficheros y enlaces (ni carpetas como entrada, ni otros tipos), sin
   nombres repetidos ni rutas absolutas, con `..`, `.`, `\` o segmentos vacíos;
3. con los topes de §7.2, contados sobre lo descomprimido mientras se lee;
4. enlaces sólo relativos, que resuelvan dentro de la carpeta sin pasar por otro
   enlace; se crean después de los ficheros y nada se escribe a través de ellos;
5. permisos `0755` o `0644` (o sin grupo ni otros), sin setuid ni dueños del tar;
6. recalcula el hash de lo extraído y lo compara con el fijado, **antes** de
   instalar dependencias o correr.

Cada proceso (pedir, o correr con su autorización) extrae **su** copia, en una
carpeta privada (`~/.cache/cac/packages/`) que borra al terminar; si se corta,
el siguiente limpia los restos. **Justo antes de cada ensayo o
ejecución**, se comprueba cada entrada de `files` (`sha256`, modo y destino del
enlace); si una no coincide, no se corre. Los `roles/` del propio paquete **son**
entradas de `files` y se comprueban; lo que instala quien corre (`.venv`, y lo
que Galaxy pone en `collections/` y `roles/`) no lo es.

Al pedir y al correr, `project` es el **nombre del paquete**.

### 7.7 Desde una terminal (`cac-mcp` o `cac`)

```sh
cac-mcp provision publish --org <org> --package infra [--folder …] [--note "…"] [--yes]
cac-mcp provision link    --server <servidor> --package infra [--seq 3] [--yes]
cac-mcp provision request --server <servidor> --playbook test   # sin --folder
cac-mcp provision run     --server <servidor> --grant <petición>
```

Sin `--yes`, `publish` y `link` sólo enseñan lo que harían. Con un servidor cuya
config apunta a un paquete, `--folder` es un error. El MCP publica con
`publish_provisioning_package` (vista previa sin `publish: true`) y pide con
`request_provisioning`; correr sigue siendo en la terminal de una persona.
Lo que publicó un token levanta `agent-package`: lo aprueba una persona, también
una lectura limpia.

Cortar (Ctrl-C, SIGTERM, cerrar la terminal) termina el grupo de Ansible o de
la instalación (TERM y, si no, KILL), marca la corrida como cancelada y borra
la copia y las variables. Si `cac-mcp` muere de golpe, lo siguiente que corra
`provision` borra esos ficheros cuando Ansible ya no viva. Lo mismo con una
carpeta local.

La instalación sólo acepta ruedas (nada se compila) y no usa el
`~/.ansible.cfg` de la persona. Si la versión la publicó un token, quien pide
lo ve antes de instalar.

En la máquina que corre hacen falta `git` para publicar y `python3` con `venv`
para correr. Las apps (la de escritorio y la nativa) ensayan y corren desde la
versión fijada: arman el formulario de variables con su manifiesto, y sólo al
ensayar o correr preparan la copia. En un servidor con paquete, correr desde una
carpeta da 409 `package-mismatch`.

Con un paquete fijado, lo que su manifiesto declara secreto (`secret` o `from`)
no se guarda como variable: `PUT /servers/{id}/config` contesta 400
`secret-in-vars` nombrando la variable. Va como referencia `op://` en `opRefs`. El nombre se
compara sin mayúsculas ni separadores (`-`, `_`, `.`), también con el de su
`from`, y a cualquier profundidad.

### 7.4 Lo que se rechaza

400 con `error: "package-rejected"` y
`data.violations: [{path, code, line?, detail?}]` (hasta 50). Nunca viaja el contenido de
un fichero: ni en la respuesta ni en los logs. Los de tope, archivo ilegible y
demasiadas entradas cortan en el primero.

| `code` | Qué |
|---|---|
| `manifest-missing`, `bad-manifest` | El manifiesto de §7.2; `detail` dice qué regla y dónde |
| `requirements-missing`, `requirement-not-pinned` | Las dependencias de §7.2; `line` dice dónde |
| `excluded-file` | Llegó algo que `exclude` deja fuera |
| `too-many-secret-names` | Más de 20 000 candidatos en todo el paquete (nombres con pinta de secreto, URL, banderas, plantillas o cabeceras): no se sigue revisando y no se acepta |
| `bad-archive` | No es un tar.gz legible |
| `empty-package` | No trae ningún fichero |
| `package-too-large`, `file-too-large`, `too-many-files` | Los topes de §7.2 |
| `unsafe-path` | Absoluta, con `..`, `.` o segmentos vacíos, `\`, caracteres de control o demasiado larga |
| `duplicate-path` | Dos veces el mismo nombre (sin distinguir mayúsculas), o algo que es a la vez fichero o enlace y carpeta |
| `unsupported-entry` | Enlace duro, dispositivo, fifo… |
| `forbidden-directory` | `.git` o `.venv` |
| `env-file` | `.env`, `.env.*`, `*.env` (salvo `.env.example`, `.env.sample`, `.env.template`) |
| `private-key` | Un `id_rsa`, `id_ed25519`…, un `.p12`/`.pfx`/`.jks`/`.keystore`/`.ppk`, o un fichero con una llave dentro |
| `credentials-file` | `.netrc`, `.pgpass`, ficheros de contraseña de vault |
| `plaintext-secret` | Un valor literal bajo un nombre de secreto (`*password`, `*token`, `*secret`, `*_pass`, `api_key`…), tras `--password`/`--token`…, en un `default('…')` de ese nombre, en `Authorization: Bearer …`, en una URL con contraseña, o un token reconocible; `line` dice dónde |
| `symlink-escapes` | Enlace absoluto o que sale de la carpeta |
| `symlink-target` | Enlace que no apunta a algo del paquete, pasa por otro enlace o apunta a una carpeta que lo contiene |

Un secreto se escribe como `{{ variable }}`, `lookup(…)`, `op://…` o dentro de
un fichero de Ansible Vault. Valores de menos de cuatro caracteres, booleanos y
rutas no cuentan. Tampoco cuenta el **nombre** de un Secret de Kubernetes
(`existingSecret`, `imagePullSecret`…, o `secret: mi-secret` con guion o punto),
**sólo en YAML o JSON y con `:`**; un UUID no es un nombre. Ahí
`secret: correct-horse-battery-9` no se distingue de un nombre y **se acepta**.
Tampoco cuenta la comparación con un estado (`'token=present' not in salida`:
`present`, `absent`, `missing`, `set`, `unset`, `empty`, `defined`, `undefined`).
Sí cuentan
`{{ 'literal' }}` y `{{ x or 'literal' }}` tras un nombre de secreto. No se puede marcar una
línea como revisada: se cambia, o el archivo se deja fuera con `exclude`.
**Es una red, no una garantía**: pasan, entre otros, un secreto bajo un nombre
inocente, en la línea siguiente a su nombre, en una lista de argumentos
separados o dentro de un archivo comprimido anidado.

Otros errores: `invalid-body` (400), `bad-package-origin` (400),
`bad-package-name` (400, vacío o sólo espacios), `package-too-large` (413, el
cuerpo entero), `provisioning-package-not-found` y
`provisioning-package-version-not-found` (404, también para el de otra
organización), `provisioning-package-name-taken` (409).

### 7.5 La config de un servidor

`PUT /api/v1/servers/{id}/config` admite `packageId` y `packageSeq`:

**Enlazar un servidor que ya existe:** mandar sólo `{"packageId": "…"}` (con
`packageSeq` y `note` si se quiere), **omitiendo** `vars`, `opRefs`,
`templateId`, `templateSeq` y `basedOnServerId`. El servidor conserva todo eso,
la versión de la plantilla incluida. Si va cualquiera de ellos, aunque sea
`"vars": {}`, el cuerpo es la config entera, como siempre, y hay que reenviar
los cuatro primeros.

**Contenido viejo:** publicarlo otra vez devuelve su `seq` de entonces, no el
más alto. Para fijarlo hay que mandar ese `seq`; con 0 se fija el último.

- `packageId` **ausente**: la versión nueva conserva el paquete de la anterior
  (o, con `basedOnServerId`, copia el del origen). Un cliente que no sabe de
  paquetes no lo quita.
- `packageId: ""`: sin paquete, la carpeta local.
- `packageId` con `packageSeq` 0 u omitido: la última de ahora, que queda
  fijada. Publicar después no mueve a nadie.
- `packageSeq` sin `packageId`: 400 `package-id-required`.

La versión de la config trae `packageId`, `packageSeq`, `packageHash`; la
efectiva, `package: {id, name, seq, hash, source}` (ausente sin paquete).

### 7.6 Correr con un paquete

Quien corre **declara el hash** de lo que ejecuta, y cac lo compara con el que
fija la config. cac no ve la máquina: la comprobación de §7.3 la hace el
cliente.

| Paso | Campo | Si no casa |
|---|---|---|
| Pedir | ninguno: la petición copia `packageId`, `packageSeq`, `packageHash` de `configSeq` | |
| Ensayo (`…/check`) | `packageHash` | 409 `package-mismatch` |
| Abrir la ejecución (`…/provisioning-runs`), también en persona y sin petición | `packageHash` | 409 `package-mismatch` |
| Gastar la autorización | — | 409 `grant-mismatch` si la config **actual** del servidor ya apunta a otro hash (otro paquete, otra versión, o ninguno) |

En un servidor cuya config actual apunta a un paquete, abrir una ejecución
**sin `configSeq`** es 409 `package-mismatch`, también en persona. Sin paquete
nada cambia.

Una autorización vuelve a valer si la config regresa, dentro de sus 15 minutos,
al mismo hash: corre lo que se aprobó, con la versión de config aprobada.

Sin paquete, `packageHash` va vacío u omitido. La verificación de algo ya
aplicado usa el hash aprobado aunque la config haya avanzado.

La ejecución guarda `packageId`, `packageSeq` y `packageHash`. Una versión
publicada con un token levanta la bandera `agent-package` (ámbar) y **nunca va
pre-autorizada**, ni siendo una lectura limpia. Ojo: el ensayo
(`--check`) ejecuta código en la máquina de quien ensaya, así que ensayar un
paquete es fiarse de él.

Una app o un `cac-mcp` anteriores a esto no mandan `packageHash`: con un
servidor que apunta a un paquete no pueden ensayar ni correr (409), en vez de
correr la carpeta local con otra cosa dentro.
