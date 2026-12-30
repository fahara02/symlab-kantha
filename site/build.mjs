// Builds the Kantha site into site/_site for GitHub Pages, with no dependency but Node 18+:
//
//   sh site/build-wasm.sh    the lab's WebAssembly into site/pkg (needs Rust and wasm-bindgen)
//   node site/build.mjs      the lab (site/src) and pkg, plus the documents as pages under docs/
//
// The lab is plain JavaScript modules, served as they are. The documents are the repository's
// own Markdown (README, DESIGN, docs/*.md and the rest), rendered by build-docs/.

import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

import { render } from "./build-docs/markdown.mjs";
import { DOCUMENTS, page, pageHref } from "./build-docs/page.mjs";

const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "..");
const out = join(here, "_site");

rmSync(out, { recursive: true, force: true });
mkdirSync(out, { recursive: true });
cpSync(join(here, "src"), out, { recursive: true });

const pkg = join(here, "pkg");
if (!existsSync(join(pkg, "kantha_lab_bg.wasm"))) {
  throw new Error("site/pkg holds no kantha_lab_bg.wasm: run sh site/build-wasm.sh first");
}
cpSync(pkg, join(out, "pkg"), { recursive: true });
const preview = join(root, "assets", "lab-preview.jpg");
if (existsSync(preview)) cpSync(preview, join(out, "assets", "lab-preview.jpg"));

const docs = join(out, "docs");
mkdirSync(docs, { recursive: true });
cpSync(join(here, "build-docs", "style.css"), join(docs, "style.css"));
for (const document of DOCUMENTS) {
  const markdown = readFileSync(join(root, document.source), "utf8");
  const { html, headings } = render(markdown, { href: (href) => pageHref(href, document.source) });
  const heading = /^#\s+(.+)$/m.exec(markdown);
  const title = document.page === "index" ? "Overview" : heading ? heading[1].replace(/[`*]/g, "").trim() : document.label;
  writeFileSync(join(docs, `${document.page}.html`), page({ document, title, html, headings }));
}

console.log(`Kantha site built at ${out}: the lab and ${DOCUMENTS.length} documents`);
