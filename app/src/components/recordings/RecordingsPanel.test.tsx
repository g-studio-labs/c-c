import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { cleanup, render, screen, waitFor } from "@testing-library/react";

// Lo que contesta el servidor al pedir la lista es lo mismo que se monta: el
// reproductor espera a su pase, y una lista vacía llegando antes lo borraría.
const { lista } = vi.hoisted(() => ({ lista: { actual: [] as unknown[] } }));
vi.mock("@/lib/api", () => ({
  api: { get: vi.fn(async () => ({ success: true, data: lista.actual })), post: vi.fn(), delete: vi.fn() },
  apiUrl: (p: string) => `https://cac.example${p}`,
  codigoDe: () => "",
}));
vi.mock("@/store/auth.store", () => ({
  useAuthStore: { getState: () => ({ accessToken: "el-token" }) },
}));
// `useConfirm` **lanza** fuera de su proveedor, a propósito: es una guarda para
// que nadie lo use donde no hay diálogo que enseñar. Aquí se dobla porque lo
// que se prueba es qué se pinta, no el camino de remove.
// El reproductor pide un pase de adjuntos antes de poner el src.
vi.mock("@/lib/url-ticket", () => ({ urlTicket: vi.fn(async () => "pase-media") }));
vi.mock("@/components/ConfirmDialog", () => ({ useConfirm: () => async () => true }));
const { saveAttachment, toastMock } = vi.hoisted(() => ({
  saveAttachment: vi.fn(),
  toastMock: { loading: vi.fn(() => "aviso"), success: vi.fn(), error: vi.fn(), dismiss: vi.fn() },
}));
vi.mock("@/lib/media", () => ({ saveAttachment }));
vi.mock("sonner", () => ({ toast: toastMock }));

import { fireEvent } from "@testing-library/react";
import RecordingsPanel, { recordingFileName } from "@/components/recordings/RecordingsPanel";
import { useRecordings, type Recording } from "@/store/recordings.store";

afterEach(cleanup);

function rec(over: Partial<Recording> = {}): Recording {
  return {
    id: "rec-1",
    spaceId: "esp-1",
    startedBy: "u-ana",
    startedByName: "Ana",
    status: "ready",
    endedAt: null,
    finalBytes: null,
    error: null,
    startedAt: "2026-09-18T00:00:00Z",
    finalContentType: "video/mp4",
    durationMs: 185_000,
    hasScreen: true,
    ...over,
  };
}

function renderPanel(bySpace: Recording[]) {
  lista.actual = bySpace;
  useRecordings.setState({ bySpace: { "esp-1": bySpace }, loading: {} });
  return render(<RecordingsPanel spaceId="esp-1" />);
}

beforeEach(() => {
  useRecordings.setState({ bySpace: {}, loading: {} });
});

describe("el panel de grabaciones", () => {
  /**
   * Una llamada sin pantalla es **audio**, no un vídeo negro.
   *
   * Un `<video>` con una pista de sólo sonido pinta un rectángulo negro con
   * controles, que se lee como un vídeo roto. El mutante que mata: renderPanel
   * siempre `<video>`.
   */
  it("sólo voz se pinta como audio", async () => {
    const { container } = renderPanel([rec({ finalContentType: "audio/mp4", hasScreen: false })]);
    await waitFor(() => expect(container.querySelector("audio")).toBeTruthy());
    expect(container.querySelector("video")).toBeNull();
  });

  it("y con pantalla, como vídeo", async () => {
    const { container } = renderPanel([rec()]);
    await waitFor(() => expect(container.querySelector("video")).toBeTruthy());
    expect(container.querySelector("audio")).toBeNull();
  });

  /**
   * **Nunca una URL del bucket.**
   *
   * Es la misma regla que en la tienda, comprobada donde de verdad acaba: en el
   * atributo que el navegador va a pedir.
   */
  it("el src va al proxy de cac, con un pase y sin amazonaws", async () => {
    const { container } = renderPanel([rec()]);
    await waitFor(() => expect(container.querySelector("video")).toBeTruthy());
    const src = container.querySelector("video")?.getAttribute("src") ?? "";
    expect(src).toContain("/api/v1/recordings/rec-1/media");
    expect(src).toContain("token=pase-media");
    expect(src).not.toContain("amazonaws");
  });

  /** Lo que todavía se monta no se puede reproducir: no hay fichero. */
  it("una que se está montando no trae reproductor", () => {
    const { container } = renderPanel([rec({ status: "finalizing", finalContentType: undefined })]);
    expect(container.querySelector("video")).toBeNull();
    expect(container.querySelector("audio")).toBeNull();
    expect(document.body.textContent).toContain("Processing");
  });

  /**
   * Una `partial` **sí se ve**, y dice por qué lo está.
   *
   * Hay vídeo: esconderlo por haber perdido una pista sería tirar lo que sí se
   * salvó. Y una etiqueta que diga «parcial» sin explicar qué falta deja a
   * quien la lee sin saber si puede fiarse de lo que oye.
   */
  it("una parcial se ve y se explica", async () => {
    const { container } = renderPanel([rec({ status: "partial" })]);
    await waitFor(() => expect(container.querySelector("video")).toBeTruthy());
    expect(document.body.textContent).toContain("missing track");
    expect(document.body.textContent?.toLowerCase()).toContain("lost");
  });

  /** Una que falló no ofrece un reproductor que no va a poder abrir nada. */
  it("una fallida no trae reproductor", () => {
    const { container } = renderPanel([rec({ status: "failed", finalContentType: undefined })]);
    expect(container.querySelector("video")).toBeNull();
    expect(document.body.textContent).toContain("Failed");
  });

  it("sin nada grabado, lo dice", () => {
    renderPanel([]);
    expect(screen.getByText(/Nothing recorded/i)).toBeTruthy();
  });

  it("la duración se lee en minutos y segundos", () => {
    renderPanel([rec({ durationMs: 185_000 })]);
    expect(document.body.textContent).toContain("3:05");
  });
});

