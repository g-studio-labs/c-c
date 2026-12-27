export type OrgRole = "admin" | "member" | "viewer";

export interface Organization {
  id: string;
  name: string;
  slug: string;
  role: OrgRole; // caller's role in this org
  /** How many people are in it. Counted server-side; see OrganizationResponse. */
  memberCount: number;
  createdAt: string;
  domain?: string;
  defaultInviteRole?: OrgRole;
  guestsCanUseDevTools: boolean;
  /**
   * Impide dar por hecha una tarea con subtareas abiertas.
   *
   * Apagado de salida: cerrar el padre a sabiendas es legítimo — a veces lo que
   * queda ya no hace falta. Es una decisión de equipo y no de quien arrastra la
   * tarjeta, y por eso vive en la organización.
   */
  doneNeedsSubtasksDone: boolean;
  /**
   * La zona del equipo (IANA). Las reuniones nacen en ella y cada quien las ve
   * convertidas a su hora. Vacía = sin decidir.
   */
  timezone?: string;
}

export interface OrgMember {
  userId: string;
  username: string;
  /** Cómo se le llama. Puede faltar; ver `nombreDe`. */
  name?: string;
  email?: string;
  role: OrgRole;
  /** Absent means the account has done nothing since this began being kept. */
  lastSeenAt?: string | null;
  /** Dada de alta por correo y sin terminar el registro: se le puede reenviar el enlace. */
  setupPending?: boolean;
}

export interface CreateOrganizationPayload {
  name: string;
  slug?: string;
}

export interface AddMemberPayload {
  userId: string;
  role: OrgRole;
}

export type InvitationStatus = "pending" | "accepted" | "declined" | "revoked";

export interface Invitation {
  id: string;
  orgId: string;
  orgName: string;
  role: OrgRole;
  status: InvitationStatus;
  invitedBy: string; // inviter username
  invitedUser?: string; // invitee username (org-side listing only)
  createdAt: string;
  // Sólo en la vista de administración: ahí sí llegan las caducadas, y sin la
  // fecha no habría forma de distinguirlas de las vigentes.
  expiresAt?: string;
}

export interface CreateInvitationPayload {
  userId: string;
  role: OrgRole;
}

/** roleAtLeast mirrors the backend rank: admin > member > viewer. */
const RANK: Record<OrgRole, number> = { admin: 3, member: 2, viewer: 1 };
export function roleAtLeast(have: OrgRole, min: OrgRole): boolean {
  return RANK[have] >= RANK[min];
}

/** Dar de alta por correo (ver `backend/internal/core/domain/account.go`). */
export interface CreateAccountPayload {
  name: string;
  email: string;
  role: OrgRole;
}

export interface CreateAccountResponse {
  /** `created`: cuenta nueva; `invited`: el correo ya tenía cuenta. */
  status: "created" | "invited";
  userId: string;
  emailSent: boolean;
  /** Sólo si el correo no salió: el enlace para pasarlo a mano. */
  link?: string;
  /** No salió el correo y el enlace no se entrega: la cuenta es de otra organización también. */
  linkWithheld?: boolean;
}
