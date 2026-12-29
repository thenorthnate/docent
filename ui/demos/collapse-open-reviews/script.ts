import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Collapse Open reviews",
  async run({ page, shot }) {
    const section = page.getByTestId("open-reviews");
    const toggle = (expanded: boolean) => section.getByRole("button", { name: "Open reviews 6", expanded });
    const openReview = async () => {
      await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
      await page.getByRole("button", { name: "Open review" }).click();
      await page.getByTitle("Modified: src/delivery/estimate.ts").waitFor();
    };

    await openReview();
    await toggle(true).waitFor();
    await shot("Expanded by default: the heading has a chevron and the number of open reviews");

    await toggle(true).click();
    await toggle(false).waitFor();
    await section.getByRole("listitem").first().waitFor({ state: "detached" });
    await shot("Collapsed with a click: the count stays, and the changed files move up");

    await toggle(false).press("Enter");
    await toggle(true).press("Space");
    await toggle(false).waitFor();
    await shot("Enter expanded it and Space collapsed it again: the heading keeps the keyboard focus");

    await page.goto(new URL("/demos/index.html?demo=collapse-open-reviews", page.url()).href);
    await openReview();
    await toggle(false).waitFor();
    await shot("Still collapsed after the app starts again");

    await page.evaluate(() => dispatchEvent(new Event("demo:fail-list")));
    await page.getByRole("button", { name: "Inbox" }).click();
    await page.getByRole("button", { name: "Review", exact: true }).click();
    await section.getByRole("alert").waitFor();
    await shot("An error loading the list shows while collapsed");
  },
};

export default demo;
