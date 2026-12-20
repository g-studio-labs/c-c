import { afterEach, describe, expect, it, vi } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { OrgSkillDetail, OrgSkillSummary } from "@/types/org-skill";

const mockList = vi.fn<() => Promise<OrgSkillSummary[]>>();
const mockGet = vi.fn<(orgId: string, slug: string, version?: number) => Promise<OrgSkillDetail>>();
const mockCreate = vi.fn();
const mockUpdate = vi.fn();
const mockDelete = vi.fn();
const mockSearchDecisions = vi.fn();
const mockConfirm = vi.fn();
const mockToastSuccess = vi.fn();
const mockToastError = vi.fn();

vi.mock("@/lib/org-skills", async () => {
  const actual = await vi.importActual<typeof import("@/lib/org-skills")>("@/lib/org-skills");
  return {
    ...actual,
    listOrgSkills: (...args: unknown[]) => mockList(...(args as [])),
    getOrgSkill: (orgId: string, slug: string, version?: number) => mockGet(orgId, slug, version),
    createOrgSkill: (...args: unknown[]) => mockCreate(...args),
    updateOrgSkill: (...args: unknown[]) => mockUpdate(...args),
    deleteOrgSkill: (...args: unknown[]) => mockDelete(...args),
    searchOrgDecisions: (...args: unknown[]) => mockSearchDecisions(...args),
  };
});

vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({ currentOrgId: "org-acme" }),
}));

vi.mock("@/store/tasks.store", () => ({
  useTasksStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({
      tree: [{ id: "sp-1", name: "Core", folders: [], lists: [] }],
      fetchTree: vi.fn().mockResolvedValue(undefined),
    }),
}));

vi.mock("@/components/ConfirmDialog", () => ({
  useConfirm: () => mockConfirm,
}));

vi.mock("@/lib/clipboard", () => ({
  copyText: vi.fn(),
}));

vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => mockToastSuccess(...args),
    error: (...args: unknown[]) => mockToastError(...args),
  },
}));

const { default: OrgSkills } = await import("@/components/org/OrgSkills");

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
});

const SAMPLE_SUMMARY: OrgSkillSummary = {
  id: "sk-1",
  orgId: "org-acme",
  spaceId: "sp-1",
  slug: "ux-review",
  name: "UX Review",
  description: "Audit screens against reference rules.",
  enabled: true,
  version: 2,
  renderedSha256: "abcdef1234567890",
  decisionIds: ["dec-1"],
  resolvedDecisions: [
    {
      id: "dec-2",
      resolvedFromId: "dec-1",
      title: "Keep inputs regular size",
      body: "Never shrink text inputs.",
      decidedAt: "2026-12-20T00:00:00Z",
      superseded: true,
    },
  ],
  fileCount: 1,
  updatedAt: "2026-12-20T02:00:00Z",
  createdAt: "2026-12-19T02:00:00Z",
};

const SAMPLE_DETAIL_V2: OrgSkillDetail = {
  ...SAMPLE_SUMMARY,
  body: "# Steps\n\n1. Walk every job.",
  effectiveVersion: 2,
  renderedMarkdown: "---\nname: ux-review\n---\n<!-- ux-review v2 sha256:abcdef1234567890 -->\n\n# Steps\n\n1. Walk every job.\n",
  files: [{ path: "references/rubric.md", content: "# Rubric\nSeverity 0-4" }],
  versions: [
    {
      id: "v-2",
      version: 2,
      renderedSha256: "abcdef1234567890",
      changeNote: "Add keyboard pass",
      createdById: "u-1",
      createdByName: "Alice",
      createdAt: "2026-12-20T02:00:00Z",
    },
    {
      id: "v-1",
      version: 1,
      renderedSha256: "1111112222223333",
      changeNote: "Initial version",
      createdById: "u-1",
      createdByName: "Alice",
      createdAt: "2026-12-19T02:00:00Z",
    },
  ],
  createdById: "u-1",
  updatedById: "u-1",
};

const SAMPLE_DETAIL_V1: OrgSkillDetail = {
  ...SAMPLE_DETAIL_V2,
  effectiveVersion: 1,
  body: "# Steps\n\n1. Initial check.",
  renderedMarkdown: "---\nname: ux-review\n---\n<!-- ux-review v1 sha256:1111112222223333 -->\n\n# Steps\n\n1. Initial check.\n",
  renderedSha256: "1111112222223333",
};

