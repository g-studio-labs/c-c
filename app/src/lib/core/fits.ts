/**
 * Why the core cannot run in this browser, or `null`. To be asked before it is
 * downloaded: in an engine that compiles it wrong it does start, and then
 * breaks in the middle of something.
 *
 * Safari before 17.4 is that engine: its compiler corrupts the memory of
 * WebAssembly (bugs.webkit.org 263913), seen here with WebKit 16.4 and 17.0.
 * It is told by `Promise.withResolvers`, which came in that version, and with
 * which Chrome and Edge start at 119. The public pages do not use the core and
 * stay out of this: `web/browser-check.js` is what looks after them.
 * See docs/web-browsers.md.
 */
export function whyCoreCannotRun(): "noWasm" | "old" | null {
  if (typeof WebAssembly === "undefined") return "noWasm";
  if (!("withResolvers" in Promise)) return "old";
  return null;
}
