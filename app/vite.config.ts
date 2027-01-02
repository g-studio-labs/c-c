import path from "path";
import tailwindcss from "@tailwindcss/vite";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { browserCheckPlugin } from "./web/browser-check.plugin";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async ({ mode }) => ({
  plugins: [react(), tailwindcss(), mode === "web" && browserCheckPlugin()],

  // La versión web vive en cac.guz-studio.dev/app (mismo origen que la API).
  // La de escritorio se sirve desde la raíz del webview, como siempre.
  base: mode === "web" ? "/app/" : "/",
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "./src"),
      // El core del navegador se compila (`wasm/build.sh`) y no está en el
      // repo: sólo la web lo lleva. El escritorio tiene que compilar sin él.
      "cac-web": path.resolve(__dirname, mode === "web" ? "../wasm/pkg/cac_web.js" : "./src/lib/core/no-web.ts"),
    },
  },

  // pdf.js's worker is an `.mjs`, and nginx has no type for that: it went out as
  // `application/octet-stream`, which with `nosniff` no browser runs, and no PDF
  // opened on the web. As `.js` it has its type, and is compressed too.
  build: {
    rollupOptions: {
      output: {
        assetFileNames: ({ names }) => `assets/[name]-[hash]${names[0]?.endsWith(".mjs") ? ".js" : "[extname]"}`,
      },
    },
  },

  // Keep function and class names through minification.
  //
  // Without this a crash reports its component stack as `swt@…`, `iwt@…` — the
  // minified names — and the card the error boundary files is unreadable: the
  // one time it fired, the component had to be deduced from the route and a
  // stray `aside` in the stack. `keepNames` makes that stack say `DMSwitcher`.
  //
  // It costs a little bundle size, which is the wrong thing to optimise here:
  // this ships as an 86 MB desktop app, and the name is what turns a screenshot
  // into a fix.
  esbuild: { keepNames: true },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    fs: { allow: [__dirname, path.resolve(__dirname, "../wasm/pkg")] },
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));
