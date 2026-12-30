// The lab in headless Chromium: the WebAssembly loads, the browser's runs give the build machine's
// digests, a run with a reel enrolled and a button pressed names the voice in the dark, and the
// page fits a phone. Fails on any console error or any request off the page's own origin.

import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { mkdirSync, readFileSync, statSync } from "node:fs";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(join(process.env.NODE_PATH ?? ".", "x.js"));
const { chromium } = require("playwright");

const site = fileURLToPath(new URL("../_site/", import.meta.url));
const shots = process.env.SHOTS ?? "/w/target/site-test/shots";
const preview = process.env.PREVIEW ?? fileURLToPath(new URL("../../assets/lab-preview.jpg", import.meta.url));
mkdirSync(shots, { recursive: true });
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".wasm": "application/wasm", ".woff2": "font/woff2", ".png": "image/png", ".jpg": "image/jpeg" };

function serve() {
  const server = createServer((request, response) => {
    let path = normalize(decodeURIComponent(new URL(request.url, "http://x").pathname)).replace(/^([/\\])+/, "");
    let file = join(site, path);
    try {
      if (statSync(file).isDirectory()) file = join(file, "index.html");
      response.writeHead(200, { "content-type": TYPES[extname(file)] ?? "application/octet-stream" });
      response.end(readFileSync(file));
    } catch {
      response.writeHead(404);
      response.end();
    }
  });
  return new Promise((resolve) => server.listen(0, "127.0.0.1", () => resolve(server)));
}

async function open(browser, viewport, origin) {
  const page = await browser.newPage({ viewport });
  const problems = [];
  page.on("console", (message) => message.type() === "error" && problems.push(message.text()));
  page.on("pageerror", (error) => problems.push(String(error)));
  page.on("request", (request) => {
    if (!request.url().startsWith(origin) && !request.url().startsWith("data:")) problems.push(`off-site request ${request.url()}`);
  });
  await page.goto(`${origin}/`);
  await page.waitForFunction(() => document.body.dataset.state === "ready", null, { timeout: 30_000 });
  return { page, problems };
}

test("the lab names the voice in the dark", { timeout: 180_000 }, async () => {
  const server = await serve();
  const origin = `http://127.0.0.1:${server.address().port}`;
  const browser = await chromium.launch({ args: ["--autoplay-policy=no-user-gesture-required"] });
  try {
    const { page, problems } = await open(browser, { width: 1440, height: 1040 }, origin);

    // Same in, same out: both runs here give the build machine's digests.
    await page.click("#check");
    await page.waitForSelector("#digests [data-same]");
    const same = await page.$$eval("#digests [data-same]", (rows) => rows.map((row) => row.dataset.same));
    console.log("digests:", (await page.textContent("#digests")).replace(/\s+/g, " "));
    assert.deepEqual(same, ["true", "true"]);

    // Enrol Lark's reel, play, press the inspector's button in the first part, then hear the rest.
    await page.click('#reels li[data-who="lark"] button');
    await page.click("#play");
    await page.waitForTimeout(3000);
    await page.keyboard.press("1");
    await page.waitForFunction(() => document.querySelectorAll("#log li:not(.listening):not(.empty)").length >= 1, null, { timeout: 30_000 });
    await page.waitForTimeout(6000);
    await page.screenshot({ path: join(shots, "playing.png") });
    await page.click("#rest");
    await page.waitForSelector("#verdict:not([hidden])");
    const answer = await page.textContent("#kantha-answer");
    console.log("answer:", answer);
    assert.match(answer, /Miss Lark/);
    const host = await page.$$eval(".card[data-who=gale] .chip", (chips) => chips.length);
    assert.ok(host >= 1, "the inspector's button named a speaker");
    const der = await page.textContent("#der");
    console.log("DER after the run:", der, "|", await page.textContent("#voices-count"));
    assert.match(der, /^\d+\.\d%$/);
    await page.click('#accuse button[data-who="lark"]');
    assert.match(await page.textContent("#reveal"), /You were right/);
    await page.evaluate(() => window.scrollTo(0, 0));
    await page.screenshot({ path: join(shots, "lab.png") });
    await page.screenshot({ path: join(shots, "lab-full.png"), fullPage: true });
    assert.deepEqual(problems, []);

    // The preview for the README: mid-play, lights on, the tape painted below the stage.
    const fresh = await open(browser, { width: 1440, height: 1040 }, origin);
    for (const who of ["gale", "vesper"]) await fresh.page.click(`#reels li[data-who="${who}"] button`);
    await fresh.page.click("#play");
    await fresh.page.waitForTimeout(23_000);
    // As much of the tape as fits under the stage, without losing the playbill's first line.
    await fresh.page.evaluate(() => {
      const kicker = document.querySelector(".kicker").getBoundingClientRect().top + window.scrollY;
      const tape = document.querySelector("#tape").getBoundingClientRect().bottom + window.scrollY;
      window.scrollTo(0, Math.max(0, Math.min(kicker - 20, tape + 18 - window.innerHeight)));
    });
    await fresh.page.screenshot({ path: preview, type: "jpeg", quality: 86 });
    await fresh.page.screenshot({ path: join(shots, "preview.png") });
    await fresh.page.waitForFunction(() => document.body.dataset.lights === "off", null, { timeout: 20_000 });
    await fresh.page.waitForTimeout(1500);
    await fresh.page.screenshot({ path: join(shots, "dark.png") });
    assert.deepEqual(fresh.problems, []);

    // A phone: nothing wider than the screen but the tape, which scrolls.
    const phone = await open(browser, { width: 390, height: 844 }, origin);
    const wide = await phone.page.evaluate(() => document.documentElement.scrollWidth - window.innerWidth);
    await phone.page.screenshot({ path: join(shots, "phone.png"), fullPage: true });
    assert.ok(wide <= 0, `the page is ${wide}px wider than a phone`);

    // The documents.
    const docs = await browser.newPage();
    for (const name of ["index", "design", "protocol", "requirements"]) {
      const response = await docs.goto(`${origin}/docs/${name}.html`);
      assert.equal(response.status(), 200);
      assert.ok((await docs.textContent("article h1")).length > 3);
    }
    await docs.goto(`${origin}/docs/design.html`);
    await docs.screenshot({ path: join(shots, "docs.png") });
  } finally {
    await browser.close();
    server.close();
  }
});
