import type { ChangedFile } from "@/lib/review";

/** A file ticked Viewed, as `viewed_files` reports it: its head-side blob when ticked, `null` for a deleted file. */
export type ViewedFile = { path: string; blob_id: string | null };

/** Each ticked path's head-side blob when it was ticked. */
export type ViewedBlobs = ReadonlyMap<string, string | null>;

/** A file is viewed only while its head-side blob is the one it was ticked at. */
export type ViewedState = "viewed" | "changed" | "unviewed";

export function viewedState(file: ChangedFile, viewed: ViewedBlobs): ViewedState {
  if (!viewed.has(file.path)) return "unviewed";
  return viewed.get(file.path) === file.new_blob ? "viewed" : "changed";
}

/** A file's lines, as on the inbox size chip: added + deleted, and 0 for a binary file. */
function linesOf(file: ChangedFile): number {
  return file.lines ? file.lines.added + file.lines.deleted : 0;
}

function count(done: number, total: number, noun: string): string {
  const format = (n: number) => n.toLocaleString("en-US");
  return `${format(done)} / ${format(total)} ${total === 1 ? noun : `${noun}s`} viewed`;
}

/** "4 / 12 files viewed · 200 / 2,000 lines viewed". A file changed since viewed doesn't count. */
export function viewedSummary(files: ChangedFile[], viewed: ViewedBlobs): string {
  const done = files.filter((file) => viewedState(file, viewed) === "viewed");
  const lines = (list: ChangedFile[]) => list.reduce((sum, file) => sum + linesOf(file), 0);
  return `${count(done.length, files.length, "file")} · ${count(lines(done), lines(files), "line")}`;
}
