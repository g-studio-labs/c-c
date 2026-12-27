export interface ClientSpace {
  id: string;
  name: string;
  color: string;
  orgName: string;
}

export interface ClientItem {
  id: string;
  folio: string;
  title: string;
  status: "pending" | "in_progress" | "resolved" | "closed";
  createdAt: string;
  updatedAt: string;
}

export interface ClientImage {
  id: string;
  fileName: string;
  contentType: string;
}

export interface ClientComment {
  id: string;
  author: "team" | "client";
  authorName?: string;
  mine: boolean;
  body: string;
  createdAt: string;
  images: ClientImage[];
}

export interface ClientItemDetail extends ClientItem {
  description: string;
  images: ClientImage[];
  comments: ClientComment[];
}

/** Una cuenta de cliente vista por el admin de la organización. */
export interface OrgClient {
  userId: string;
  name: string;
  email: string;
  pending: boolean;
  awaitingConfirmation?: boolean;
  spaceIds: string[];
}
