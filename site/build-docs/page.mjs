// The frame of every documents page, in the lab's dress: the Kantha bar, the documents'
// navigation, a table of contents, and the notice every public page carries.

import { posix } from "node:path";

import { escapeHtml } from "./markdown.mjs";

export const REPOSITORY = "https://github.com/fahara02/symlab-kantha";

/** The documents of the site, in reading order: the Markdown each is made from, and its page. */
export const DOCUMENTS = [
  { source: "README.md", page: "index", label: "Overview" },
  { source: "DESIGN.md", page: "design", label: "Design" },
  { source: "docs/protocol.md", page: "protocol", label: "Protocol" },
  { source: "docs/requirements.md", page: "requirements", label: "Requirements" },
  { source: "docs/shruti-integration.md", page: "shruti-integration", label: "With Shruti" },
  { source: "docs/deviations.md", page: "deviations", label: "Deviations" },
  { source: "CONTRIBUTING.md", page: "contributing", label: "Contributing" },
  { source: "CHANGELOG.md", page: "changelog", label: "Changelog" },
];

const NOTICE =
  "Symlab Kantha is pre-release software under the MIT licence. Its reference backend was tested on synthesized " +
  "voices only, and it makes no claim of accuracy on real recordings.";

/** A link in the Markdown at `source`, as it should stand on its page under docs/. */
export function pageHref(href, source) {
  if (/^([a-z]+:|#)/i.test(href)) return href;
  const [path, fragment] = href.split("#");
  const anchor = fragment === undefined ? "" : `#${fragment}`;
  if (path === "") return anchor;
  const resolved = posix.normalize(posix.join(posix.dirname(source), path));
  const document = DOCUMENTS.find((entry) => entry.source === resolved);
  if (document) return `${document.page}.html${anchor}`;
  if (resolved.startsWith("assets/")) return `../${resolved}`;
  const kind = resolved.startsWith("crates/") && !/\.[a-z]+$/i.test(resolved) ? "tree" : "blob";
  return `${REPOSITORY}/${kind}/main/${resolved}${anchor}`;
}

function navigation(current) {
  const links = DOCUMENTS.map((entry) => {
    const here = entry.page === current ? ' aria-current="page"' : "";
    return `<a href="${entry.page}.html"${here}>${entry.label}</a>`;
  });
  return links.join("\n          ");
}

function contents(headings) {
  const second = headings.filter((heading) => heading.level === 2);
  if (second.length < 3) return "<div></div>";
  const items = second.map((heading) => `<li><a href="#${heading.id}">${heading.html}</a></li>`);
  return `<nav class="contents" aria-label="On this page">
        <p>On this page</p>
        <ol>
          ${items.join("\n          ")}
        </ol>
      </nav>`;
}

/** A whole page. */
export function page({ document, title, html, headings }) {
  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <title>${escapeHtml(title)} · Symlab Kantha</title>
    <meta name="description" content="Symlab Kantha, who spoke when: ${escapeHtml(title)}." />
    <link rel="icon" href="../assets/logo.png" />
    <link rel="stylesheet" href="style.css" />
  </head>
  <body>
    <a class="skip" href="#main">Skip to the text</a>
    <header class="top">
      <a class="home" href="../"><img src="../assets/logo.png" alt="" width="28" height="28" />Symlab Kantha</a>
      <nav aria-label="Project">
        <a href="../">The lab</a>
        <a href="${REPOSITORY}">GitHub</a>
        <a href="https://fahara02.github.io/Symlab/">The Symlab game</a>
      </nav>
    </header>
    <nav class="pages" aria-label="Documents">
          ${navigation(document.page)}
    </nav>
    <div class="layout">
      ${contents(headings)}
      <main id="main">
        <article>
${html}
        </article>
        <p class="source"><a href="${REPOSITORY}/blob/main/${document.source}">Read ${escapeHtml(document.source)} on GitHub</a></p>
      </main>
    </div>
    <footer>
      <p>${NOTICE}</p>
      <p>Built from the repository's Markdown by <code>node site/build.mjs</code>.</p>
    </footer>
  </body>
</html>
`;
}
