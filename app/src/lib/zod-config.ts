import { config } from "zod";

/**
 * zod tries `new Function("")` to learn whether it may compile its checks. The
 * CSP says no, and it goes on without: nothing breaks, but every page reported
 * a violation that was nobody's. It asks as soon as an object schema is used,
 * so `main.tsx` imports this before any.
 */
config({ jitless: true });
