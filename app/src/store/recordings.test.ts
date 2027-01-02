import { describe, expect, it } from "vitest";

import { mediaUrl } from "./recordings.store";

describe("la url del fichero", () => {
  /**
   * **Nunca una URL del bucket.**
   *
   * Una URL firmada de S3 que se escapa de una pantalla sigue valiendo hasta
   * que caduca, y esto es una reunión entera. El proxy de cac pide credencial en
   * cada petición y se puede cortar.
   */
  it("va por el proxy de cac y no por amazonaws", () => {
    const url = mediaUrl("rec-1", "pase-1");
    expect(url).toContain("/api/v1/recordings/rec-1/media");
    expect(url).not.toContain("amazonaws");
    expect(url).not.toContain("s3");
  });

  /** Y con un pase en la consulta: un `<video src>` no manda cabeceras, y el
   * token de acceso ya no vale en una URL. */
  it("lleva el pase de adjuntos, porque un <video> no puede mandar cabeceras", () => {
    const url = mediaUrl("rec-1", "pase-1");
    expect(url).toContain("token=pase-1");
    expect(url).not.toContain("el-token");
  });
});
