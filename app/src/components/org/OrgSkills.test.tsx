import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import type { OrgSkillDetail, OrgSkillSummary } from "@/lib/core/org";

import { useOrgSkillsStore } from "@/store/org-skills.store";

const { ask } = vi.hoisted(() => ({ ask: vi.fn() }));
vi.mock("@/lib/core/org", async (real) => ({ ...(await real<object>()), askOrg: ask }));
const mockConfirm = vi.fn();
const mockToastSuccess = vi.fn();
const mockToastError = vi.fn();

vi.mock("@/store/orgs.store", () => ({
  useOrgsStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({ currentOrgId: "org-acme" }),
}));

vi.mock("@/store/tasks.store", () => ({
  useTasksStore: (sel: (s: Record<string, unknown>) => unknown) =>
    sel({
      tree: [
        { id: "sp-1", orgId: "org-acme", name: "Core", folders: [], lists: [] },
        { id: "sp-9", orgId: "org-other", name: "Elsewhere", folders: [], lists: [] },
      ],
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
  latestVersion: null,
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

/** What the core would leave in its state. */
const told = (over: Partial<ReturnType<typeof useOrgSkillsStore.getState>>) =>
  useOrgSkillsStore.setState({ orgId: "org-acme", skills: [SAMPLE_SUMMARY], selectedSlug: "ux-review", ...over });

const EMPTY = { orgId: null, skills: [], selectedSlug: null, selectedVersion: null, detail: null };

beforeEach(() => {
  useOrgSkillsStore.setState(EMPTY);
  ask.mockImplementation(async (question: { ask: string; version?: number | null; name?: string }) => {
    if (question.ask === "loadSkills") {
      told({});
      return { slug: "ux-review", version: useOrgSkillsStore.getState().selectedVersion };
    }
    if (question.ask === "loadSkill") told({ detail: question.version === 1 ? SAMPLE_DETAIL_V1 : SAMPLE_DETAIL_V2 });
    if (question.ask === "skillSlug") return question.name!.toLowerCase().replaceAll(" ", "-");
    return null;
  });
});

const fill = (name: string) => {
  fireEvent.change(screen.getByLabelText("Name"), { target: { value: name } });
  fireEvent.change(screen.getByLabelText(/Description/i), { target: { value: "Test desc" } });
  fireEvent.change(screen.getByLabelText(/Markdown Instructions/i), { target: { value: "# Body" } });
};

describe("OrgSkills catalog", () => {
  it("lists skills, renders SKILL.md, resolved decisions, files, and version history", async () => {
    render(<OrgSkills canWrite={false} />);

    await waitFor(() => {
      expect(screen.getByText("UX Review")).toBeTruthy();
    });
    expect(screen.getByText("1 decisions")).toBeTruthy();
    expect(screen.getByText("1 files")).toBeTruthy();
    // The one the core left chosen is read without anybody pressing it.
    await waitFor(() => {
      expect(screen.getByText(/<!-- ux-review v2 sha256:abcdef1234567890 -->/)).toBeTruthy();
    });

    // Viewer cannot see create/edit/delete controls.
    expect(screen.queryByRole("button", { name: /New skill/i })).toBeNull();
    expect(screen.queryByRole("button", { name: /Disable/i })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: /Decisions & Files/i }));
    expect(screen.getByText("Keep inputs regular size")).toBeTruthy();
    expect(screen.getByText("Superseded head")).toBeTruthy();
    expect(screen.getByText("references/rubric.md")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: /Versions \(2\)/i }));
    expect(screen.getByText("Add keyboard pass")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: /Inspect/i }));
    await waitFor(() => {
      expect(ask).toHaveBeenCalledWith({ ask: "loadSkill", orgId: "org-acme", slug: "ux-review", version: 1 });
    });
  });

  // Breakages: coming back without saying so, and finding it as it was left;
  // reading again the latest when an old version was being looked at.
  it("says when somebody comes in, and reads again the version being looked at", async () => {
    render(<OrgSkills canWrite />);
    await screen.findByText(/ux-review v2/);
    expect(ask).toHaveBeenCalledWith({ ask: "loadSkills", orgId: "org-acme", entering: true });
    expect(ask).toHaveBeenCalledWith({ ask: "loadSkill", orgId: "org-acme", slug: "ux-review", version: null });
    told({ selectedVersion: 1 });
    fireEvent.click(screen.getByRole("button", { name: /refresh/i }));
    await waitFor(() =>
      expect(ask).toHaveBeenLastCalledWith({ ask: "loadSkill", orgId: "org-acme", slug: "ux-review", version: 1 }),
    );
    expect(ask).toHaveBeenCalledWith({ ask: "loadSkills", orgId: "org-acme", entering: false });
  });

  it("offers only the spaces of this organization", async () => {
    render(<OrgSkills canWrite />);
    fireEvent.click(await screen.findByRole("combobox", { name: /scope/i }));
    const offered = (await screen.findAllByRole("option")).map((option) => option.textContent);
    expect(offered).toContain("Core");
    expect(offered).not.toContain("Elsewhere");
  });

  it("shows nothing of the organization of before", () => {
    ask.mockImplementation(() => new Promise(() => {}));
    told({ orgId: "org-other", detail: SAMPLE_DETAIL_V2 });
    render(<OrgSkills canWrite />);
    expect(screen.queryByText("UX Review")).toBeNull();
    expect(screen.queryByText(/ux-review v2/)).toBeNull();
  });

  it("creates with the slug of the core, and says a broken rule as the whole message", async () => {
    render(<OrgSkills canWrite />);
    fireEvent.click(await screen.findByRole("button", { name: /New skill/i }));
    fill("DB Safe Change");
    await waitFor(() => expect((screen.getByLabelText("Slug") as HTMLInputElement).value).toBe("db-safe-change"));

    ask.mockRejectedValueOnce(Object.assign(new Error("That slug is reserved"), { code: "org:skills.errReservedSlug" }));
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(mockToastError).toHaveBeenCalledWith("That slug is reserved"));

    ask.mockRejectedValueOnce(Object.assign(new Error("taken"), { code: "slug-taken" }));
    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(mockToastError).toHaveBeenCalledWith(expect.any(String), { description: "taken" }));
    expect(mockToastSuccess).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Create" }));
    await waitFor(() => expect(mockToastSuccess).toHaveBeenCalled());
    expect(ask).toHaveBeenLastCalledWith({
      ask: "createSkill",
      orgId: "org-acme",
      input: {
        slug: "db-safe-change", name: "DB Safe Change", description: "Test desc", body: "# Body", spaceId: "",
        decisionIds: [], files: [], enabled: true, changeNote: "",
      },
    });
  });

  it("a slug that arrives late does not replace the one written by hand", async () => {
    let arrive: (slug: string) => void = () => {};
    render(<OrgSkills canWrite />);
    fireEvent.click(await screen.findByRole("button", { name: /New skill/i }));
    ask.mockImplementationOnce(() => new Promise((resolve) => (arrive = resolve)));
    fill("Made up");
    fireEvent.change(screen.getByLabelText("Slug"), { target: { value: "mine" } });
    await act(async () => arrive("made-up"));
    expect((screen.getByLabelText("Slug") as HTMLInputElement).value).toBe("mine");
  });

  it("deletes after asking, and reads the list again", async () => {
    mockConfirm.mockResolvedValue(true);
    render(<OrgSkills canWrite />);
    fireEvent.click(await screen.findByRole("button", { name: "Delete" }));
    await waitFor(() => expect(ask).toHaveBeenCalledWith({ ask: "deleteSkill", orgId: "org-acme", id: "sk-1" }));
    await waitFor(() => expect(ask.mock.calls.filter(([question]) => question.ask === "loadSkills")).toHaveLength(2));
  });

  it("shows error state with retry and empty state when catalog has no skills", async () => {
    ask.mockRejectedValueOnce(new Error("network down"));
    render(<OrgSkills canWrite />);
    await waitFor(() => {
      expect(screen.getByText("network down")).toBeTruthy();
    });

    ask.mockImplementationOnce(async () => {
      told({ skills: [], selectedSlug: null });
      return null;
    });
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    await waitFor(() => {
      expect(screen.getByText("No organization skills yet")).toBeTruthy();
    });
  });
});
