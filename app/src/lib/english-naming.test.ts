import { mkdtempSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";
import ts from "typescript";
import { describe, expect, it } from "vitest";

import { LEGACY_SPANISH_IDENTIFIERS, LEGACY_SPANISH_PATHS } from "@/lib/english-naming-allowlist";
import {
  ENGLISH_ALLOW_WORDS,
  MULTI_WORD_SPANISH_PARTICLES,
  SPANISH_VOCABULARY,
} from "@/lib/english-naming-vocab";

// Guard that enforces English naming for TypeScript/TSX code identifiers and filenames across
// app/src/ (command-and-control-188). Comments, JSX text, UI locale strings, quoted object keys,
// and destructuring remappings from external wire fields are intentionally ignored.

const SPANISH_DIACRITIC_RE = /[áéíóúüñÁÉÍÓÚÜÑ]/;
const UNICODE_LETTER_RE = /\p{L}/u;
const UNICODE_LOWER_RE = /\p{Ll}/u;
const UNICODE_UPPER_RE = /\p{Lu}/u;

const SPANISH_SUFFIXES_5 = ["ado", "ada", "ados", "adas", "ido", "ida", "idos", "idas"];
const SPANISH_SUFFIXES_6 = [
  "cion",
  "ciones",
  "miento",
  "mientos",
  "ando",
  "iendo",
  "idad",
  "idades",
  "dora",
  "dores",
  "doras",
];

interface PathFinding {
  relPath: string;
  matched: string[];
}

interface IdentifierFinding {
  key: string;
  location: string;
  name: string;
  matched: string[];
}

interface ScanFindings {
  paths: Map<string, PathFinding>;
  identifiers: Map<string, IdentifierFinding>;
}

interface RatchetReport {
  allowlistOrderErrors: string[];
  newPaths: PathFinding[];
  stalePaths: string[];
  newIdentifiers: IdentifierFinding[];
  staleIdentifiers: string[];
}

function isLetterChar(ch: string): boolean {
  const code = ch.charCodeAt(0);
  if (code <= 127) {
    return (code >= 65 && code <= 90) || (code >= 97 && code <= 122);
  }
  return UNICODE_LETTER_RE.test(ch);
}

function isLowerChar(ch: string): boolean {
  const code = ch.charCodeAt(0);
  if (code <= 127) {
    return code >= 97 && code <= 122;
  }
  return UNICODE_LOWER_RE.test(ch);
}

function isUpperChar(ch: string): boolean {
  const code = ch.charCodeAt(0);
  if (code <= 127) {
    return code >= 65 && code <= 90;
  }
  return UNICODE_UPPER_RE.test(ch);
}

function splitIdentifierWords(name: string): string[] {
  const words: string[] = [];
  let start = -1;
  let prevLower = false;
  let prevUpper = false;

  for (let i = 0; i < name.length; i++) {
    const ch = name[i];
    if (!isLetterChar(ch)) {
      if (start !== -1) {
        words.push(name.slice(start, i).toLowerCase());
        start = -1;
      }
      prevLower = false;
      prevUpper = false;
      continue;
    }
    const currUpper = isUpperChar(ch);
    const currLower = !currUpper && isLowerChar(ch);
    if (start !== -1) {
      if (prevLower && currUpper) {
        words.push(name.slice(start, i).toLowerCase());
        start = i;
      } else if (prevUpper && currUpper && i + 1 < name.length && isLowerChar(name[i + 1])) {
        // Keep pluralized acronyms together (e.g. URLs, IDs, SLAs, localImageURLs).
        const isAcronymPluralS =
          name[i + 1] === "s" &&
          (i + 2 === name.length || !isLetterChar(name[i + 2]) || isUpperChar(name[i + 2]));
        if (!isAcronymPluralS) {
          words.push(name.slice(start, i).toLowerCase());
          start = i;
        }
      }
    } else {
      start = i;
    }
    prevLower = currLower;
    prevUpper = currUpper;
  }
  if (start !== -1) {
    words.push(name.slice(start).toLowerCase());
  }
  return words;
}

const spanishWordsCache = new Map<string, string[]>();

function spanishWordsIn(name: string): string[] {
  const cached = spanishWordsCache.get(name);
  if (cached !== undefined) {
    return cached;
  }
  const words = splitIdentifierWords(name);
  const hits: string[] = [];
  for (let idx = 0; idx < words.length; idx++) {
    const w = words[idx];
    if (SPANISH_DIACRITIC_RE.test(w)) {
      hits.push(w);
      continue;
    }
    if (w.length < 2 || ENGLISH_ALLOW_WORDS.has(w)) {
      continue;
    }
    if (w === "el") {
      if (words.length > 1 && idx < words.length - 1) {
        hits.push(w);
      }
      continue;
    }
    if (MULTI_WORD_SPANISH_PARTICLES.has(w)) {
      if (words.length > 1) {
        hits.push(w);
      }
      continue;
    }
    if (SPANISH_VOCABULARY.has(w)) {
      hits.push(w);
      continue;
    }
    if (w.length >= 7 && w.endsWith("mente")) {
      hits.push(w);
      continue;
    }
    if (w.length >= 6 && SPANISH_SUFFIXES_6.some((suffix) => w.endsWith(suffix))) {
      hits.push(w);
      continue;
    }
    if (w.length >= 5 && SPANISH_SUFFIXES_5.some((suffix) => w.endsWith(suffix))) {
      hits.push(w);
      continue;
    }
  }
  spanishWordsCache.set(name, hits);
  return hits;
}

function scanTsSourceFile(rel: string, fullPath: string, findings: ScanFindings): void {
  const sourceText = readFileSync(fullPath, "utf8");
  const scriptKind = fullPath.endsWith(".tsx") ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  const sourceFile = ts.createSourceFile(rel, sourceText, ts.ScriptTarget.Latest, false, scriptKind);

  const recordName = (rawName: string, posNode: ts.Node) => {
    const cleaned = rawName.replace(/^#/, "");
    if (!cleaned || cleaned === "_") return;
    const matched = spanishWordsIn(cleaned);
    if (matched.length === 0) return;
    const key = `${rel}:${cleaned}`;
    if (findings.identifiers.has(key)) return;
    const line = sourceFile.getLineAndCharacterOfPosition(posNode.getStart(sourceFile)).line + 1;
    findings.identifiers.set(key, {
      key,
      location: `${rel}:${line}`,
      name: cleaned,
      matched,
    });
  };

  const recordIdent = (node: ts.Node | undefined) => {
    if (node && ts.isIdentifier(node)) {
      recordName(node.text, node);
    }
  };

  const recordBindingName = (binding: ts.BindingName | undefined) => {
    if (!binding) return;
    if (ts.isIdentifier(binding)) {
      recordIdent(binding);
    } else if (ts.isObjectBindingPattern(binding)) {
      for (const element of binding.elements) {
        // Check `element.name` (the declared local binding), allowing `{ nombre_columna: columnName }`.
        recordBindingName(element.name);
      }
    } else if (ts.isArrayBindingPattern(binding)) {
      for (const element of binding.elements) {
        if (ts.isBindingElement(element)) {
          recordBindingName(element.name);
        }
      }
    }
  };

  const visit = (node: ts.Node) => {
    if (
      ts.isFunctionDeclaration(node) ||
      ts.isFunctionExpression(node) ||
      ts.isClassDeclaration(node) ||
      ts.isClassExpression(node) ||
      ts.isInterfaceDeclaration(node) ||
      ts.isTypeAliasDeclaration(node) ||
      ts.isEnumDeclaration(node) ||
      ts.isModuleDeclaration(node) ||
      ts.isTypeParameterDeclaration(node) ||
      ts.isNamedTupleMember(node)
    ) {
      if (node.name && ts.isIdentifier(node.name)) {
        recordIdent(node.name);
      }
    } else if (ts.isVariableDeclaration(node) || ts.isParameter(node)) {
      recordBindingName(node.name);
    } else if (
      ts.isMethodDeclaration(node) ||
      ts.isMethodSignature(node) ||
      ts.isPropertyDeclaration(node) ||
      ts.isPropertySignature(node) ||
      ts.isGetAccessorDeclaration(node) ||
      ts.isSetAccessorDeclaration(node) ||
      ts.isEnumMember(node) ||
      ts.isPropertyAssignment(node)
    ) {
      if (ts.isIdentifier(node.name) || ts.isPrivateIdentifier(node.name)) {
        recordName(node.name.text, node.name);
      }
    } else if (ts.isImportClause(node)) {
      recordIdent(node.name);
    } else if (ts.isNamespaceImport(node) || ts.isNamespaceExport(node)) {
      recordIdent(node.name);
    } else if (ts.isImportSpecifier(node) || ts.isExportSpecifier(node)) {
      if (node.propertyName) {
        recordIdent(node.name);
      }
    } else if (ts.isLabeledStatement(node)) {
      recordIdent(node.label);
    }
    ts.forEachChild(node, visit);
  };

  visit(sourceFile);
}

function scanAppSourceTree(rootDir: string): ScanFindings {
  const findings: ScanFindings = {
    paths: new Map(),
    identifiers: new Map(),
  };

  const walk = (dir: string) => {
    for (const entry of readdirSync(dir)) {
      if (entry.startsWith(".") || entry === "node_modules" || entry === "dist") {
        continue;
      }
      const fullPath = join(dir, entry);
      const rel = relative(rootDir, fullPath).replace(/\\/g, "/");
      const matchedPath = spanishWordsIn(entry);
      if (matchedPath.length > 0) {
        findings.paths.set(rel, { relPath: rel, matched: matchedPath });
      }
      const st = statSync(fullPath);
      if (st.isDirectory()) {
        walk(fullPath);
      } else if (entry.endsWith(".ts") || entry.endsWith(".tsx")) {
        scanTsSourceFile(rel, fullPath, findings);
      }
    }
  };

  walk(rootDir);
  return findings;
}

function checkSortedUnique(listName: string, entries: readonly string[]): string[] {
  const errs: string[] = [];
  for (let i = 1; i < entries.length; i++) {
    if (entries[i] === entries[i - 1]) {
      errs.push(`${listName} contains duplicate "${entries[i]}"`);
    } else if (entries[i] < entries[i - 1]) {
      errs.push(`${listName} out of order: "${entries[i]}" after "${entries[i - 1]}"`);
    }
  }
  return errs;
}

function evaluateRatchet(
  found: ScanFindings,
  allowedPaths: readonly string[],
  allowedIdentifiers: readonly string[],
): RatchetReport {
  const allowlistOrderErrors = [
    ...checkSortedUnique("LEGACY_SPANISH_PATHS", allowedPaths),
    ...checkSortedUnique("LEGACY_SPANISH_IDENTIFIERS", allowedIdentifiers),
  ];

  const allowedPathSet = new Set(allowedPaths);
  const stalePaths = allowedPaths.filter((p) => !found.paths.has(p));
  const newPaths = [...found.paths.values()]
    .filter((pf) => !allowedPathSet.has(pf.relPath))
    .sort((a, b) => (a.relPath < b.relPath ? -1 : a.relPath > b.relPath ? 1 : 0));

  const allowedIdentSet = new Set(allowedIdentifiers);
  const staleIdentifiers = allowedIdentifiers.filter((id) => !found.identifiers.has(id));
  const newIdentifiers = [...found.identifiers.values()]
    .filter((idf) => !allowedIdentSet.has(idf.key))
    .sort((a, b) => (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));

  return {
    allowlistOrderErrors,
    newPaths,
    stalePaths,
    newIdentifiers,
    staleIdentifiers,
  };
}

function isReportOk(report: RatchetReport): boolean {
  return (
    report.allowlistOrderErrors.length === 0 &&
    report.newPaths.length === 0 &&
    report.stalePaths.length === 0 &&
    report.newIdentifiers.length === 0 &&
    report.staleIdentifiers.length === 0
  );
}

function formatRatchetFailure(report: RatchetReport): string {
  const sections: string[] = [];
  if (report.allowlistOrderErrors.length > 0) {
    sections.push(
      `allowlist must remain strictly sorted without duplicates:\n  ${report.allowlistOrderErrors.join("\n  ")}`,
    );
  }
  if (report.newPaths.length > 0) {
    const lines = report.newPaths.map((p) => `${p.relPath} (Spanish: ${p.matched.join(", ")})`);
    sections.push(
      `new Spanish filenames/directories found in app/src (rename to English; do not add to LEGACY_SPANISH_PATHS):\n  ${lines.join("\n  ")}`,
    );
  }
  if (report.newIdentifiers.length > 0) {
    const lines = report.newIdentifiers.map(
      (id) => `${id.location}: ${id.name} (Spanish: ${id.matched.join(", ")})`,
    );
    sections.push(
      `new Spanish TS/TSX identifiers found in app/src (rename to English; do not add to LEGACY_SPANISH_IDENTIFIERS):\n  ${lines.join("\n  ")}`,
    );
  }
  if (report.stalePaths.length > 0) {
    sections.push(
      `stale entries in LEGACY_SPANISH_PATHS (remove these lines so the allowlist only shrinks):\n  ${report.stalePaths.join("\n  ")}`,
    );
  }
  if (report.staleIdentifiers.length > 0) {
    sections.push(
      `stale entries in LEGACY_SPANISH_IDENTIFIERS (remove these lines so the allowlist only shrinks):\n  ${report.staleIdentifiers.join("\n  ")}`,
    );
  }
  return sections.join("\n\n");
}

describe("English naming guard for app/src", () => {
  it("allows no new Spanish filenames or identifiers and keeps no stale allowlist entries", () => {
    // Use process.cwd() rather than import.meta.url, which is an http: URL under jsdom.
    const srcRoot = join(process.cwd(), "src");
    const findings = scanAppSourceTree(srcRoot);
    const report = evaluateRatchet(findings, LEGACY_SPANISH_PATHS, LEGACY_SPANISH_IDENTIFIERS);
    if (!isReportOk(report)) {
      throw new Error(`English naming guard failed:\n\n${formatRatchetFailure(report)}`);
    }
  }, 30_000);

  it("splits camelCase, PascalCase, snake_case, kebab-case, and plural acronyms", () => {
    expect(splitIdentifierWords("useEncogerEnLlamada")).toEqual(["use", "encoger", "en", "llamada"]);
    expect(splitIdentifierWords("avisos-del-sistema.test.tsx")).toEqual([
      "avisos",
      "del",
      "sistema",
      "test",
      "tsx",
    ]);
    expect(splitIdentifierWords("UMBRAL_DE_CARGA")).toEqual(["umbral", "de", "carga"]);
    expect(splitIdentifierWords("localImageURLs")).toEqual(["local", "image", "urls"]);
    expect(splitIdentifierWords("checkSLAs")).toEqual(["check", "slas"]);
  });

  it("detects Spanish diacritics, vocabulary, and suffixes while allowing English cognates", () => {
    for (const spanish of [
      "bandeja.ts",
      "useEncogerEnLlamada",
      "cambiarContraseña",
      "reciénAsignados",
      "sincronizandoDatos",
      "visibilidadPublica",
      "orgDelCanal",
      "EN_EL_MENU",
    ]) {
      expect(spanishWordsIn(spanish).length, `expected "${spanish}" to match Spanish`).toBeGreaterThan(0);
    }

    for (const english of [
      "AccountMenu.tsx",
      "Agenda",
      "Actor",
      "Canonical",
      "CheckSLAs",
      "DecisionForm",
      "DOC_RESPONDER_HEADER",
      "english-naming.test.ts",
      "localImageURLs",
    ]) {
      expect(spanishWordsIn(english), `expected "${english}" to pass as English`).toEqual([]);
    }
  });

  it("catches synthetic Spanish TS/TSX identifiers, Spanish filenames, and stale allowlist entries while respecting UI strings and boundary remappings", () => {
    const tempRoot = mkdtempSync(join(tmpdir(), "english-naming-guard-"));
    try {
      const cleanTsx = `
// Comentario en castellano permitido.
interface WireUserRow {
  display_name: string;
}

export function UserGreeting(props: { row: Record<string, string> }) {
  // Boundary remap from an external Spanish column key into an English local identifier:
  const { nombre_visible: displayName } = props.row;
  const localizedLabels = { "es-MX": "Guardar cambios en la bandeja" };
  return <div title={localizedLabels["es-MX"]}>Hola {displayName}</div>;
}
`;
      writeFileSync(join(tempRoot, "UserGreeting.tsx"), cleanTsx, "utf8");

      const cleanFindings = scanAppSourceTree(tempRoot);
      const cleanReport = evaluateRatchet(cleanFindings, [], []);
      expect(isReportOk(cleanReport), formatRatchetFailure(cleanReport)).toBe(true);

      const spanishTsx = `
interface FiltroBandeja {
  soloAbiertas: boolean;
}

export function abrirBandejaEntrada(usuarioActual: string, filtro: FiltroBandeja) {
  const estadoCarga = { cargandoDatos: filtro.soloAbiertas };
  return { user: usuarioActual, state: estadoCarga };
}
`;
      const spanishFile = join(tempRoot, "bandeja-nueva.tsx");
      writeFileSync(spanishFile, spanishTsx, "utf8");

      const mutatedFindings = scanAppSourceTree(tempRoot);
      const mutatedReport = evaluateRatchet(mutatedFindings, [], []);
      expect(isReportOk(mutatedReport)).toBe(false);
      expect(mutatedReport.newPaths.map((p) => p.relPath)).toEqual(["bandeja-nueva.tsx"]);
      const expectedIdents = [
        "bandeja-nueva.tsx:FiltroBandeja",
        "bandeja-nueva.tsx:abrirBandejaEntrada",
        "bandeja-nueva.tsx:cargandoDatos",
        "bandeja-nueva.tsx:estadoCarga",
        "bandeja-nueva.tsx:filtro",
        "bandeja-nueva.tsx:soloAbiertas",
        "bandeja-nueva.tsx:usuarioActual",
      ];
      expect(mutatedReport.newIdentifiers.map((id) => id.key)).toEqual(expectedIdents);

      // Removing the legacy Spanish file while leaving its entries in the allowlist must fail.
      rmSync(spanishFile);
      const shrunkFindings = scanAppSourceTree(tempRoot);
      const staleReport = evaluateRatchet(shrunkFindings, ["bandeja-nueva.tsx"], expectedIdents);
      expect(isReportOk(staleReport)).toBe(false);
      expect(staleReport.stalePaths).toEqual(["bandeja-nueva.tsx"]);
      expect(staleReport.staleIdentifiers).toEqual(expectedIdents);
    } finally {
      rmSync(tempRoot, { recursive: true, force: true });
    }
  });
});
