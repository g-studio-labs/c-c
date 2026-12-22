/**
 * Donde va el core del navegador en una compilación que no es la web (ver
 * `vite.config.ts`): el escritorio habla con el suyo por Tauri y nunca llama a
 * éste, y `wasm/pkg` no está en el repo.
 */
export class CacCore {
  constructor(_baseUrl: string, _onEvent: (event: unknown) => void) {}
}

export default async function load(): Promise<never> {
  throw new Error("no-web-core");
}
