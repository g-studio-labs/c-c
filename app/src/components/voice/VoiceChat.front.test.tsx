import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { StrictMode } from "react";
import { act, cleanup, render } from "@testing-library/react";

/**
 * The thread of the channel inside a call. Breakages it catches: leaving the
 * meeting, or going to the other tab, with the channel still in front for the
 * core (its messages would be read as they arrive and never announced);
 * letting go of the one the channel's own screen opened; closing and opening
 * without end.
 */
vi.mock("@/lib/core/comms", () => import("@/test-comms"));

const { doneOf, forget } = await import("@/test-comms");
const { default: VoiceChat } = await import("./VoiceChat");
const { useChatStore } = await import("@/store/chat.store");

const looked = () => doneOf("look").map(({ at }) => (at.on === "conversation" ? at.conversation : at.on));
const last = () => looked().slice(-1)[0];
const settle = () => act(async () => {});
const a = { kind: "channel", spaceId: "a" };
const b = { kind: "channel", spaceId: "b" };

beforeEach(() => {
  forget();
  useChatStore.setState({ spaceId: null, messages: [] });
  Element.prototype.scrollIntoView = vi.fn();
});
afterEach(cleanup);

it("lets go of the channel it opened", async () => {
  const { rerender, unmount } = render(<VoiceChat spaceId="a" spaceName="a" />);
  await settle();
  expect(looked()).toEqual([a]);
  rerender(<VoiceChat spaceId="b" spaceName="b" />);
  await settle();
  expect(last()).toEqual(b);
  unmount();
  await settle();
  expect(last()).toBe("elsewhere");
  expect(useChatStore.getState().spaceId).toBeNull();
  expect(looked().length).toBeLessThan(6);
});

it("leaves the one that was open already to whoever opened it", async () => {
  await useChatStore.getState().open("a");
  const { unmount } = render(<VoiceChat spaceId="a" spaceName="a" />);
  unmount();
  await settle();
  expect(looked()).toEqual([a]);
});

it("does not close what was opened after it", async () => {
  const { unmount } = render(<StrictMode><VoiceChat spaceId="a" spaceName="a" /></StrictMode>);
  await settle();
  expect(last()).toEqual(a);
  useChatStore.setState({ spaceId: "b" });
  unmount();
  await settle();
  expect(last()).not.toBe("elsewhere");
});

it("leaves to the channel's own screen the one it opened again", async () => {
  await useChatStore.getState().open("a");
  const { unmount } = render(<VoiceChat spaceId="a" spaceName="a" />);
  act(() => useChatStore.getState().close());
  await settle();
  expect(last()).toEqual(a);
  await act(() => useChatStore.getState().open("a"));
  unmount();
  await settle();
  expect(last()).toEqual(a);
  expect(useChatStore.getState().spaceId).toBe("a");
});
