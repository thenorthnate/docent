import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "PR summary on the Overview tab",
  async run({ page, shot }) {
    const goOn = () => page.evaluate(() => dispatchEvent(new Event("demo:go-on")));
    const summary = page.getByRole("region", { name: "Summary" });
    const openReview = async (title: string) => {
      await page.getByRole("option", { name: title }).click();
      await page.getByRole("button", { name: "Open review" }).click();
    };

    await openReview("Count loading time in delivery estimates");
    await summary.getByRole("button", { name: "Trust repo…" }).waitFor();
    await shot("On an untrusted PR, the trust card is where the summary would be");

    await summary.getByRole("button", { name: "Trust repo…" }).click();
    await page.getByRole("button", { name: "Trust repo and all future branches" }).click();
    await summary.getByText("Asking your agent…").waitFor();
    await goOn();
    await summary.getByText("15 minutes short").waitFor();
    await shot("Once it's trusted, the summary starts by itself and streams in, with Cancel");
    await goOn();
    await summary.getByText("Written by your agent").waitFor();
    await shot("The finished summary, above the description");

    await summary.getByRole("button", { name: "Re-run" }).click();
    await summary.getByText("Asking your agent…").waitFor();
    await goOn();
    await summary.getByRole("alert").waitFor();
    await shot("If a re-run fails, the old summary stays and it says why");

    await page.getByRole("link", { name: "Inbox" }).first().click();
    await openReview("Drop the old label printer driver");
    await summary.getByText("2,310 lines").waitFor();
    await shot("A PR over the size limit says so, and waits for the button");

    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByText("Agent profiles").first().click();
    const box = page.getByRole("checkbox", { name: "Summarize a PR when I open it" });
    await box.uncheck();
    await shot("Settings → Agent profiles has the switch for automatic summaries");
  },
};

export default demo;
