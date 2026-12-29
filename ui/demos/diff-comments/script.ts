import type { Locator } from "playwright-core";
import type { Demo } from "../record.ts";

function check(ok: boolean, what: string) {
  if (!ok) throw new Error(`Expected ${what}`);
}

const demo: Demo = {
  title: "Comments written and shown in the diff",
  async run({ page, shot }) {
    const viewer = page.getByTestId("diff-viewer");
    const box = page.getByTestId("comment-box");
    const drafts = viewer.getByTestId("draft");
    const entry = (text: string) => page.getByTestId("review-entry").filter({ hasText: text }).getByRole("button").first();
    const number = (line: number) => viewer.locator(".cm-lineNumbers .cm-gutterElement", { hasText: new RegExp(`^${line}$`) }).last();
    const settle = () => page.waitForTimeout(400);
    const topOf = async (at: Locator) => Math.round((await at.boundingBox())!.y);
    /** Clicks without Playwright scrolling to the button first. */
    const press = (button: Locator) => button.dispatchEvent("click");
    /** Does `act`, which mustn't move the line at `at` on the screen. */
    const still = async (what: string, at: Locator, act: () => Promise<unknown>) => {
      const before = await topOf(at);
      await act();
      await settle();
      const after = await topOf(at);
      check(Math.abs(after - before) <= 1, `${what} to keep the diff in place, but it moved from ${before} to ${after}`);
    };
    /** That `card` is inside the part of the diff on screen. */
    const fits = async (what: string, card: Locator) => {
      const [inner, outer] = [(await card.boundingBox())!, (await viewer.boundingBox())!];
      check(inner.x >= outer.x && inner.x + inner.width <= outer.x + outer.width, `${what} to fit the visible width`);
    };

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/labels/print.ts").click();
    await drafts.first().waitFor();
    await settle();
    check((await drafts.count()) === 2, "the comment in the fold to be hidden, and the stale one only in the panel");
    await fits("a comment", drafts.last());
    await shot("Pending comments under their lines; the one on a deleted line is under its deleted chunk. The panel lists them all");

    const code = viewer.locator(".cm-line", { hasText: "const LOGO_WIDTH" });
    await page.mouse.move(550, 500);
    await page.mouse.wheel(0, 250);
    await settle();
    await page.getByRole("button", { name: "Hide review panel" }).click();
    await number(11).click();
    await settle();
    const opened = (await box.boundingBox())!;
    check(opened.y + opened.height <= 800, "a box opened at the bottom of the screen to be scrolled into view");
    await box.getByRole("button", { name: "Cancel" }).click();
    await settle();
    await still("opening the box", code, () => number(11).click());
    await fits("the box", box);
    await box.getByLabel("Comment", { exact: true }).pressSequentially("Wider than the printer's margin?");
    await viewer.locator(".cm-scroller").evaluate((el) => (el.scrollLeft = 300));
    await settle();
    await fits("the box, scrolled sideways,", box);
    await viewer.locator(".cm-scroller").evaluate((el) => (el.scrollLeft = 0));
    await shot("Clicking a line number opens the box under it, and the panel stays hidden");

    await still("a failed save", code, () => press(box.getByRole("button", { name: "Add to review" })));
    await box.getByRole("alert").waitFor();
    await shot("A failed save says so in the box and keeps the text");
    await still("saving", code, () => press(box.getByRole("button", { name: "Add to review" })));
    await drafts.filter({ hasText: "printer's margin" }).waitFor();
    await shot("Once saved, the comment takes the box's place");
    // The one above it, so what follows would move up.
    await still("deleting", code, () => press(drafts.filter({ hasText: "rounded down" }).getByRole("button", { name: "Delete" })));
    await page.getByRole("button", { name: "Show review panel" }).click();

    await entry("Does this shelf").click();
    await settle();
    const hidden = drafts.filter({ hasText: "Does this shelf" });
    await hidden.waitFor();
    check((await topOf(hidden)) > 100 && (await topOf(hidden)) < 700, "the comment to be on screen");
    await shot("Clicking an entry in Your review opens the fold its comment is in and goes to it");

    await number(40).click();
    await box.getByText("Comment on the whole file instead?").waitFor();
    await settle();
    await shot("A line GitHub won't take offers a comment on the file");
    await box.getByRole("button", { name: "Comment on file" }).click();
    await settle();
    check((await topOf(box)) > 50, "the box at the top of the file to be scrolled to");
    await box.getByLabel("Comment", { exact: true }).fill("Could the printers move to their own file?");
    await page.getByText("Split", { exact: true }).click();
    await settle();
    await shot("The box at the top of the file. Changing to split view keeps its text");
    await box.getByRole("button", { name: "Add to review" }).click();
    await drafts.filter({ hasText: "their own file" }).waitFor();

    await viewer.locator(".cm-merge-a .cm-lineNumbers .cm-gutterElement", { hasText: /^17$/ }).click();
    await settle();
    await fits("the box in split view", box);
    await shot("In split view, a comment on an old line is under that line on its own side");
    await box.getByRole("button", { name: "Cancel" }).click();

    await page.getByRole("button", { name: "Comment on file: assets/label-logo.png" }).click();
    await box.getByLabel("Comment", { exact: true }).fill("Is this the **2026** logo?");
    await box.getByRole("button", { name: "Add to review" }).click();
    await drafts.filter({ hasText: "2026" }).waitFor();
    await page.getByTestId("review-entry").filter({ hasText: "Say which unit" }).getByRole("button", { name: "Edit" }).click();
    await shot("A file with no text diff takes comments too. Stale comments are edited in the panel");
  },
};

export default demo;
