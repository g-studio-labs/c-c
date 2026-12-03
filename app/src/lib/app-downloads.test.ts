import { describe, expect, it } from "vitest";

import { detectOS, pickDownloads, pickLatestDesktop, type GitHubRelease } from "./app-downloads";

// Los nombres reales de `desktop-v0.1.14`, como los publica `desktop-release.yml`.
const names = (v: string) => [
  `cac-desktop-${v}-macos-arm64.dmg`,
  `cac-desktop-${v}-macos-x86_64.dmg`,
  `cac-desktop-${v}-windows-x86_64-setup.exe`,
  `cac-desktop_${v}-1_amd64.deb`,
  `cac-desktop-${v}-linux-x86_64.tar.gz`,
  `cac-desktop-${v}-linux-x86_64`,
  `cac-desktop-${v}-windows-x86_64.zip`,
  "SHA256SUMS",
];

const release = (tag: string, assets: string[], extra: Partial<GitHubRelease> = {}): GitHubRelease => ({
  tag_name: tag,
  assets: assets.map((name) => ({ name, browser_download_url: `https://dl/${tag}/${name}`, size: 1 })),
  ...extra,
});

const DESKTOP = release("desktop-v0.1.14", names("0.1.14"));

describe("los instaladores de la app nativa", () => {
  it("ofrece los cinco instaladores en orden, y ni el binario suelto, ni el zip, ni las sumas", () => {
    const { version, downloads } = pickDownloads(DESKTOP);
    expect(version).toBe("0.1.14");
    expect(downloads.map((d) => [d.kind, d.name])).toEqual([
      ["windows", "cac-desktop-0.1.14-windows-x86_64-setup.exe"],
      ["mac-arm", "cac-desktop-0.1.14-macos-arm64.dmg"],
      ["mac-intel", "cac-desktop-0.1.14-macos-x86_64.dmg"],
      ["deb", "cac-desktop_0.1.14-1_amd64.deb"],
      ["tarball", "cac-desktop-0.1.14-linux-x86_64.tar.gz"],
    ]);
  });

  it("el orden de los assets no cambia lo que se ofrece", () => {
    const alReves = { ...DESKTOP, assets: [...DESKTOP.assets].reverse() };
    expect(pickDownloads(alReves).downloads.map((d) => d.name)).toEqual(
      pickDownloads(DESKTOP).downloads.map((d) => d.name),
    );
  });

  it("el principal de macOS es Apple Silicon y el de Linux el .deb", () => {
    const { downloads } = pickDownloads(DESKTOP);
    expect(downloads.find((d) => d.os === "mac")?.kind).toBe("mac-arm");
    expect(downloads.find((d) => d.os === "linux")?.kind).toBe("deb");
    expect(downloads.filter((d) => d.os === "mac")).toHaveLength(2);
  });

  it("si a una release le falta un instalador, no se inventa el enlace", () => {
    const sinIntel = release("desktop-v0.1.14", names("0.1.14").filter((n) => !n.includes("x86_64.dmg")));
    expect(pickDownloads(sinIntel).downloads.map((d) => d.kind)).not.toContain("mac-intel");
  });
});

describe("cuál es la release de la app nativa", () => {
  const TAURI = release("v1.43.0", ["CAC_1.43.0_x64-setup.exe", "CAC_1.43.0_universal.dmg", "CAC_1.43.0_amd64.deb"]);
  const MCP = release("mcp-v1.42.0", ["cac-mcp-linux-x86_64", "SHA256SUMS"]);

  it("toma la desktop-v* entre las de Tauri y las del MCP, aunque la de Tauri vaya primero", () => {
    const found = pickLatestDesktop([TAURI, MCP, DESKTOP]);
    expect(found?.version).toBe("0.1.14");
    expect(found?.downloads[0].url).toContain("desktop-v0.1.14");
  });

  it("toma la más nueva por versión, no por el orden de la lista", () => {
    const vieja = release("desktop-v0.1.9", names("0.1.9"));
    expect(pickLatestDesktop([vieja, DESKTOP])?.version).toBe("0.1.14");
    expect(pickLatestDesktop([DESKTOP, vieja])?.version).toBe("0.1.14");
  });

  it("ignora borradores y prereleases", () => {
    const borrador = release("desktop-v0.1.20", names("0.1.20"), { draft: true });
    const pre = release("desktop-v0.1.21", names("0.1.21"), { prerelease: true });
    expect(pickLatestDesktop([borrador, pre, DESKTOP])?.version).toBe("0.1.14");
  });

  it("ignora una desktop-v* sin instaladores (aún subiendo sus ficheros)", () => {
    const vacia = release("desktop-v0.1.15", ["SHA256SUMS", "cac-desktop-0.1.15-linux-x86_64"]);
    expect(pickLatestDesktop([vacia, DESKTOP])?.version).toBe("0.1.14");
  });

  it("sin ninguna desktop-v* no ofrece nada, en vez de caer en la de Tauri", () => {
    expect(pickLatestDesktop([TAURI, MCP])).toBeNull();
    expect(pickLatestDesktop([])).toBeNull();
  });
});

describe("el sistema de quien mira", () => {
  it.each([
    ["Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/130", "windows"],
    ["Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 Safari/605", "mac"],
    ["Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/130", "linux"],
    // Un móvil dice «Linux» o «Mac OS X», y no instala nada de esto.
    ["Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Mobile", null],
    ["Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15", null],
  ])("%s → %s", (ua, os) => {
    expect(detectOS(ua)).toBe(os);
  });
});
