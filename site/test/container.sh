#!/bin/sh
# The lab's browser test, on the build machine (a rust:1-bookworm container with the repository
# at /w): Node 22, Playwright's Chromium under /w/target/site-test, the WebAssembly, the site,
# then test/*.test.mjs in headless Chromium. Screenshots land in /w/target/site-test/shots.
#   sh site/test/container.sh
set -e
cd /w
. site/test/node.sh
T=/w/target/site-test
mkdir -p $T
[ -d $T/node_modules/playwright ] || (cd $T && npm init -y >/dev/null && npm install --no-audit --no-fund playwright@1.49.1 >/dev/null)
export PLAYWRIGHT_BROWSERS_PATH=$T/browsers NODE_PATH=$T/node_modules
(cd $T && npx playwright install --with-deps chromium >/dev/null 2>&1)
sh site/build-wasm.sh >/dev/null
node site/build.mjs
node --test --test-concurrency=1 site/test/*.test.mjs
