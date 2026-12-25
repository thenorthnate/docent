export type Theme = "light" | "dark";

/** A saved screenshot, or a recording of the page, and what it shows. */
export type Capture = { file: string; caption: string; theme: Theme };

const ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };

function escape(text: string): string {
  return text.replace(/[&<>"]/g, (char) => ESCAPES[char]);
}

function figure({ file, caption, theme }: Capture, index: number): string {
  const src = escape(file);
  const media = file.endsWith(".webm")
    ? `<video src="${src}" controls muted playsinline></video>`
    : `<a href="${src}"><img src="${src}" alt="${escape(caption)}"></a>`;
  return `<figure>${media}<figcaption>${index + 1}. ${escape(caption)} (${theme})</figcaption></figure>`;
}

/** One page showing `captures` in order, narrow enough for a phone. It loads only the files beside it. */
export function galleryHtml(title: string, captures: readonly Capture[]): string {
  return `<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(title)}</title>
<style>
:root { color-scheme: light dark; }
body { max-width: 1240px; margin: 0 auto; padding: 16px; font: 16px/1.5 system-ui, sans-serif; }
h1 { font-size: 24px; }
figure { margin: 0 0 32px; }
img, video { display: block; width: 100%; border: 1px solid #8886; border-radius: 6px; }
figcaption { margin-top: 8px; }
</style>
</head>
<body>
<h1>${escape(title)}</h1>
<p>Docent's UI in a headless browser, with made-up data. Tap a screenshot to see it full size.</p>
${captures.map(figure).join("\n")}
</body>
</html>
`;
}
