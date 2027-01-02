export interface AdminUser {
  id: string;
  username: string;
  email: string;
  name: string;
  isSuperadmin: boolean;
  createdAt: string;
}

export interface CreateUserPayload {
  username: string;
  password: string;
  // Obligatorios al crear, igual que en `CreateUserRequest` del backend.
  email: string;
  name: string;
  isSuperadmin?: boolean;
}

/** The whole form: what it leaves out is emptied or taken away. */
export interface UpdateUserPayload {
  /** Empty or missing, the one there was stays. */
  password?: string;
  email: string;
  name: string;
  isSuperadmin: boolean;
}
