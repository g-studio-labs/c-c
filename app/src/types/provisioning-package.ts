import type { ProvisioningRisk } from "./server-config";

/** Lo que se elige de una versión, sacado de su manifiesto (`docs/integrations/provisioning.md` §7). */
export interface PackagePlaybook {
  id: string;
  name: string;
  file: string;
  description?: string;
  risk: ProvisioningRisk;
  verify?: string;
}

export interface PackageVersion {
  seq: number;
  hash: string;
  note?: string;
  commit?: string;
  playbooks: PackagePlaybook[];
  /** `mcp`: la publicó un agente o una terminal, no una persona. */
  source?: string;
}

export interface ProvisioningPackage {
  id: string;
  name: string;
  description?: string;
  current: PackageVersion | null;
}

/** El paquete que fija la config de un servidor. */
export interface PinnedPackage {
  id: string;
  name: string;
  seq: number;
  hash: string;
}
