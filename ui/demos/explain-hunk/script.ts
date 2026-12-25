import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Explain a hunk",
  async run({ page, shot }) {
    const goOn = () => page.evaluate(() => dispatchEvent(new Event("demo:go-on")));
    const explain = page.getByTestId("explain-tab");
    const ask = async (line: string) => {
      await page.getByText(line).hover();
      await page.getByTestId("explain").click();
      await explain.getByText("Asking Claude Code…").waitFor();
    };

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByTitle("Modified: src/delivery/estimate.ts").click();
    await page.getByText("const isLast").waitFor();

    await ask("const isLast");
    await shot("Clicking ? on a hunk of a trusted PR asks the agent");
    await goOn();
    await explain.getByText("What it does.").waitFor();
    await shot("The answer shows as it streams in, with Cancel");
    await goOn();
    await explain.getByText("Explained by Claude Code").waitFor();
    await shot("The whole answer, as Markdown");

    await ask("if (hours === 0)");
    await goOn();
    await explain.getByText("What it does.").waitFor();
    await goOn();
    await explain.getByRole("alert").waitFor();
    await shot("If the agent fails, the tab says why and offers Retry");

    await explain.getByRole("button", { name: "Retry" }).click();
    await goOn();
    await explain.getByText("What it does.").waitFor();
    await explain.getByRole("button", { name: "Cancel" }).click();
    await explain.getByText("Cancelled").waitFor();
    await shot("Cancel stops the agent and keeps what it said");
  },
};

export default demo;