describe("OrgSkills catalog", () => {
  it("lists skills, renders SKILL.md, resolved decisions, files, and version history", async () => {
    mockList.mockResolvedValue([SAMPLE_SUMMARY]);
    mockGet.mockImplementation(async (_org, _slug, ver) =>
      ver === 1 ? SAMPLE_DETAIL_V1 : SAMPLE_DETAIL_V2,
    );

    render(<OrgSkills canWrite={false} />);

    await waitFor(() => {
      expect(screen.getByText("UX Review")).toBeTruthy();
    });
    expect(screen.getByText("1 decisions")).toBeTruthy();
    expect(screen.getByText("1 files")).toBeTruthy();
    await waitFor(() => {
      expect(screen.getByText(/<!-- ux-review v2 sha256:abcdef1234567890 -->/)).toBeTruthy();
    });

    // Viewer cannot see create/edit/delete controls.
    expect(screen.queryByRole("button", { name: /New skill/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Disable/i })).toBeNull();

    // Switch to Decisions & Files tab.
    fireEvent.click(screen.getByRole("button", { name: /Decisions & Files/i }));
    expect(screen.getByText("Keep inputs regular size")).toBeTruthy();
    expect(screen.getByText("Superseded head")).toBeTruthy();
    expect(screen.getByText("references/rubric.md")).toBeTruthy();

    // Switch to Version History and inspect v1.
    fireEvent.click(screen.getByRole("button", { name: /Versions \(2\)/i }));
    expect(screen.getByText("Add keyboard pass")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Inspect/i }));

    await waitFor(() => {
      expect(mockGet).toHaveBeenCalledWith("org-acme", "ux-review", 1);
    });
  });

  it("validates reserved slugs and unsafe file paths, then creates and deletes a skill", async () => {
    mockList.mockResolvedValue([SAMPLE_SUMMARY]);
    mockGet.mockResolvedValue(SAMPLE_DETAIL_V2);
    mockSearchDecisions.mockResolvedValue([]);
    mockCreate.mockResolvedValue({
      ...SAMPLE_DETAIL_V2,
      id: "sk-2",
      slug: "db-safe-change",
      name: "DB Safe Change",
      version: 1,
      effectiveVersion: 1,
    });
    mockDelete.mockResolvedValue(undefined);
    mockConfirm.mockResolvedValue(true);

    render(<OrgSkills canWrite />);

    await waitFor(() => {
      expect(screen.getByRole("button", { name: /New skill/i })).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("button", { name: /New skill/i }));

    fireEvent.change(screen.getByLabelText("Name"), { target: { value: "Reserved Test" } });
    fireEvent.change(screen.getByLabelText("Slug"), { target: { value: "cac-work" } });
    fireEvent.change(screen.getByLabelText(/Description/i), { target: { value: "Test desc" } });
    fireEvent.change(screen.getByLabelText(/Markdown Instructions/i), { target: { value: "# Body" } });

    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(mockToastError).toHaveBeenCalledWith("Slug cannot collide with built-in cac-* skill names");
    expect(mockCreate).not.toHaveBeenCalled();

    // Fix slug, add an unsafe file path -> blocked client-side.
    fireEvent.change(screen.getByLabelText("Slug"), { target: { value: "db-safe-change" } });
    fireEvent.click(screen.getByRole("button", { name: /Add file/i }));
    fireEvent.change(screen.getByPlaceholderText(/scripts\/check\.sh/i), {
      target: { value: "../etc/passwd" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    expect(mockToastError).toHaveBeenCalledWith("Supporting file paths must be scripts/<name> or references/<name>");
    expect(mockCreate).not.toHaveBeenCalled();

    // Fix file path -> creates cleanly.
    fireEvent.change(screen.getByPlaceholderText(/scripts\/check\.sh/i), {
      target: { value: "scripts/check.sh" },
    });
    fireEvent.change(screen.getByPlaceholderText(/File contents/i), {
      target: { value: "#!/bin/sh\necho ok\n" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Create" }));

    await waitFor(() => {
      expect(mockCreate).toHaveBeenCalledWith("org-acme", expect.objectContaining({
        slug: "db-safe-change",
        files: [{ path: "scripts/check.sh", content: "#!/bin/sh\necho ok\n" }],
      }));
    });

    // Delete the active (newly created) skill with confirmation.
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    await waitFor(() => {
      expect(mockDelete).toHaveBeenCalledWith("org-acme", "sk-2");
    });
  });

  it("shows error state with retry and empty state when catalog has no skills", async () => {
    mockList.mockRejectedValueOnce(new Error("network down"));
    render(<OrgSkills canWrite />);

    await waitFor(() => {
      expect(screen.getByText("network down")).toBeTruthy();
    });

    mockList.mockResolvedValueOnce([]);
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.getByText("No organization skills yet")).toBeTruthy();
    });
  });

  it("rejects trailing dots, leading dots/hyphens, spaces, and >128 char filenames", async () => {
    const { validateSkillFilePath } = await import("@/lib/org-skills");
    for (const bad of [
      "scripts/check.",
      "scripts/.bashrc",
      "scripts/-rf",
      `scripts/${"a".repeat(129)}`,
      " scripts/check.sh",
      "scripts/check.sh ",
    ]) {
      expect(validateSkillFilePath(bad)).toBe("invalid-path");
    }
    expect(validateSkillFilePath("scripts/check.sh")).toBeNull();
    expect(validateSkillFilePath(`references/${"a".repeat(128)}`)).toBeNull();
  });
});
