import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Ask about a line",
  async run({ page, shot }) {
    const goOn = () => page.evaluate(() => dispatchEvent(new Event("demo:go-on")));
    const explain = page.getByTestId("explain-tab");
    const box = explain.getByLabel("Question");
    const pick = async (line: string) => {
      await page.getByText(line).hover();
      await page.getByTestId("explain").click();
      await box.waitFor();
    };
    const ask = async (question: string) => {
      await box.fill(question);
      await box.press("Enter");
      await explain.getByText("Asking Claude Code…").waitFor();
    };

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/delivery/estimate.ts").click();
    await page.getByText("const isLast").waitFor();

    await pick("const isLast");
    await shot("Clicking ? on a line of a trusted PR opens a box for a question about it");
    await ask("Could this be done without the isLast variable?");
    await shot("Enter sends the question, with the line, its hunk and the PR's text");
    await goOn();
    await explain.getByText("The loop only needs").waitFor();
    await shot("The answer shows as it streams in, with Cancel");
    await goOn();
    await explain.getByText("Answered by Claude Code").waitFor();
    await shot("The whole answer, as Markdown");

    await pick("if (hours === 0)");
    await ask("Why not show 0 h?");
    await goOn();
    await explain.getByText("Customers see this").waitFor();
    await goOn();
    await explain.getByRole("alert").waitFor();
    await shot("If the agent fails, the tab says why and offers Retry");

    await explain.getByRole("button", { name: "Retry" }).click();
    await goOn();
    await explain.getByText("Customers see this").waitFor();
    await explain.getByRole("button", { name: "Cancel" }).click();
    await explain.getByText("Cancelled").waitFor();
    await shot("Cancel stops the agent and keeps what it said");
  },
};

export default demo;
