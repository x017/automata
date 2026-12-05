// Loads the web player in headless Chromium (WebGL2 on SwiftShader) and
// checks that the game runs: frames advance, no errors. Then (INPUT=1, the
// default) drives the test game with fake keys, mouse, touches and a
// gamepad and checks it saw them (input_checks.mjs). Writes what it saw
// to OUT (default web/dist/smoke/): console.txt, stats.json, report.txt,
// screenshot.png and a small screenshot.jpg for the check run.
//
//   node web/ci/smoke.mjs URL [SITE_DIR]
import { chromium } from "playwright";
import fs from "node:fs";
import path from "node:path";
import zlib from "node:zlib";
import { fakeGamepadScript, runInputChecks } from "./input_checks.mjs";

const url = process.argv[2] ?? "http://127.0.0.1:8000/";
const site = process.argv[3];
const out = process.env.OUT ?? "web/dist/smoke";
const wantFrames = Number(process.env.WANT_FRAMES ?? 180);
const inputChecks = (process.env.INPUT ?? "1") !== "0";
fs.mkdirSync(out, { recursive: true });

const browser = await chromium.launch({
  args: [
    "--use-angle=swiftshader",
    "--enable-unsafe-swiftshader",
    "--ignore-gpu-blocklist",
    // Sound may start without a click (the checks press keys anyway).
    "--autoplay-policy=no-user-gesture-required",
  ],
});
const context = await browser.newContext({ viewport: { width: 960, height: 540 }, hasTouch: true });
await context.addInitScript(fakeGamepadScript);
const page = await context.newPage();
const consoleLines = [];
page.on("console", (m) => consoleLines.push(`[${m.type()}] ${m.text()}`));
page.on("pageerror", (e) => consoleLines.push(`[pageerror] ${e.message}`));
// Every file the page fetches, to catch a preload hint that doesn't match
// the request it's for (the file would download twice).
const fetched = new Map();
page.on("requestfinished", (r) => {
  const name = new URL(r.url()).pathname;
  fetched.set(name, (fetched.get(name) ?? 0) + 1);
});

const started = Date.now();
await page.goto(url);
let stats;
try {
  await page.waitForFunction(
    (want) => window.automata && (window.automata.frames >= want || window.automata.phase === "error" || window.automata.phase === "finished"),
    wantFrames,
    { timeout: 240_000, polling: 250 },
  );
} catch (e) {
  consoleLines.push(`[smoke] timed out: ${e.message}`);
}
stats = await page.evaluate(() => window.automata ?? null);
// Frame rate over two seconds of steady running.
let fps = null;
if (stats && stats.phase === "running") {
  const before = await page.evaluate(() => window.automata.frames);
  await page.waitForTimeout(2000);
  const after = await page.evaluate(() => window.automata.frames);
  fps = (after - before) / 2;
  stats = await page.evaluate(() => window.automata);
}
let checks = [];
if (inputChecks && stats && stats.phase === "running") {
  checks = await runInputChecks(page);
  stats = await page.evaluate(() => window.automata);
}
// Deterministic physics: the browser's engine must give the committed
// fingerprint, like every other platform.
const wantHash = fs
  .readFileSync(new URL("../../tests/determinism/expected.txt", import.meta.url), "utf8")
  .split("\n")
  .map((l) => l.trim())
  .find((l) => l && !l.startsWith("#"));
let gotHash = null;
try {
  gotHash = await page.evaluate(() => (window.automataDeterminism ? window.automataDeterminism() : null));
} catch (e) {
  consoleLines.push(`[smoke] determinism check failed: ${e.message}`);
}
const webgl = await page.evaluate(() => {
  const gl = document.createElement("canvas").getContext("webgl2");
  if (!gl) return "no WebGL2";
  const info = gl.getExtension("WEBGL_debug_renderer_info");
  return info ? gl.getParameter(info.UNMASKED_RENDERER_WEBGL) : gl.getParameter(gl.RENDERER);
});
await page.screenshot({ path: path.join(out, "screenshot.png") });
await page.setViewportSize({ width: 640, height: 360 });
await page.waitForTimeout(500);
await page.screenshot({ path: path.join(out, "screenshot.jpg"), type: "jpeg", quality: 55 });
await browser.close();

// Download size: every file, raw and gzipped (what a server sends).
const sizes = [];
if (site) {
  for (const name of fs.readdirSync(site, { recursive: true })) {
    const file = path.join(site, name);
    if (!fs.statSync(file).isFile()) continue;
    const data = fs.readFileSync(file);
    sizes.push({ name, bytes: data.length, gzip: zlib.gzipSync(data, { level: 9 }).length });
  }
  sizes.sort((a, b) => b.bytes - a.bytes);
}
const mb = (n) => (n / 1e6).toFixed(2);
const total = sizes.reduce((s, f) => s + f.bytes, 0);
const totalGz = sizes.reduce((s, f) => s + f.gzip, 0);

const checksOk = checks.every((c) => c.ok || c.soft);
const hashOk = gotHash === wantHash;
const ok = Boolean(stats && stats.frames >= Math.min(wantFrames, 60) && !stats.error && checksOk && hashOk);
const report = [
  `result: ${ok ? "ok" : "FAILED"}`,
  `phase: ${stats?.phase}   frames: ${stats?.frames}   fps (SwiftShader): ${fps}`,
  `error: ${stats?.error ?? "none"}`,
  `WebGL renderer: ${webgl}`,
  `determinism check: ${gotHash} (expected ${wantHash}): ${hashOk ? "ok" : "MISMATCH"}`,
  `timings (ms since navigation): ${JSON.stringify(stats?.timings ?? {})}`,
  `wall clock to the end of the check: ${Date.now() - started} ms`,
  "",
  `input checks: ${checks.length ? `${checks.filter((c) => c.ok).length}/${checks.length} passed` : "not run"}`,
  ...checks.map((c) => `  ${c.ok ? "ok  " : c.soft ? "warn" : "FAIL"}  ${c.name}: ${c.detail}`),
  `audio: ${JSON.stringify(stats?.audio ?? {})}`,
  `pointer: ${JSON.stringify(stats?.pointer ?? {})}   input: ${JSON.stringify(stats?.input ?? {})}`,
  "",
  `download: ${mb(total)} MB (${mb(totalGz)} MB gzipped), ${sizes.length} files`,
  `requests: ${[...fetched.values()].reduce((a, b) => a + b, 0)}; fetched more than once: ${
    [...fetched].filter(([, n]) => n > 1).map(([f, n]) => `${f} ×${n}`).join(", ") || "none"
  }`,
  ...sizes.slice(0, 12).map((f) => `  ${f.name.padEnd(48)} ${mb(f.bytes).padStart(7)} MB  gz ${mb(f.gzip).padStart(7)} MB`),
  "",
  "console:",
  ...consoleLines.slice(-150),
].join("\n");
fs.writeFileSync(path.join(out, "console.txt"), consoleLines.join("\n"));
fs.writeFileSync(path.join(out, "stats.json"), JSON.stringify({ ok, stats, fps, checks, webgl, determinism: { got: gotHash, want: wantHash }, sizes, total, totalGz, fetched: Object.fromEntries(fetched) }, null, 2));
fs.writeFileSync(path.join(out, "report.txt"), report);
console.log(report);
process.exit(ok ? 0 : 1);
