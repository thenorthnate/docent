import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Inbox to diff",
  async run({ page, shot }) {
    const row = page.getByRole("option", { name: "Count loading time in delivery estimates" });
    await row.waitFor();
    await shot("The inbox lists the PRs waiting for your review");

    await row.click();
    await page.getByTestId("pr-description").waitFor();
    await shot("Selecting a PR previews its description");

    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByRole("region", { name: "Timeline" }).waitFor();
    await page.getByTestId("file-name").first().waitFor();
    await shot("Opening it shows the overview, with the changed files in the drawer");

    await page.getByTitle("Modified: src/delivery/estimate.ts").click();
    await page.getByText("const isLast").waitFor();
    await page.getByText("Is unloading at the last stop counted anywhere?").waitFor();
    await shot("Picking a file shows its diff, with a review comment under its line");
  },
};

export default demo;
