import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Comment now",
  async run({ page, shot }) {
    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/delivery/estimate.ts").click();
    await page.getByText("const isLast").waitFor();
    await page.getByText("Is unloading at the last stop counted anywhere?").waitFor();

    const line = (n: number) => page.locator(".cm-lineNumbers .cm-gutterElement", { hasText: new RegExp(`^${n}$`) });
    const box = page.getByTestId("comment-box");
    const commentNow = box.getByRole("button", { name: "Comment now" });

    // A reply half written elsewhere, which posting a comment must keep.
    await page.getByRole("textbox", { name: "Reply" }).fill("I think the depot counts it");
    const reply = page.getByRole("textbox", { name: "Reply" }).first();
    /** Does `act`, which mustn't move the code on the screen. */
    const still = async (act: () => Promise<unknown>) => {
      const code = page.locator(".cm-line", { hasText: "const isLast" });
      await page.waitForTimeout(400);
      const before = (await code.boundingBox())!.y;
      await act();
      await page.waitForTimeout(400);
      const after = (await code.boundingBox())!.y;
      if (Math.abs(after - before) > 1) throw new Error(`Expected the code to stay in place, but it moved from ${before} to ${after}`);
    };
    await line(14).click();
    await line(15).click({ modifiers: ["Shift"] });
    await box.getByRole("textbox", { name: "Comment" }).fill("Could `isLast` move into the **loop condition**?");
    await commentNow.scrollIntoViewIfNeeded();
    await shot("The box under the lines offers Comment now beside Add to review");

    await commentNow.click();
    await box.getByRole("alert").waitFor();
    await commentNow.scrollIntoViewIfNeeded();
    await shot("If it can't be posted, the box says why and keeps the text");

    await still(async () => {
      // Without Playwright scrolling to the button first.
      await commentNow.dispatchEvent("click");
      await box.waitFor({ state: "detached" });
      await page.getByText("Could isLast move into the loop condition?").waitFor();
    });
    if ((await reply.inputValue()) !== "I think the depot counts it") throw new Error("Expected the half-written reply to be kept");
    await shot("Posted: the thread takes the box's place, and the pending comment and the half-written reply are still there");

    await page.getByRole("button", { name: "Comment on file: src/delivery/estimate.ts", exact: true }).click();
    await box.getByRole("textbox", { name: "Comment" }).fill("Nice and small, thanks.");
    await commentNow.click();
    await page.getByTestId("file-threads").getByText("Nice and small, thanks.").waitFor();
    await shot("A file comment posted now shows at the top of its file");
  },
};

export default demo;
