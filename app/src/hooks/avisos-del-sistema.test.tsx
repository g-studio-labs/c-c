import { beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

/**
 * Un aviso del sistema sale aunque la app tenga el foco.
 *
 * Había una puerta que decía «si la ventana está enfocada, no mandes nada al
 * escritorio». Suena razonable y no lo es: **tener el foco no es estar mirando
 * eso**. Con cac delante en la pantalla de servidores, un directo que llega es
 * justo lo que hay que anunciar.
 *
 * Y era peor de lo que parece. En un gestor de ventanas donde la app pasa mucho
 * tiempo enfocada, no salía **ni un aviso del sistema en todo el día** — se
 * comprobó en el historial de dunst: veintiún avisos del navegador y cero de
 * cac. Quien lo sufre no ve una regla, ve que la app no avisa.
 *
 * Quién decide sigue estando, y con más precisión: el core (`notice.rs`) calla
 * si estás mirando **ese** canal o **esa** conversación, y las menciones se
 * saltan incluso eso.
 */

const enviados: { title: string; body: string }[] = [];
vi.mock("@tauri-apps/plugin-notification", () => ({
  isPermissionGranted: vi.fn(async () => true),
  requestPermission: vi.fn(async () => "granted"),
  sendNotification: (n: { title: string; body: string }) => {
    enviados.push(n);
  },
}));

/** La ventana enfocada: antes, esto bastaba para tragarse el aviso. */
const isFocused = vi.fn(async () => true);
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ isFocused }),
}));

const fuente = () =>
  readFileSync(resolve(process.cwd(), "src/hooks/use-report-events.ts"), "utf8");

beforeEach(() => {
  enviados.length = 0;
});

describe("la puerta del foco", () => {
  /**
   * Se comprueba sobre el fuente porque el conmutador de eventos vive dentro de
   * un `useEffect` con un stream detrás, y montarlo entero para preguntar por
   * una línea traería media aplicación. Lo que hay que fijar es que la decisión
   * **no vuelva**: es una línea que suena sensata y que alguien reintroduciría.
   */
  it("no se le pregunta al foco antes de avisar", async () => {
    const s = fuente();
    expect(s).not.toMatch(/windowIsFocused/);
    expect(s).not.toMatch(/delivery:\s*"focused"/);
  });

});

/**
 * Whether it is worth interrupting for is the core's to say (`notice.rs`).
 * Catches: the text of the other language; the sound of a message for a
 * mention; a direct whose toast reads as a channel's.
 */
describe("a message worth announcing", () => {
  const view = (kind: "Mention" | "Direct" | "ChannelMessage", en: string) =>
    ({ announcement: { kind }, en: { title: en, body: "b" }, es: { title: "x", body: "y" } }) as never;

  it("is said in the language of whoever reads, with the sound of its kind", async () => {
    const { toast } = await import("sonner");
    const { announce } = await import("./use-report-events");
    const message = vi.spyOn(toast, "message").mockReturnValue("");
    const notify = vi.fn();
    announce(view("Mention", "Ana mentioned you in #a"), notify);
    announce(view("Direct", "Ana wrote to you"), notify);
    announce(view("ChannelMessage", "#a"), notify);
    expect(notify.mock.calls).toEqual([
      ["chat:mention", "Ana mentioned you in #a", "b"],
      ["dm:message", "Ana wrote to you", "b"],
      ["chat:message", "#a", "b"],
    ]);
    expect(message.mock.calls.map(([said]) => said)).toEqual(["Ana mentioned you in #a", "Ana wrote to you", "New message in #a"]);
    const { default: i18next } = await import("i18next");
    const before = i18next.language;
    await i18next.changeLanguage("es");
    announce(view("Direct", "Ana wrote to you"), notify);
    await i18next.changeLanguage(before);
    expect(notify).toHaveBeenLastCalledWith("dm:message", "x", "y");
  });
});

describe("el sonido del aviso", () => {
  // Sobre el fuente, por lo mismo que arriba. Rotura que detecta: quitar el
  // tono, o sonar antes de saber que el aviso salió (o cuando falló).
  it("suena cuando el aviso llega al sistema, no antes", () => {
    expect(fuente()).toMatch(/await showDesktopNotification\(\{ title, body \}\);\s*playNotifySound\(kind\);/);
  });
});
