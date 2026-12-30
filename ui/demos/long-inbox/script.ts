import type { Locator } from "playwright-core";
import type { Demo } from "../record.ts";

function check(ok: boolean, what: string) {
  if (!ok) throw new Error(`Expected ${what}`);
}

const demo: Demo = {
  title: "Long lists scroll without moving the window",
  async run({ page, shot }) {
    const main = page.locator("main");
    const rows = page.getByRole("option");
    /** Turns the wheel over the main area, and waits for the scrolling to stop. */
    const wheel = async (by: number) => {
      await page.mouse.move(550, 500);
      await page.mouse.wheel(0, by);
      await page.waitForTimeout(300);
    };
    /** Fails if anything is laid out below the window, where the page could scroll to. */
    const checkWindow = async () => {
      const { height, windowHeight, scrolled } = await page.evaluate(() => ({
        height: document.documentElement.scrollHeight,
        windowHeight: window.innerHeight,
        scrolled: window.scrollY,
      }));
      check(height === windowHeight && scrolled === 0, `the page to stay ${windowHeight}px tall and unscrolled, not ${height}px and scrolled by ${scrolled}px`);
    };
    const checkMain = async () => {
      const { height, visible, scrolled } = await main.evaluate((el) => ({ height: el.scrollHeight, visible: el.clientHeight, scrolled: el.scrollTop }));
      check(height === visible && scrolled === 0, `<main> to stay ${visible}px tall and unscrolled, not ${height}px and scrolled by ${scrolled}px`);
    };

    /** Whether all of `item` is inside the window. Playwright's `isVisible` is true off-screen too. */
    const inView = (item: Locator) =>
      item.evaluate((el) => {
        const { top, bottom } = el.getBoundingClientRect();
        return top >= 0 && bottom <= window.innerHeight;
      });
    /** What the activity bar and drawer look like. A bounce moves only the pixels: no element's position or scroll changes. */
    const side = () => page.screenshot({ clip: { x: 0, y: 0, width: 290, height: 800 } });
    /** Scrolls to the end, then on past it, failing if the rest of the window moves. */
    const scrollPastEnd = async () => {
      await wheel(10_000);
      const before = await side();
      await wheel(10_000);
      check(before.equals(await side()), "the activity bar and drawer not to bounce past the end of the list");
      await checkWindow();
    };

    await rows.first().waitFor();
    check((await rows.count()) === 40, "40 PRs");
    await shot("An inbox with more PRs than fit in the window");

    await scrollPastEnd();
    await checkMain();
    check(await inView(rows.last()), "the last PR to be shown");
    await shot("Scrolled past the end of the list: it stops at the last PR, and the rest of the window stays put");

    // By accessible name, which is what a screen reader reads out.
    for (const ci of ["Checks passing", "Checks failing", "Checks pending", "No checks"]) {
      check((await page.getByRole("option", { name: ci }).count()) === 10, `10 rows to tell screen readers "${ci}"`);
    }

    const selected = page.getByRole("option", { selected: true });
    await wheel(-10_000);
    for (let i = 0; i < 30; i++) await page.keyboard.press("j");
    check((await selected.getAttribute("id")) === "inbox-row-29" && (await inView(selected)), "j to keep the selected row in view");
    await shot("Pressing j 30 times scrolls the list to keep the selected PR in view");
    for (let i = 0; i < 25; i++) await page.keyboard.press("k");
    check((await selected.getAttribute("id")) === "inbox-row-4" && (await inView(selected)), "k to keep the selected row in view");
    await checkWindow();
    await checkMain();

    await page.getByRole("button", { name: "Settings" }).click();
    await page.getByRole("link", { name: "Repositories" }).click();
    await page.getByTestId("watched-repo").last().waitFor();
    await scrollPastEnd();
    check(await inView(page.getByLabel("Repo", { exact: true })), "the form under the repos to be shown");
    await shot("A long list of watched repos in Settings also stops at its end");
  },
};

export default demo;
