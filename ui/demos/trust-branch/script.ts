import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Trust one branch or fork PR",
  async run({ page, shot }) {
    const list = page.getByTestId("open-reviews");
    const entry = (title: string) => list.getByRole("listitem").filter({ hasText: title }).getByRole("link");
    const card = page.getByTestId("trust-card");
    const dialog = page.getByRole("dialog");
    const button = (name: string) => page.getByRole("button", { name, exact: true });

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByText("Worktree ready at").waitFor();
    await card.getByRole("button", { name: "Trust…" }).click();
    await dialog.waitFor();
    await shot("A PR from the repo itself: trust the repo, or only this branch at the commit shown");

    await button("Trust this branch only").click();
    await card.waitFor({ state: "detached" });
    await shot("With the branch trusted, the trust card is gone");

    await entry("Add a Welsh translation of the labels").click();
    await card.getByText("It comes from a fork").waitFor();
    await shot("A fork PR: the card says trusting the repo doesn't cover it, and offers only this PR");

    await card.getByRole("button", { name: "Trust this PR…" }).click();
    await dialog.waitFor();
    await shot("The fork PR's dialog has one choice, and names the commit");
    await button("Cancel").click();

    await page.evaluate(() => dispatchEvent(new Event("demo:push")));
    await entry("Count loading time in delivery estimates").click();
    await card.getByText("New commits reset your trust in this branch").waitFor();
    await shot("After a push to the trusted branch, the card says new commits reset the trust");
  },
};

export default demo;
