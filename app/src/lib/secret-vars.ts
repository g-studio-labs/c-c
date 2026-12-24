/**
 * Lo que trae con su valor algo que el manifiesto declara secreto. La regla es
 * la del backend (`ExposedSecrets`) y se prueba con los mismos casos
 * (`testdata/secret_vars.json`): sin mayúsculas ni separadores, contra el
 * nombre y contra el `from`, a cualquier profundidad.
 */
export interface DeclaredVar {
  name: string;
  from?: string | null;
  secret?: boolean;
}

const fold = (name: string) => name.toLowerCase().replace(/[-_.]/g, "");
const PLAIN = /^[A-Za-z_][A-Za-z0-9_]{0,63}$/;

export function exposedSecrets(vars: Record<string, unknown>, declared: DeclaredVar[]): string[] {
  const secret = new Set(declared.filter((v) => v.secret || v.from).flatMap((v) => [v.name, v.from ?? ""]).filter(Boolean).map(fold));
  const found: string[] = [];
  const visit = (top: string, key: string, value: unknown) => {
    if (secret.has(fold(key)) && value !== null && value !== "") {
      const name = key === top || PLAIN.test(key) ? key : top;
      if (!found.includes(name)) found.push(name);
      return;
    }
    walk(top, value);
  };
  const walk = (top: string, value: unknown) => {
    // Una lista entra aquí también: sus índices no son nombres de nadie.
    if (value && typeof value === "object") for (const key of Object.keys(value).sort()) visit(top, key, (value as Record<string, unknown>)[key]);
  };
  for (const key of Object.keys(vars).sort()) visit(key, key, vars[key]);
  return found;
}
