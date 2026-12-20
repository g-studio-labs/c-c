export interface OrgSkillFile {
  path: string;
  content: string;
}

export interface ResolvedOrgSkillDecision {
  id: string;
  resolvedFromId?: string;
  title: string;
  body: string;
  decidedAt: string;
  superseded?: boolean;
}

export interface OrgSkillVersionSummary {
  id: string;
  version: number;
  renderedSha256: string;
  changeNote?: string;
  createdById: string;
  createdByName?: string;
  createdAt: string;
}

export interface OrgSkillSummary {
  id: string;
  orgId: string;
  spaceId?: string;
  slug: string;
  name: string;
  description: string;
  enabled: boolean;
  version: number;
  renderedSha256: string;
  decisionIds: string[];
  resolvedDecisions: ResolvedOrgSkillDecision[];
  fileCount: number;
  latestVersion?: OrgSkillVersionSummary;
  updatedAt: string;
  createdAt: string;
}

export interface OrgSkillDetail extends OrgSkillSummary {
  body: string;
  effectiveVersion: number;
  renderedMarkdown: string;
  files: OrgSkillFile[];
  versions: OrgSkillVersionSummary[];
  createdById: string;
  updatedById: string;
}

export interface CreateOrgSkillPayload {
  slug: string;
  name: string;
  description: string;
  body: string;
  spaceId?: string;
  decisionIds?: string[];
  files?: OrgSkillFile[];
  enabled?: boolean;
  changeNote?: string;
}

export interface UpdateOrgSkillPayload {
  name?: string;
  description?: string;
  body?: string;
  spaceId?: string;
  decisionIds?: string[];
  files?: OrgSkillFile[];
  enabled?: boolean;
  changeNote?: string;
}

export interface DecisionSearchCandidate {
  id: string;
  title: string;
  where?: string;
}