/**
 * Descargar una grabación (10-oct-2026): en la AppImage de entonces no se podía
 * ni escuchar dentro de la app, y para medir el ruido hacía falta el fichero.
 * Mutantes: no deshabilitar mientras baja (dos descargas con un doble clic);
 * otra ruta; el botón en una grabación que aún no está montada; no avisar del
 * fallo; la hora en UTC en el nombre.
 */
describe("descargar una grabación", () => {
  beforeEach(() => {
    saveAttachment.mockReset();
    Object.values(toastMock).forEach((f) => f.mockClear());
  });

  it("un doble clic es una sola descarga, y dice dónde quedó", async () => {
    let soltar!: (v: string) => void;
    saveAttachment.mockReturnValue(new Promise<string>((r) => (soltar = r)));
    renderPanel([rec({ finalContentType: "audio/mp4" })]);
    const boton = screen.getByRole("button", { name: "Download" });
    fireEvent.click(boton);
    fireEvent.click(boton);
    expect(saveAttachment).toHaveBeenCalledTimes(1);
    expect(saveAttachment).toHaveBeenCalledWith("/api/v1/recordings/rec-1/media", expect.stringMatching(/\.m4a$/));
    expect((boton as HTMLButtonElement).disabled).toBe(true);
    soltar("/home/ana/Descargas/cac-grabacion.m4a");
    await waitFor(() => expect((boton as HTMLButtonElement).disabled).toBe(false));
    expect(toastMock.success).toHaveBeenCalledWith(
      expect.stringContaining("/home/ana/Descargas/cac-grabacion.m4a"),
      { id: "aviso" },
    );
  });

  it("si falla, lo dice", async () => {
    saveAttachment.mockRejectedValue(new Error("Server returned 502"));
    renderPanel([rec()]);
    fireEvent.click(screen.getByRole("button", { name: "Download" }));
    await waitFor(() => expect(toastMock.error).toHaveBeenCalled());
    expect(toastMock.success).not.toHaveBeenCalled();
  });

  it("lo que aún se está montando no se descarga", () => {
    renderPanel([rec({ status: "finalizing" })]);
    expect(screen.queryByRole("button", { name: "Download" })).toBeNull();
  });

  it("el nombre lleva la fecha y la hora locales, y la extensión de lo que es", () => {
    // Lo que se espera se arma con los captadores **locales** del mismo
    // instante, y no se escribe a mano: la suite corre bajo UTC, UTC−6 y UTC+13
    // (`test:timezones`), y una hora escrita a mano sólo vale en una. Así se
    // gastó la v1.6.97: la prueba decía «22:53» y en UTC son las 04:53 del 11.
    const iso = "2026-10-11T04:53:00Z";
    const d = new Date(iso);
    const dd = (n: number) => String(n).padStart(2, "0");
    const local = `${d.getFullYear()}-${dd(d.getMonth() + 1)}-${dd(d.getDate())}-${dd(d.getHours())}${dd(d.getMinutes())}`;
    expect(recordingFileName(rec({ startedAt: iso, finalContentType: "audio/mp4" }))).toBe(
      `cac-grabacion-${local}.m4a`,
    );
    expect(recordingFileName(rec({ startedAt: iso }))).toBe(`cac-grabacion-${local}.mp4`);
    // Y no la hora UTC, allí donde se distinguen (en UTC son la misma).
    if (d.getTimezoneOffset() !== 0) {
      expect(recordingFileName(rec({ startedAt: iso }))).not.toContain("-0453.");
    }
  });
});

/** Roturas que atrapa: callar el fallo; decirlo también cuando sí se borró. */
describe("deleting a recording", () => {
  beforeEach(() => Object.values(toastMock).forEach((f) => f.mockClear()));

  it.each([
    ["says why when it stays", () => Promise.reject(new Error("Only whoever started it can delete it")), 1],
    ["says nothing when it goes", () => Promise.resolve(), 0],
  ])("%s", async (_, answer, told) => {
    const before = useRecordings.getState().remove;
    const remove = vi.fn(answer);
    useRecordings.setState({ remove });
    renderPanel([rec()]);
    const button = screen.getByRole("button", { name: "Delete" }) as HTMLButtonElement;
    fireEvent.click(button);
    await waitFor(() => expect(remove).toHaveBeenCalledWith("rec-1", "esp-1"));
    await waitFor(() => expect(button.disabled).toBe(false));
    expect(toastMock.error).toHaveBeenCalledTimes(told);
    if (told)
      expect(toastMock.error).toHaveBeenCalledWith("Could not delete the recording", {
        description: "Only whoever started it can delete it",
      });
    useRecordings.setState({ remove: before });
  });
});
