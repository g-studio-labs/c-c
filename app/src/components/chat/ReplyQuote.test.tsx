import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";

import { ReplyQuote } from "./ReplyQuote";

afterEach(cleanup);

const quote = { id: "m1", authorName: "Ana Ruiz", body: "ya quedó", gone: false };

describe("who a quoted line is signed by", () => {
  it("says an agent wrote it, like the line itself does", () => {
    render(<ReplyQuote quote={{ ...quote, agent: { name: "builder" } }} />);
    expect(screen.getByText("builder")).toBeTruthy();
    expect(screen.queryByText("Ana Ruiz")).toBeNull();
    expect(screen.getByTestId("via-agent")).toBeTruthy();
  });

  it("names the person who typed it, without the mark", () => {
    render(<ReplyQuote quote={quote} />);
    expect(screen.getByText("Ana Ruiz")).toBeTruthy();
    expect(screen.queryByTestId("via-agent")).toBeNull();
  });
});
