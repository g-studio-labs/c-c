import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, render } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";

/**
 * The direct in front, for whoever leaves before it opens. Breakages it
 * catches: one that opens with its screen gone, left in front for the core
 * (read as it arrives and never announced); not showing it on coming back;
 * one opened by its address with the server down that is never painted.
 */
vi.mock("@/lib/core/comms", () => import("@/test-comms"));
vi.mock("@/components/comms/CommsList", () => ({ default: () => null }));
vi.mock("@/components/DMThread", () => ({ default: () => <p>thread</p> }));

const { doneOf, forget, replies, sayComms } = await import("@/test-comms");
await import("@/store/comms-mirror");
const { default: DirectMessages } = await import("./DirectMessages");
const { useDMStore } = await import("@/store/dm.store");
const { useOrgsStore } = await import("@/store/orgs.store");

const inFront = () => doneOf("look").slice(-1)[0]?.at.on;
const settle = () => act(async () => {});
const at = (url: string) => render(<MemoryRouter initialEntries={[url]}><DirectMessages /></MemoryRouter>);
const d1 = { conversationId: "d1", orgId: "o1" };

beforeEach(() => {
  forget();
  useOrgsStore.setState({ currentOrgId: "o1", orgs: [{ id: "o1" }] } as never);
  useDMStore.setState({ conversationId: null, conversationOrgId: null, messages: [], conversations: [] });
});
afterEach(cleanup);

it.each(["/dm?u=bea", "/dm?c=d1"])("whoever leaves before %s opens has nothing in front", async (url) => {
  let answer = (_: unknown) => {};
  const late = new Promise((resolve) => (answer = resolve));
  replies.openDirect = () => late;
  replies.reloadDirects = () => late.then(() => useDMStore.setState({ conversations: [d1] as never }));
  const { unmount } = at(url);
  await settle();
  unmount();
  await settle();
  answer("d1");
  await settle();
  expect(inFront()).toBe("elsewhere");
});

it("coming back to it puts it in front", async () => {
  let answer = (_: unknown) => {};
  replies.openDirect = () => new Promise((resolve) => (answer = resolve));
  const { unmount } = at("/dm?u=bea");
  await settle();
  unmount();
  answer("d1");
  await settle();
  const { findByText } = at("/dm");
  await findByText("thread");
  await settle();
  expect(inFront()).toBe("conversation");
});

it("one opened before there was a list is painted when the list arrives", async () => {
  const { findByText, queryByText } = at("/dm?c=d1");
  await settle();
  expect(queryByText("thread")).toBeNull();
  act(() => sayComms("lists", { unread: null, latest: null, following: null, conversations: [d1] } as never));
  await findByText("thread");
});
