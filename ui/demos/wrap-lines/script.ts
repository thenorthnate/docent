import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Wrap long lines",
  async run({ page, shot }) {
    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/labels/print.ts").click();
    await page.getByText("Should the size come first?").waitFor();
    await page.getByTestId("move-toggle").first().click();
    const wrap = page.getByLabel("Wrap lines");
    await shot("Off by default: long lines run off the side");

    await wrap.check();
    await page.locator(".cm-lineWrapping").waitFor();
    await shot("Wrap lines on, in unified view: deleted lines and the string with no spaces wrap too");

    await page.getByText("Split", { exact: true }).click();
    await page.locator(".cm-merge-b.cm-editor").waitFor();
    await page.locator(".cm-merge-b .cm-line", { hasText: "const name" }).hover();
    await shot("In split view, matching lines stay level when one side wraps");

    // CodeMirror only draws what's near the screen.
    await page.mouse.wheel(0, 5000);
    await page.getByTestId("move-diff").hover();
    await shot("The small diff on a block that moved with changes wraps too");
  },
};

export default demo;
