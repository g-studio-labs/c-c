import { afterEach, expect, it } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";

import OrgSwitcher from "@/components/OrgSwitcher";
import { SidebarProvider } from "@/components/ui/sidebar";
import { useOrgsStore } from "@/store/orgs.store";
import { useTasksStore } from "@/store/tasks.store";

afterEach(cleanup);

// Breakage: the spaces of the organization of before counted as of the new one
// while its own do not load.
it("counts only the spaces of the organization being looked at", () => {
  useOrgsStore.setState({
    orgs: ["o1", "o2"].map((id) => ({ id, name: id, slug: id, role: "admin", memberCount: 0 })), currentOrgId: "o1",
  } as never);
  useTasksStore.setState({ tree: ["a", "b"].map((id) => ({ id, orgId: "o1", name: id, folders: [], lists: [] })) } as never);
  render(<SidebarProvider><OrgSwitcher /></SidebarProvider>);
  expect(screen.getByText(/2 spaces/)).toBeTruthy();
  act(() => useOrgsStore.setState({ currentOrgId: "o2" }));
  expect(screen.queryByText(/space/)).toBeNull();
});
