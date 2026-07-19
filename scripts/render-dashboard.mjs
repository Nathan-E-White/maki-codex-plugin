import { chromium } from "/Users/nathanwhite/.cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright/index.mjs";
import { pathToFileURL } from "node:url";
import { resolve } from "node:path";

const pluginRoot = resolve(import.meta.dirname, "..");
const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
await page.goto(pathToFileURL(resolve(pluginRoot, "ui/run-console.html")).href);
await page.evaluate(() => window.makiRender({
  data: {
    state: "running",
    capsule: { repository_identity: "fixture/maki-demo", max_seconds: 2700, max_turns: 30 },
    last_event: { kind: "milestone", summary: "Requested checks are running" }
  }
}));
await page.screenshot({ path: resolve(pluginRoot, "assets/dashboard-screenshot.png"), fullPage: true });
await browser.close();
