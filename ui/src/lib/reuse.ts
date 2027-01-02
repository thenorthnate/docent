/** How long a load's answers are reused when what shows them is opened again. */
const REUSE_FOR_MS = 60_000;

/** Whether a load started at `at`, as `Date.now()`, can still be reused. `Math.abs`, so a clock set back doesn't keep one for longer. */
export const isRecent = (at: number) => Math.abs(Date.now() - at) < REUSE_FOR_MS;
