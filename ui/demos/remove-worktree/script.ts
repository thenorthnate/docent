import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Remove a worktree from Open reviews",
  async run({ page, shot }) {
    const line = page.getByTestId("worktree");
    const list = page.getByTestId("open-reviews");
    const entry = (title: string) => list.getByRole("listitem").filter({ hasText: title });
    const inView = entry("Count loading time in delivery estimates");
    const unwatched = entry("Send one message per delivery, not per parcel");
    const menu = (pr: string) => list.getByRole("button", { name: `Actions for parcel-demo/${pr}` });
    const removeItem = page.getByRole("menuitem", { name: "Remove worktree" });
    const tell = (event: string) => page.evaluate((name) => dispatchEvent(new Event(name)), `demo:${event}`);

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await line.getByText("Last opened 3d ago").waitFor();
    await page.getByTestId("file-name").first().waitFor();
    await shot("The worktree line says when the PR was last opened. The changed files don't wait for the disk use, still being measured");

    await tell("measured");
    await line.getByText("1.2 GB").waitFor();
    await entry("Print the depot code on every label").hover();
    await shot("The disk use appears once it's measured. Pointing at an entry in Open reviews shows its menu button");

    await menu("dispatch#128").click();
    await removeItem.hover();
    await shot("The menu holds Remove worktree, so removing takes two clicks");

    await tell("agent-starts");
    await removeItem.click();
    await inView.getByRole("alert").waitFor();
    await shot("Removing is refused while an agent is running in the worktree, and the entry says why");

    await tell("agent-ends");
    await unwatched.getByRole("link").click();
    await line.getByRole("alert").waitFor();
    await unwatched.hover();
    await shot("A PR whose repo is no longer watched can't be opened, but its entry still has the menu");

    await menu("tracking#77").click();
    await removeItem.click();
    await page.getByText("Open a pull request from the Inbox to review it.").waitFor();
    await unwatched.waitFor({ state: "detached" });
    await page.mouse.move(700, 500);
    await shot("Removing the PR in view goes to the empty Review page, and it's gone from Open reviews");
  },
};

export default demo;
