import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Questions and answers under the line",
  async run({ page, shot }) {
    const goOn = () => page.evaluate(() => dispatchEvent(new Event("demo:go-on")));
    /** The box about `place`, such as "line 14". */
    const boxAt = (place: string) => page.getByTestId("explain-box").filter({ has: page.getByTestId("explain-toggle").filter({ hasText: new RegExp(` ${place}$`) }) });
    const pick = async (line: string) => {
      await page.getByText(line).hover();
      await page.getByTestId("explain").click();
    };

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/delivery/estimate.ts").click();
    await page.getByText("2 questions · line 23").waitFor();
    await shot("Opening a PR again: a small orange box under each line that was asked about");

    await pick("if (hours === 0)");
    const earlier = boxAt("line 23");
    await earlier.getByLabel("Question").waitFor();
    await shot("Clicking ? expands the box to the questions asked before, and a field for another");
    await earlier.getByRole("button", { name: "Is this tested?" }).click();
    await earlier.getByText("45 minutes").waitFor();
    await shot("The arrow beside a question shows its stored answer, with Re-run for a fresh one");

    await pick("const isLast");
    const box = boxAt("line 14");
    const field = box.getByLabel("Question");
    await field.fill("Could this be done without the isLast variable?");
    await shot("On a line not asked about yet, ? opens a box with just the field");
    await field.press("Enter");
    await box.getByText("Asking Claude Code…").waitFor();
    await goOn();
    await box.getByText("The loop only needs").waitFor();
    await shot("The answer streams in under the line, with Cancel");
    await goOn();
    await box.getByText("Answered by Claude Code").waitFor();
    await shot("The whole answer, as Markdown");

    await field.fill("Why not show 0 h?");
    await field.press("Enter");
    await goOn();
    await box.getByText("Customers see this").waitFor();
    await goOn();
    await box.getByRole("alert").waitFor();
    await shot("If the agent fails, the question says why and offers Retry");

    await page.locator("label", { hasText: "Split" }).click();
    await box.getByRole("alert").waitFor();
    await box.getByTestId("explain-toggle").click();
    await shot("In split view, each box is under its line on its own side");
  },
};

export default demo;
