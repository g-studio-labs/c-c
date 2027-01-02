import { afterEach, expect, it, vi } from "vitest";
import { cleanup, render } from "@testing-library/react";

vi.mock("@/lib/pdf", () => ({ openPdf: vi.fn(() => new Promise(() => {})), drawPage: vi.fn() }));
import Markdown from "@/components/markdown/Markdown";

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
