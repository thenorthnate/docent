import type { Locator } from "playwright-core";
import type { Demo } from "../record.ts";

/** How far the area that scrolls `inside` is scrolled. */
const placeOf = (inside: Locator) => inside.evaluate((el) => Math.round(el.closest(".overflow-y-auto")!.scrollTop));

function check(ok: boolean, what: string) {
  if (!ok) throw new Error(`Expected ${what}`);
}

const demo: Demo = {
  title: "The review panel scrolls apart from the diff",
  async run({ page, shot }) {
    const viewer = page.getByTestId("diff-viewer");
    const findings = page.getByTestId("findings-tab");
    /** Turns the wheel over `area`, and waits for the scrolling to stop. */
    const wheel = async (area: "diff" | "panel", by: number) => {
      await page.mouse.move(area === "diff" ? 550 : 1000, 500);
      await page.mouse.wheel(0, by);
      await page.waitForTimeout(300);
    };
    const places = async () => ({ diff: await placeOf(viewer), findings: await placeOf(findings) });

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/delivery/zones.ts").click();
    await page.getByText("minutesInHarbour").first().waitFor();
    await findings.getByTestId("review-entry").first().waitFor();

    await wheel("diff", 700);
    const read = await places();
    check(read.diff > 0 && read.findings === 0, "only the diff to scroll");
    await shot("The diff scrolled down: the panel stays at its top");

    await wheel("panel", 5000);
    await wheel("panel", 5000);
    const end = await places();
    check(end.diff === read.diff && end.findings > 0, "the diff to stay put past the panel's end");
    await shot("The panel scrolled to its end and beyond: the diff hasn't moved, and the tabs are still there");

    // By where the first line on screen is, as the wider diff's toolbar can take fewer rows above it.
    const lineAt = async () => (await viewer.getByText("minutesInStation").boundingBox())!.y;
    const line = await lineAt();
    /** Comments wrap again a few frames after the diff's width changes. */
    const lineStays = async () => {
      await page.waitForTimeout(300);
      return Math.abs((await lineAt()) - line) <= 1;
    };
    await page.getByRole("button", { name: "Hide review panel" }).click();
    check(await lineStays(), "the diff to keep its place without the panel");
    await shot("Hiding the panel keeps the place in the diff");
    await page.getByRole("button", { name: "Show review panel" }).click();
    const stayed = await lineStays();
    const back = await places();
    check(stayed && back.findings === end.findings, "both to keep their places when the panel is back");

    // The changed line of a zone is the third after its function's first.
    const castle = (await viewer.locator(".cm-line", { hasText: "minutesInCastle" }).boundingBox())!;
    await page.mouse.move(castle.x + 200, castle.y + castle.height * 3.5);
    await page.getByTestId("explain").click();
    await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
    await page.getByRole("dialog").waitFor({ state: "hidden" });
    await page.getByTestId("explain-box").waitFor();
    check((await placeOf(findings)) === end.findings && (await lineStays()), "the diff and the panel to stay put");
    await shot("Clicking ? on a line opens a box under it, and neither the diff nor the panel moves");

    const number = viewer.locator(".cm-lineNumbers .cm-gutterElement", { hasText: /^40$/ });
    await number.click();
    const box = page.getByTestId("comment-box");
    await box.waitFor();
    check((await placeOf(findings)) === end.findings, "the panel to stay put");
    await shot("Starting a comment opens its box under the line, and the panel doesn't move");

    const before = await places();
    await wheel("diff", -10000);
    check((await placeOf(findings)) === before.findings, "the panel to stay put past the diff's top");
    await viewer.getByTestId("move-jump").first().click();
    await page.waitForTimeout(500);
    const jumped = await places();
    check(jumped.diff > 500 && jumped.findings === before.findings, "a jump to scroll only the diff");
    await shot("Jumping to the other end of a moved block scrolls only the diff");

    await page.getByTestId("explain").focus();
    for (let i = 0; i < 20; i++) await page.keyboard.press("ArrowUp");
    await page.waitForTimeout(300);
    check((await placeOf(viewer)) < jumped.diff, "the arrow keys to move between hunks");
  },
};

export default demo;
