import { useCallback, useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AnsibleManifest } from "@/types/ansible";
import type { PinnedPackage } from "@/types/provisioning-package";

// Una versión publicada no cambia: se baja una vez por hash.
const read = new Map<string, AnsibleManifest>();

/** Lo que declara la versión fijada: de ahí sale el formulario de variables. */
export function usePackageManifest(orgId: string, pinned: PinnedPackage | null) {
  const [state, setState] = useState<{ hash: string; manifest: AnsibleManifest | null }>({ hash: "", manifest: null });
  const [attempt, setAttempt] = useState(0);
  const { id, seq, hash } = pinned ?? { id: "", seq: 0, hash: "" };

  useEffect(() => {
    if (!hash) return;
    let alive = true;
    const known = read.get(hash);
    const answer = known
      ? Promise.resolve(known)
      : invoke<AnsibleManifest | null>("package_manifest", { orgId, packageId: id, seq, hash }).catch(() => null);
    void answer.then((manifest) => {
      if (manifest) read.set(hash, manifest);
      if (alive) setState({ hash, manifest });
    });
    return () => {
      alive = false;
    };
  }, [orgId, id, seq, hash, attempt]);

  const retry = useCallback(() => {
    setState({ hash: "", manifest: null });
    setAttempt((n) => n + 1);
  }, []);
  const answered = !!hash && state.hash === hash;
  return { manifest: answered ? state.manifest : null, failed: answered && !state.manifest, retry };
}

/** Sólo para pruebas: cada una empieza sin nada leído. */
export const forgetPackageManifests = () => read.clear();
