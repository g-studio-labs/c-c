#!/usr/bin/env python3
"""Writes board-200.canvas and board-1000.canvas with invented data."""

import json
import pathlib
import random

HERE = pathlib.Path(__file__).parent

SUBJECTS = ["inventario", "facturación", "envío", "catálogo", "recepción", "devolución",
            "conciliación", "suscripción", "atención", "diseño", "medición", "migración"]
VERBS = ["Revisión de", "Diseño de", "Validación de", "Aprobación de", "Registro de",
         "Sincronización de", "Publicación de", "Auditoría de"]
SENTENCES = [
    "El equipo confirma que los datos están completos antes de continuar.",
    "Si falta información, se regresa a la persona que la capturó.",
    "Aquí se decide quién aprueba y en qué orden.",
    "La pantalla muestra el último cambio y quién lo hizo.",
    "¿Qué pasa si el pago llega después del cierre? Se anota aparte.",
    "Los números se comparan contra la semana anterior.",
    "Una excepción necesita comentario y evidencia.",
    "Señal de alerta: más de tres intentos en el mismo día.",
]
SECTIONS = ["Descubrimiento", "Diseño", "Operación", "Facturación", "Envíos",
            "Atención al cliente", "Medición", "Cierre"]
LABELS = ["sí", "no", "si falla", "después", "revisión"]

MERMAID = """```mermaid
flowchart LR
  A[Llega la solicitud] --> B{¿Está completa?}
  B -- no --> C[Pedir información]
  C --> A
  B -- sí --> D[Revisión técnica]
  D --> E{¿Aprobada?}
  E -- no --> F[Devolver con notas]
  F --> D
  E -- sí --> G[Programar envío]
  G --> H[Confirmar recepción]
  H --> I[Cerrar y medir]
```"""

CARD_W, CARD_H, GAP_X, GAP_Y, PER_SIDE, PAD, HEAD = 260, 176, 90, 70, 5, 50, 40


def board(cards, edges, sections_per_row):
    random.seed(7)
    nodes, ids, links = [], [], []
    section_w = PER_SIDE * (CARD_W + GAP_X) - GAP_X + 2 * PAD
    section_h = PER_SIDE * (CARD_H + GAP_Y) - GAP_Y + 2 * PAD + HEAD
    per_section = PER_SIDE * PER_SIDE
    for index in range(cards):
        section, slot = divmod(index, per_section)
        sx = (section % sections_per_row) * (section_w + 160)
        sy = (section // sections_per_row) * (section_h + 160)
        if slot == 0:
            nodes.append({"id": f"s{section}", "type": "group", "x": sx, "y": sy,
                          "width": section_w, "height": section_h, "color": str(section % 6 + 1),
                          "label": f"{section + 1}. {SECTIONS[section % len(SECTIONS)]}"})
        row, column = divmod(slot, PER_SIDE)
        title = f"{VERBS[index % len(VERBS)]} {random.choice(SUBJECTS)} {index + 1}"
        body = "\n".join(random.sample(SENTENCES, random.randint(1, 3)))
        card = {"id": f"c{index}", "type": "text",
                "x": sx + PAD + column * (CARD_W + GAP_X), "y": sy + PAD + HEAD + row * (CARD_H + GAP_Y),
                "width": CARD_W, "height": CARD_H, "text": f"# {title}\n{body}"}
        if index % 9 == 3:
            card["color"] = str(random.randint(1, 6))
        nodes.append(card)
        ids.append(card["id"])
    # The last box is the diagram, above the first section.
    nodes[-1].update({"x": PAD, "y": -640, "width": 1180, "height": 540, "text": MERMAID})
    nodes[-1].pop("color", None)
    for index in range(cards - 1):
        slot = index % per_section
        if slot % PER_SIDE < PER_SIDE - 1 and index + 1 < cards - 1:
            links.append((index, index + 1))
        if slot + PER_SIDE < per_section and index + PER_SIDE < cards - 1:
            links.append((index, index + PER_SIDE))
    random.shuffle(links)
    far = [(random.randrange(cards - 1), random.randrange(cards - 1)) for _ in range(edges // 25)]
    links = [(cards - 1, 2)] + far + links
    while len(links) < edges:
        links.append((random.randrange(cards - 1), random.randrange(cards - 1)))
    out = []
    for number, (a, b) in enumerate(links[:edges]):
        edge = {"id": f"e{number}", "fromNode": ids[a], "toNode": ids[b]}
        if number % 11 == 0:
            edge["label"] = random.choice(LABELS)
        if number % 17 == 0:
            edge["color"] = str(random.randint(1, 6))
        if number % 29 == 0:
            edge["fromEnd"] = "arrow"
        if number % 2 == 0 and ids[a] != ids[b]:
            one, two = nodes_by_id(nodes, ids[a]), nodes_by_id(nodes, ids[b])
            dx, dy = two["x"] - one["x"], two["y"] - one["y"]
            if abs(dx) >= abs(dy):
                edge["fromSide"], edge["toSide"] = ("right", "left") if dx >= 0 else ("left", "right")
            else:
                edge["fromSide"], edge["toSide"] = ("bottom", "top") if dy >= 0 else ("top", "bottom")
        out.append(edge)
    return {"nodes": nodes, "edges": out}


def nodes_by_id(nodes, wanted):
    return next(node for node in nodes if node["id"] == wanted)


for name, cards, edges, per_row in [("board-200", 200, 250, 4), ("board-1000", 1000, 1250, 8)]:
    data = json.dumps(board(cards, edges, per_row), ensure_ascii=False, indent=1)
    (HERE / f"{name}.canvas").write_text(data + "\n", encoding="utf-8")
    print(name, len(data))
