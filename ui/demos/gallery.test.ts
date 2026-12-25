import { describe, expect, it } from "vitest";
import { galleryHtml } from "./gallery";

function parse(html: string) {
  return new DOMParser().parseFromString(html, "text/html");
}

describe("galleryHtml", () => {
  it("shows each screenshot, in order, with its number and caption", () => {
    const page = parse(
      galleryHtml("Inbox to diff", [
        { file: "01-light.png", caption: "The inbox", theme: "light" },
        { file: "02-dark.png", caption: "The inbox", theme: "dark" },
      ]),
    );

    expect(page.title).toBe("Inbox to diff");
    const figures = [...page.querySelectorAll("figure")];
    expect(figures.map((f) => f.querySelector("img")?.getAttribute("src"))).toEqual(["01-light.png", "02-dark.png"]);
    expect(figures.map((f) => f.querySelector("figcaption")?.textContent)).toEqual([
      "1. The inbox (light)",
      "2. The inbox (dark)",
    ]);
  });

  it("enlarges a screenshot in place, since a link would leave the page with no way back", () => {
    const page = parse(galleryHtml("Inbox", [{ file: "01-light.png", caption: "The inbox", theme: "light" }]));

    expect(page.querySelector("a")).toBeNull();
    expect(page.querySelector("img")?.closest("label")?.querySelector("input[type=checkbox]")).not.toBeNull();
  });

  it("plays a recording instead of showing it as an image", () => {
    const page = parse(galleryHtml("Drag", [{ file: "video-light.webm", caption: "Recording", theme: "light" }]));

    expect(page.querySelector("video")?.getAttribute("src")).toBe("video-light.webm");
    expect(page.querySelector("img")).toBeNull();
  });

  it("shows markup in a title or caption as text", () => {
    const caption = 'A <b>bold</b> "claim" & more';
    const page = parse(galleryHtml("<i>Title</i>", [{ file: "01-light.png", caption, theme: "light" }]));

    expect(page.title).toBe("<i>Title</i>");
    expect(page.querySelector("b, i")).toBeNull();
    expect(page.querySelector("figcaption")?.textContent).toBe(`1. ${caption} (light)`);
    expect(page.querySelector("img")?.getAttribute("alt")).toBe(caption);
  });
});
