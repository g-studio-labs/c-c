import { isTauri } from "@/lib/platform";

/**
 * Whose page this is, in a browser.
 *
 * A page belongs to one person from the moment they come in. When they leave
 * or someone else comes in, here or in another tab, the page is loaded again:
 * that is the only thing that empties every store, every cache of a module and
 * whatever is half way, without each one having to remember to. What the
 * stores keep in `localStorage` has an owner too, and is dropped **before any
 * store reads it** when the one who comes is someone else.
 *
 * `main.tsx` imports this file first for that. A store has nothing to do to be
 * covered but keep its things under `cac-`; the guard that every one does is
 * `seat.test.ts`.
 */
const OWNER = "cac-owner";
/** What is there after someone left on purpose: nobody's, and not to be read. */
const LEFT = "-";
const SESSION = "cac-auth";

/** What stays when a person goes: how it looks and in which language. */
const LOOK = ["cac-theme", "cac-locale"];

/** Removes everything of cac from the storage, except `keep`. */
export function forget(storage: Storage, keep: string[]): void {
  const keys = Array.from({ length: storage.length }, (_, i) => storage.key(i) ?? "");
  for (const key of keys) {
    if ((key.startsWith("cac-") || key === "access_token") && !keep.includes(key)) storage.removeItem(key);
  }
}

/** `null` donde el navegador no guarda nada para este sitio: sólo tocarlo lanza. */
function box(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

export function storedPerson(): string | null {
  try {
    return JSON.parse(box()?.getItem(SESSION) ?? "null")?.state?.session?.id ?? null;
  } catch {
    return null;
  }
}

function openPage(): string | null {
  const storage = box();
  if (isTauri || !storage) return null;
  const person = storedPerson();
  const owner = storage.getItem(OWNER);
  if (owner === LEFT || (person && owner && person !== owner)) {
    forget(storage, [...LOOK, SESSION, "access_token"]);
  }
  if (person) storage.setItem(OWNER, person);
  // Someone whose session ran out keeps what was not sent yet, for when they
  // come back. The page is still theirs: anyone else who comes in reloads it.
  return person ?? storage.getItem(OWNER);
}

let owner = openPage();
let inside = isTauri ? null : storedPerson();
let leaving = false;
/** Si el core llegó a decir que hay alguien. */
let confirmed = false;

/** Tells who is in. `false` if the page is of someone else and is going away. */
export function sit(person: string | null, reload: () => void = reloadApp): boolean {
  if (isTauri || leaving) return true;
  confirmed ||= person !== null;
  // Un registro a medias dice que hay alguien y el core no lo lee: cargar otra
  // vez no cambia nada, y sería para siempre.
  const stuck = !confirmed && storedPerson() !== null;
  if (person ? owner && owner !== person : inside && !stuck) {
    leaving = true;
    reload();
    return false;
  }
  if (person && owner !== person) {
    owner = person;
    box()?.setItem(OWNER, person);
  }
  inside = person;
  return true;
}

/** From here on whoever is leaving takes care of the page. */
export function startLeaving(): void {
  leaving = true;
}

/** Leaves nothing of the person in this browser. */
export function emptySeat(): void {
  const storage = box();
  if (!storage) return;
  forget(storage, LOOK);
  // A store may still write before the page goes: the next one drops it.
  storage.setItem(OWNER, LEFT);
}

/** To the entrance: the address may be of something of the one who left. */
export function reloadApp(): void {
  window.location.replace(import.meta.env.BASE_URL);
}
