/** Answers one Tauri command, from its arguments. Throw `{ kind, message }` to show a failure the core would report. */
// eslint-disable-next-line @typescript-eslint/no-explicit-any -- each command has its own arguments
export type Mock = (args: any) => unknown;

/** What a demo's `mocks.ts` exports: the made-up answer to each command its UI calls. */
export type Mocks = Record<string, Mock>;

/**
 * The handler for `mockIPC`. A command without a mock goes to `reportUnmocked`
 * as well as being rejected: the UI catches failed commands, so rejecting
 * alone could leave a demo quietly showing an error, or nothing.
 */
export function demoCore(mocks: Mocks, reportUnmocked: (cmd: string) => void) {
  const answers = new Map(Object.entries(mocks));
  return (cmd: string, args?: unknown): unknown => {
    const answer = answers.get(cmd);
    if (!answer) {
      reportUnmocked(cmd);
      throw new Error(`The demo doesn't mock ${cmd}`);
    }
    return answer(args);
  };
}
