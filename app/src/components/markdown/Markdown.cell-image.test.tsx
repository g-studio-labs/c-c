import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render } from "@testing-library/react";

import Markdown from "@/components/markdown/Markdown";

/**
 * Una página de propuestas pone la imagen de hoy junto a la propuesta en una
 * tabla (command-and-control-577): ahí son miniaturas. En la prosa, como
 * siempre.
 */

afterEach(cleanup);

const table = [
  "| # | Hoy | Propuesta |",
  "|---|---|---|",
  "| 3.2 | ![hoy](/api/v1/docs/d/attachments/a1/raw) | ![propuesta](/api/v1/docs/d/attachments/a2/raw) |",
].join("\n");

describe("una imagen en una celda", () => {
  it("es miniatura, y la de la prosa conserva su tope de siempre", () => {
    const { container } = render(<Markdown>{`${table}\n\n![suelta](/api/v1/docs/d/attachments/a3/raw)`}</Markdown>);
    const cell = [...container.querySelectorAll("td img")];
    expect(cell).toHaveLength(2);
    for (const img of cell) {
      expect(img.className).toContain("max-h-40");
      expect(img.className).not.toContain("max-h-80");
    }
    const prose = container.querySelector("p img");
    expect(prose?.className).toContain("max-h-80");
    expect(prose?.className).not.toContain("max-h-40");
  });

  it("también en un encabezado, y pulsarla la abre a tamaño completo", () => {
    const { container, baseElement } = render(<Markdown>{"| ![x](/api/v1/docs/d/attachments/a1/raw) |\n|---|\n| y |"}</Markdown>);
    const img = container.querySelector("th img") as HTMLElement;
    expect(img.className).toContain("max-h-40");
    expect(baseElement.querySelector("[role=dialog], .fixed")).toBeNull();
    fireEvent.click(img);
    expect(baseElement.querySelectorAll("img").length).toBeGreaterThan(1);
  });
});
