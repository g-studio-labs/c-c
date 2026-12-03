/**
 * Los instaladores de la app nativa, para ofrecerlos desde la web (a donde
 * lleva la invitación).
 *
 * Se preguntan a la API pública de GitHub y no se escriben a mano: los nombres
 * llevan la versión (`cac-desktop-0.1.14-macos-arm64.dmg`), así que un enlace
 * fijo se queda viejo con la siguiente release. **Nunca `releases/latest`**: esa
 * es la de la app de Tauri (el actualizador lee su `latest.json`) y las de la
 * nativa se publican sin marcarse «latest» a propósito. Se pide la lista y se
 * toma la `desktop-v*` más nueva. Desde la web hace falta
 * `https://api.github.com` en `connect-src` (`web/security-headers.conf`).
 */

export const RELEASES_URL = "https://github.com/g-studio-labs/c-c/releases";
const RELEASES_API = "https://api.github.com/repos/g-studio-labs/c-c/releases?per_page=100";
const DESKTOP_TAG = /^desktop-v(\d+)\.(\d+)\.(\d+)$/;

export type DownloadOS = "windows" | "mac" | "linux";

export type DownloadKind = "windows" | "mac-arm" | "mac-intel" | "deb" | "tarball";

export interface Download {
  kind: DownloadKind;
  os: DownloadOS;
  name: string;
  url: string;
  size: number;
}

export interface LatestDownloads {
  version: string;
  downloads: Download[];
}

export interface GitHubRelease {
  tag_name: string;
  draft?: boolean;
  prerelease?: boolean;
  assets: { name: string; browser_download_url: string; size: number }[];
}

// Lo que se ofrece, en este orden: el primero de cada sistema es el principal.
// Queda fuera el binario suelto, el `.zip` de Windows y `SHA256SUMS`.
const KINDS: { kind: DownloadKind; os: DownloadOS; test: RegExp }[] = [
  { kind: "windows", os: "windows", test: /-windows-x86_64-setup\.exe$/ },
  { kind: "mac-arm", os: "mac", test: /-macos-arm64\.dmg$/ },
  { kind: "mac-intel", os: "mac", test: /-macos-x86_64\.dmg$/ },
  { kind: "deb", os: "linux", test: /\.deb$/ },
  { kind: "tarball", os: "linux", test: /-linux-x86_64\.tar\.gz$/ },
];

/** De una release de GitHub, los instaladores en el orden de `KINDS`. */
export function pickDownloads(release: GitHubRelease): LatestDownloads {
  const downloads: Download[] = [];
  for (const k of KINDS) {
    const a = release.assets.find((x) => k.test.test(x.name));
    if (a) downloads.push({ kind: k.kind, os: k.os, name: a.name, url: a.browser_download_url, size: a.size });
  }
  return { version: release.tag_name.replace(/^desktop-v/, ""), downloads };
}

function versionOf(tag: string): number[] {
  return (DESKTOP_TAG.exec(tag) ?? []).slice(1).map(Number);
}

function newer(a: number[], b: number[]): boolean {
  for (let i = 0; i < 3; i++) if (a[i] !== b[i]) return a[i] > b[i];
  return false;
}

/**
 * La `desktop-v*` más nueva que ya se puede instalar: ni borrador ni
 * prerelease, y con algún instalador (una release recién creada puede estar
 * subiendo sus ficheros). Se compara la versión y no el orden de la lista.
 */
export function pickLatestDesktop(releases: GitHubRelease[]): LatestDownloads | null {
  let best: { version: number[]; found: LatestDownloads } | null = null;
  for (const r of releases) {
    if (r.draft || r.prerelease || !DESKTOP_TAG.test(r.tag_name)) continue;
    const found = pickDownloads(r);
    if (found.downloads.length === 0) continue;
    const version = versionOf(r.tag_name);
    if (!best || newer(version, best.version)) best = { version, found };
  }
  return best?.found ?? null;
}

/** El sistema de quien mira, para poner su instalador primero. */
export function detectOS(userAgent: string): DownloadOS | null {
  // Un móvil no instala la app de escritorio: mejor no recomendar nada.
  if (/Android|iPhone|iPad|iPod/i.test(userAgent)) return null;
  if (/Windows/i.test(userAgent)) return "windows";
  if (/Mac OS X|Macintosh/i.test(userAgent)) return "mac";
  if (/Linux|X11/i.test(userAgent)) return "linux";
  return null;
}

export async function fetchLatestDownloads(): Promise<LatestDownloads> {
  const res = await fetch(RELEASES_API, { headers: { Accept: "application/vnd.github+json" } });
  if (!res.ok) throw new Error(`github ${res.status}`);
  const found = pickLatestDesktop((await res.json()) as GitHubRelease[]);
  if (!found) throw new Error("no desktop release");
  return found;
}
