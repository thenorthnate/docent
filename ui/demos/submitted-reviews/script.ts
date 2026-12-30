import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Submitted reviews",
  async run({ page, shot }) {
    const waiting = page.getByTestId("open-reviews-waiting");
    const main = page.getByTestId("open-reviews-list");
    const yours = page.getByTestId("your-latest-review");
    const openReview = async () => {
      await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
      await page.getByRole("button", { name: "Open review" }).click();
      await page.getByTitle("Modified: src/delivery/estimate.ts").waitFor();
    };

    await openReview();
    await waiting.getByText("#117").waitFor();
    await main.getByText("Updated since your review").waitFor();
    await shot("Before: #117 waits on its author in the muted group, and #125's author has acted since your review");

    await page.getByTitle("Modified: src/delivery/estimate.ts").click();
    const code = page.locator(".cm-line", { hasText: "if (hours === 0)" });
    await code.scrollIntoViewIfNeeded();
    await page.waitForTimeout(400);
    const before = (await code.boundingBox())!.y;
    await page.getByTestId("submit-review").click();
    const form = page.getByTestId("submit-review-form");
    await form.getByRole("textbox", { name: "Summary" }).fill("Matches what the drivers see. Thanks!");
    await form.getByRole("radio", { name: "Approve" }).check();
    await form.getByRole("button", { name: "Submit review" }).click();
    await yours.getByText("You approved").waitFor();
    await waiting.getByText("#128").waitFor();
    await page.waitForTimeout(400);
    const after = (await code.boundingBox())!.y;
    if (Math.abs(after - before) > 1) throw new Error(`Expected the code to stay in place, but it moved from ${before} to ${after}`);
    await shot("Submitted: the header says so, #128 moves to Waiting on author, and the diff stays where it was");

    await page.getByRole("tab", { name: "Overview" }).click();
    await page.getByText("Matches what the drivers see. Thanks!").scrollIntoViewIfNeeded();
    await shot("The Timeline has the review too, without reopening the PR");

    await page.getByRole("button", { name: "Open reviews 3" }).click();
    await waiting.waitFor({ state: "detached" });
    await shot("Collapsing Open reviews hides the group too, and the count includes it");
    await page.getByRole("button", { name: "Open reviews 3" }).click();

    // Demos run at a fixed time, and a load in the same instant as the review would count as before it.
    const now = await page.evaluate(() => Date.now());
    await page.clock.setFixedTime(now + 5 * 60_000);
    await page.evaluate(() => dispatchEvent(new Event("demo:author-pushes")));
    await page.getByRole("button", { name: "Inbox" }).click();
    await page.getByRole("button", { name: "Refresh inbox" }).click();
    await openReview();
    await main.getByText("#128").waitFor();
    await shot("Its author pushed: after a refresh #128 is back in the main list, marked");

    await page.goto(new URL("/demos/index.html?demo=submitted-reviews", page.url()).href);
    await openReview();
    await yours.waitFor();
    await shot("The header still shows your review after the app starts again");
  },
};

export default demo;
