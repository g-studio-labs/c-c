import { afterEach, describe, expect, it } from "vitest";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { ConfirmProvider, useConfirm } from "./ConfirmDialog";

function Ask({ focusCancel }: { focusCancel?: boolean }) {
  const confirm = useConfirm();
  return <button onClick={() => void confirm({ title: "t", confirmText: "do it", cancelText: "keep", focusCancel })}>ask</button>;
}

afterEach(cleanup);

describe("where a confirmation opens", () => {
  it.each([
    [true, "keep"],
    [undefined, "do it"],
  ])("focusCancel %s focuses «%s»", async (focusCancel, name) => {
    render(
      <ConfirmProvider>
        <Ask focusCancel={focusCancel} />
      </ConfirmProvider>,
    );
    fireEvent.click(screen.getByRole("button", { name: "ask" }));
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole("button", { name })));
  });
});
