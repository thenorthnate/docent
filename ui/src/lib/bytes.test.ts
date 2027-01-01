import { describe, expect, it } from "vitest";
import { formatBytes } from "@/lib/bytes";

describe("formatBytes", () => {
  it.each([
    [0, "0 KB"],
    [512, "1 KB"],
    [4_096, "4 KB"],
    [999_499, "999 KB"],
    [999_999, "1 MB"],
    [48_300_000, "48 MB"],
    [999_999_999, "1.0 GB"],
    [1_234_000_000, "1.2 GB"],
    [12_000_000_000, "12.0 GB"],
  ])("shows %i bytes as %s, counting in thousands like the disk cap", (bytes, text) => {
    expect(formatBytes(bytes)).toBe(text);
  });
});
