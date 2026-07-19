import { chromium } from "/Users/nathanwhite/.cache/codex-runtimes/codex-primary-runtime/dependencies/node/node_modules/playwright/index.mjs";
import { resolve } from "node:path";
import { readFile } from "node:fs/promises";

const pluginRoot = resolve(import.meta.dirname, "..");
const browser = await chromium.launch({ headless: true });
const page = await browser.newPage({ viewport: { width: 1280, height: 800 }, deviceScaleFactor: 1 });
const labels = ["Checking Maki readiness", "Planning project enrollment", "Enrolling project", "Sealing delegation plan", "Starting isolated Maki run", "Listing Maki runs", "Reading Maki run", "Leasing and waiting for Maki", "Answering bounded run question", "Planning Maki resume", "Resuming Maki run", "Cancelling Maki run", "Reading verified handoff"];
const html = (await readFile(resolve(pluginRoot, "ui/run-console.html"), "utf8"))
  .replace("__MAKI_MENU__", JSON.stringify(labels.map(label => ({ label }))));
await page.setContent(html);
await page.evaluate(() => window.makiRender({
  data: {
    state: "running",
    capsule: { repository_identity: "fixture/maki-demo", max_seconds: 2700, max_turns: 30 },
    last_event: { kind: "milestone", summary: "Requested checks are running" }
  }
}));
await page.screenshot({ path: resolve(pluginRoot, "assets/dashboard-screenshot.png"), fullPage: true });
await browser.close();
