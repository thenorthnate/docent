import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Remove a worktree from its review",
  async run({ page, shot }) {
    const line = page.getByTestId("worktree");
    const tell = (event: string) => page.evaluate((name) => dispatchEvent(new Event(name)), `demo:${event}`);

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await line.getByText("Last opened 3d ago").waitFor();
    await page.getByTestId("file-name").first().waitFor();
    await shot("The worktree line says when the PR was last opened. The changed files don't wait for the disk use, still being measured");

    await tell("measured");
    await line.getByText("1.2 GB").waitFor();
    await shot("The disk use appears once it's measured");

    await tell("agent-starts");
    await line.getByRole("button", { name: "Remove" }).click();
    await line.getByRole("alert").waitFor();
    await shot("Remove is refused while an agent is running in the worktree, and says why");

    await tell("agent-ends");
    await line.getByRole("button", { name: "Remove" }).click();
    await page.getByText("Open a pull request from the Inbox to review it.").waitFor();
    await page.getByTestId("review-number").nth(1).waitFor();
    await page.getByTestId("review-number").nth(2).waitFor({ state: "detached" });
    await shot("Once the agent is done, Remove goes to the empty Review page, and the PR is gone from Open reviews");
  },
};

export default demo;
