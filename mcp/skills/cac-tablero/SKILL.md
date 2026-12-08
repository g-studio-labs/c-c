---
name: cac-tablero
description: Ordena el tablero de un espacio de cac: cierra lo que ya salió, encuentra duplicados y tareas relacionadas, y propone cómo agruparlas por entregable (qué se junta como subtarea, qué espera a qué, qué se cierra como estacionado). No escribe nada hasta que el usuario aprueba. Úsala cuando digan «ordena el tablero», «qué está relacionado», «agrúpalo por entregables» o «limpia las tareas».
---

# Ordenar el tablero

Un tablero con tareas sueltas miente: unas ya salieron, otras son la misma, y
nadie sabe qué destraba qué. Esta skill lo ordena **a mano**: lee, propone, y
sólo escribe lo que el usuario apruebe (igual que `cac-consolidar`).

## 1 · Cerrar lo que ya salió

Sólo en las listas que vas a tocar, con `inProgress` de `get_context` (o
`get_board`):

1. **Si trae `shipped`**, cac vio salir todos sus commits en una release:
   ciérrala con `update_task`, `status: "done"` y `comment: "Salió en vX
   (lo vio cac en la release)"`. Sin `shipped` no quiere decir que no salió:
   el backend y la web salen con el push, así que no lo llevan nunca.
   Un incidente abierto con `shippedIn` tiene su arreglo publicado: díselo al
   usuario; marcarlo arreglado (`update_incident`) es decisión suya.
2. Lee su `handoff` (si no lo tiene, el último comentario de una persona o
   agente en `get_task`): dice qué falta.
3. Si lo que faltaba ya pasó, ciérrala con un comentario que diga cómo lo
   comprobaste: `releasedIn` de cada commit de `git`, `git tag --contains
   <sha>`, o un commit en `main` con el CI en verde si es backend o web. Si no
   puedes comprobarlo, no la cierres: pregunta.
4. Lo que depende de una persona («probarlo en una llamada») no se cierra por
   tu cuenta: díselo al usuario, en una línea por tarea.
5. Lo que espera a otra lo dice `blockedBy` (sólo las que siguen abiertas).
   `get_context` con `only: ["ready"]` da lo que se puede empezar. Un
   comentario viejo «Espera a <ref>» pásalo a `blockedBy`.

## 2 · Encontrar lo relacionado

Por cada tarea abierta de las listas que tocas: `search` con dos o tres
sustantivos de su título y `get_related` de ella y de las que salgan. Busca:

- **Duplicados:** dos tareas del mismo resultado.
- **Dependencias:** una destraba a otra, o una dice «después de» en su texto.
- **Partes de algo mayor:** pasos que merecen ser subtareas de un entregable.
- **Estacionadas:** sin avance ni dueño, que nadie va a retomar.

## 3 · Proponer el orden, por entregable

Agrupa por **entregable** (lo que alguien puede recibir y probar), no por
actividad. Una tabla corta: cada fila con las refs, el cambio y **de dónde sale**
(el título, el comentario, el `get_related`):

| Cambio | Cómo se escribe |
|---|---|
| Se junta como subtarea de otra | `create_task` con `parentId` y la vieja se cierra con su porqué (`update_task` no mueve de padre); si basta que una espere, `blockedBy` |
| Una espera a otra | `update_task` con `blockedBy` (la lista entera) |
| Es duplicada | se cierra (`closed`) con un comentario que enlace la que queda |
| Está estacionada | `closed` con «estacionada: <porqué>, se reabre si <condición>» |

Lo que no entra en ninguna fila, no se propone. «El tablero está ordenado» es
una respuesta válida y corta.

## 4 · Escribir, después del sí

Sólo lo aprobado, fila por fila, con las herramientas de arriba. Un padre no se
cierra con subtareas abiertas (409 `subtasks-open`). Al final, dile al usuario
en una línea qué cambió (cuántas cerradas, juntadas, con espera).

<!-- cac-tablero v1 -->
