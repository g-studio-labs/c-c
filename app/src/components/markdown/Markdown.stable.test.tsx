import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, waitFor } from "@testing-library/react";

const { openPdf, drawPage, post } = vi.hoisted(() => ({ openPdf: vi.fn(), drawPage: vi.fn(async () => {}), post: vi.fn() }));
vi.mock("@/lib/pdf", () => ({ openPdf, drawPage }));
vi.mock("@/lib/api", () => ({ api: { post }, apiUrl: (path: string) => `https://cac.example${path}` }));
import Markdown from "@/components/markdown/Markdown";
import { urlTicket } from "@/lib/url-ticket";
import { useAuthStore } from "@/store/auth.store";
import { useConnectionStore } from "@/store/connection.store";

/** A ticket with so little left that the next time it is asked for, another comes. */
async function newTicket(ticket: string) {
  post.mockResolvedValueOnce({ success: true, data: { ticket, expiresAt: new Date(Date.now() + 60_000).toISOString() } });
  await act(async () => void (await urlTicket("media")));
}

beforeEach(() => {
  openPdf.mockReset().mockImplementation(() => new Promise(() => {}));
  drawPage.mockClear();
});
afterEach(cleanup);

// With components made in each render, React put the whole text up again every
// time: a PDF card lost its page and asked for the file once more.
it("a text drawn again keeps what it had on the page", () => {
  const text = "# Title\n\n[invented.pdf](/api/v1/dm/c/attachments/a/raw)\n\n![x](/api/v1/dm/c/attachments/b/raw)\n\n| a |\n|---|\n| b |";
  const { container, rerender } = render(<Markdown onInternalLink={() => false}>{text}</Markdown>);
  const pieces = () => ["h1", "canvas", "img", "th", "td"].map((tag) => container.querySelector(tag));
  const before = pieces();
  expect(before.every(Boolean)).toBe(true);
  rerender(<Markdown onInternalLink={() => false}>{text}</Markdown>);
  pieces().forEach((piece, i) => expect(piece).toBe(before[i]));
});

it("another PDF in the same place gets a card of its own", () => {
  const { container, rerender } = render(<Markdown>{"[one.pdf](/api/v1/dm/c/attachments/a/raw)"}</Markdown>);
  const before = container.querySelector("canvas");
  rerender(<Markdown>{"[one.pdf](/api/v1/dm/c/attachments/b/raw)"}</Markdown>);
  expect(container.querySelector("canvas")).not.toBe(before);
});

const IMAGE = "![x](/api/v1/dm/c/attachments/b/raw)";
const image = (container: HTMLElement) => container.querySelector("img");

it("an image that failed is asked for again with the next ticket, and one that did not is left alone", async () => {
  await newTicket("old");
  const { container } = render(<Markdown>{`${IMAGE}\n\n![y](/api/v1/dm/c/attachments/fine/raw)`}</Markdown>);
  const fine = container.querySelectorAll("img")[1];
  fireEvent.error(image(container)!);
  expect(container.querySelectorAll("img")).toHaveLength(1);
  await newTicket("new");
  expect(image(container)!.src).toBe("https://cac.example/api/v1/dm/c/attachments/b/raw?token=new");
  expect(container.querySelectorAll("img")[1]).toBe(fine);
  expect(fine.src).toMatch(/token=old$/);
});

it("an image that fails with a ticket already replaced does not wait for another", async () => {
  await newTicket("old");
  const { container } = render(<Markdown>{IMAGE}</Markdown>);
  await newTicket("new");
  fireEvent.error(image(container)!);
  expect(image(container)!.src).toMatch(/token=new$/);
});

it("an image that failed without network is asked for when it comes back, and not before", async () => {
  const { container, rerender } = render(<Markdown>{IMAGE}</Markdown>);
  fireEvent.error(image(container)!);
  rerender(<Markdown>{IMAGE}</Markdown>);
  expect(image(container)).toBeNull();
  act(() => void window.dispatchEvent(new Event("online")));
  expect(image(container)).toBeTruthy();
});

it("another image in the place of one that failed has its own try", () => {
  const { container, rerender } = render(<Markdown>{IMAGE}</Markdown>);
  fireEvent.error(image(container)!);
  rerender(<Markdown>{"![x](/api/v1/dm/c/attachments/other/raw)"}</Markdown>);
  expect(image(container)).toBeTruthy();
});

it("the page of a PDF that failed is asked for again with the next ticket", async () => {
  await newTicket("old");
  openPdf.mockRejectedValueOnce(new Error("401"));
  const { container } = render(<Markdown>{"[invented.pdf](/api/v1/dm/c/attachments/a/raw)"}</Markdown>);
  await act(async () => {});
  expect(openPdf).toHaveBeenCalledTimes(1);
  openPdf.mockResolvedValue({ promise: Promise.resolve({}), destroy: async () => {} });
  await newTicket("new");
  await waitFor(() => expect(drawPage).toHaveBeenCalledTimes(1));
  expect(openPdf).toHaveBeenCalledTimes(2);
  expect(container.querySelector("canvas")!.parentElement!.className).not.toBe("hidden");
});

// In the desktop app there is no ticket: Rust sends the access token it has, expired or not.
it("an image and a PDF that failed with an expired session are asked for again when it is renewed", async () => {
  useAuthStore.setState({ accessToken: "expired" });
  openPdf.mockRejectedValueOnce(new Error("401"));
  const { container } = render(<Markdown>{`${IMAGE}\n\n[invented.pdf](/api/v1/dm/c/attachments/a/raw)`}</Markdown>);
  await act(async () => void fireEvent.error(image(container)!));
  expect(image(container)).toBeNull();
  expect(openPdf).toHaveBeenCalledTimes(1);
  await act(async () => useAuthStore.setState({ accessToken: "renewed" }));
  expect(image(container)).toBeTruthy();
  expect(openPdf).toHaveBeenCalledTimes(2);
});

it("an image that failed with the server down is asked for when it answers again", () => {
  const { container } = render(<Markdown>{IMAGE}</Markdown>);
  act(() => useConnectionStore.getState().markFail("down"));
  fireEvent.error(image(container)!);
  act(() => useConnectionStore.getState().markFail("down"));
  expect(image(container)).toBeNull();
  act(() => useConnectionStore.getState().markOk());
  expect(image(container)).toBeTruthy();
  // Gone for good: an answer like any other does not ask for it again.
  fireEvent.error(image(container)!);
  act(() => useConnectionStore.getState().markOk());
  expect(image(container)).toBeNull();
});
