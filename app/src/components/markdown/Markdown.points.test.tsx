import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

import Markdown from "@/components/markdown/Markdown";

afterEach(cleanup);

/**
 * Los marcadores `[[1.1 aprobar]]` se pintan como ficha en todo lo que usa
 * `Markdown`: la vista compartida, la de miembros y lo que se lee en la app.
 */
describe("the point markers in Markdown", () => {
  it("paints a marker as a plain chip with its id, not as brackets", () => {
    const { container } = render(<Markdown>{"- [[4.1 dato]] ¿La foto es el doctor?"}</Markdown>);
    expect(screen.getByText("4.1")).toBeTruthy();
    expect(container.textContent).not.toContain("[[");
  });

  it("takes the escaped form the web editor saves", () => {
    const { container } = render(<Markdown>{"| # | P |\n|---|---|\n| \\[\\[1.1 aprobar\\]\\] | Inicio |"}</Markdown>);
    expect(container.querySelector("td")?.textContent).toBe("1.1");
  });

  // Atrapa cambiar también lo que es código: un `[[1.2]]` en una valla o en
  // un código en línea es texto, y quien documenta la sintaxis lo tiene que ver.
  it("leaves a marker in code as written", () => {
    const { container } = render(<Markdown>{"Usa `[[1.2]]` así.\n\n```\n[[1.3]]\n```"}</Markdown>);
    expect(container.querySelector("code")?.textContent).toBe("[[1.2]]");
    expect(container.querySelector("pre")?.textContent).toContain("[[1.3]]");
    expect(screen.queryByText("1.2")).toBeNull();
  });

  // Atrapa meter una ficha (un botón, en la vista de responder) dentro de un `<a>`.
  it("leaves a marker inside a link's text alone", () => {
    const { container } = render(<Markdown>{"[ver [[1]] aquí](https://example.com/x)"}</Markdown>);
    expect(container.querySelector("a")?.textContent).toBe("ver [[1]] aquí");
  });

  it("leaves a marker with a misspelled kind as text, so whoever writes it sees it", () => {
    const { container } = render(<Markdown>{"- [[1 aprobado]] texto"}</Markdown>);
    expect(container.textContent).toContain("[[1 aprobado]]");
  });

  it("paints what the caller asks for, with the id of the marker", () => {
    render(<Markdown pointChip={(id) => <button type="button">punto {id}</button>}>{"Un párrafo [[7 aprobar]] con ficha."}</Markdown>);
    expect(screen.getByRole("button", { name: "punto 7" })).toBeTruthy();
  });

  // Atrapa el ancla con «[object Object]»: la ficha no es parte del título.
  it("keeps a heading's anchor free of the chip", () => {
    const { container } = render(<Markdown>{"## Portada [[2 elegir:A,B]]"}</Markdown>);
    expect(container.querySelector("h2")?.id).toBe("portada");
  });

  // Atrapa quitar `point-chip` del esquema: con allowHtml (notas y páginas de
  // docs) el sanitizador se llevaba la ficha y el marcador desaparecía.
  it("keeps the chip when the body is sanitized (allowHtml)", () => {
    render(<Markdown allowHtml pointChip={(id) => <button type="button">punto {id}</button>}>{"Un párrafo [[7 aprobar]] con ficha."}</Markdown>);
    expect(screen.getByRole("button", { name: "punto 7" })).toBeTruthy();
  });

  // Atrapa abrir el esquema a más que el id: handlers, estilos o un id que no
  // tiene forma de punto escritos a mano en un <point-chip> del cuerpo.
  it("lets a hand-written point-chip through with nothing dangerous", () => {
    const body = '<point-chip data-point-id="7" onclick="alert(1)" style="x:y" class="z" href="javascript:alert(1)"></point-chip>\n\n<point-chip data-point-id="&quot; onmouseover=&quot;x"></point-chip>';
    const seen: string[] = [];
    const { container } = render(<Markdown allowHtml pointChip={(id) => { seen.push(id); return <i data-testid="chip">{id}</i>; }}>{body}</Markdown>);
    expect(seen).toEqual(["7"]);
    expect(container.innerHTML).not.toMatch(/onclick|onmouseover|javascript:|style=/i);
  });
});
