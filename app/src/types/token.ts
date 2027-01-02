export interface AccessToken {
  id: string;
  name: string;
  preview: string;
  lastUsedAt?: string | null;
  expiresAt?: string | null;
  createdAt: string;
  /** Empty or absent means read-only. */
  scopes?: string[];
}
