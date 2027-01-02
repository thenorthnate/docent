import type { Demo } from "../record.ts";

const demo: Demo = {
  title: "Agent activity drawer",
  async run({ page, shot }) {
    const stage = (name: string) => page.evaluate((detail) => dispatchEvent(new CustomEvent("demo:stage", { detail })), name);
    const drawer = page.getByRole("region", { name: "Agent activity" });
    const runs = drawer.getByRole("list", { name: "Agent runs" }).getByRole("button");

    await page.getByRole("option", { name: "Count loading time in delivery estimates" }).click();
    await page.getByRole("button", { name: "Open review" }).click();
    await page.getByText("Delivery estimates now include loading time.").waitFor();
    await shot("The bar at the bottom of the review page");

    await drawer.getByRole("button", { name: "Agent activity" }).click();
    await drawer.getByText("No agent has run").waitFor();
    await shot("Open, before any agent has run");

    await stage("running");
    await drawer.getByText("Each stop needs time to unload,").waitFor();
    await shot("A run in progress appears by itself and its transcript grows");

    await stage("finished");
    await drawer.getByText("about 15 minutes").waitFor();
    await drawer.getByText("Prompt").click();
    await shot("The same run once it finished, with its prompt expanded");

    await runs.nth(1).click();
    await drawer.getByText("id_ed25519").waitFor();
    await shot("Refused requests stand out, in the list and the transcript");
    await drawer.getByRole("list", { name: "Transcript" }).getByText("Finished").scrollIntoViewIfNeeded();
    await shot("The agent's Markdown and HTML show as plain text");

    await runs.nth(2).click();
    await drawer.getByText("credit balance").waitFor();
    await shot("A failed run says why");

    await runs.nth(3).click();
    await drawer.getByText("Delivery estimates now", { exact: true }).waitFor();
    await shot("A run cut off by a crash keeps what came before it");
  },
};

export default demo;
