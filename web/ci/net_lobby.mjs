// A web browser joins a native server (ROADMAP F1f), in headless Chromium.
//
// The server is Net Lobby run natively (web/ci/net_host.py: the engine's
// Python module, hosting on UDP and, on the same TCP port, WebSockets).
// The browser plays the same game exported for the web, opened with
// `?join=ws://127.0.0.1:PORT&name=Browser`, so it joins as it starts:
//
// 1. the server hosts, and its port answers a plain HTTP request with a
//    page saying what it is (the WebSocket listener is up);
// 2. the browser's game joins: both sides see both players;
// 3. emotes cross both ways: the server waves as someone joins, and
//    pressing 1 in the browser waves back;
// 4. the page's socket counters agree (one socket, to the ws:// URL,
//    packets both ways);
// 5. closing the tab: the server hears the player left at once ("left",
//    not "timed out");
// 6. the server's report, written as it stops, has it all.
//
// Writes report.txt, host.log, console.txt, host.json and joined.png
// (and a small joined.jpg for the check run) to
// OUT (default web/dist/net_lobby_test/).
//
//   node web/ci/net_lobby.mjs SITE [LEVEL]
//
// SITE is the web build's folder (index.html, player.json, game.zip);
// LEVEL the scene the server plays (default Net Lobby's). PYTHON is the
// Python with the native engine installed (default python3); PORT the
// game port (default 7790).
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const site = process.argv[2] ?? "web/dist/net_lobby";
const level = process.argv[3] ?? "examples/oberon/net_lobby/level.ron";
const out = process.env.OUT ?? "web/dist/net_lobby_test";
const python = process.env.PYTHON ?? "python3";
const port = Number(process.env.PORT ?? 7790);
const httpPort = Number(process.env.HTTP_PORT ?? 8002);
fs.mkdirSync(out, { recursive: true });
const reportFile = path.join(out, "host.json");
const stopFile = path.join(out, "stop");
fs.rmSync(stopFile, { force: true });
fs.rmSync(reportFile, { force: true });

const checks = [];
const check = (name, ok, detail) => {
  checks.push({ name, ok: Boolean(ok), detail });
  console.log(`${ok ? "ok  " : "FAIL"}  ${name}: ${detail}`);
  return Boolean(ok);
};
const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
async function until(test, timeout, every = 200) {
  const end = Date.now() + timeout;
  for (;;) {
    const got = await test();
    if (got) return got;
    if (Date.now() > end) return null;
    await sleep(every);
  }
}

// The server, and a plain web server for the page.
const hostLines = [];
const hostLog = fs.createWriteStream(path.join(out, "host.log"));
const host = spawn(python, ["web/ci/net_host.py", level, String(port), reportFile, stopFile, "400"], {
  stdio: ["ignore", "pipe", "pipe"],
  env: { ...process.env, PYTHONUNBUFFERED: "1" },
});
let hostExit = null;
host.on("exit", (code) => (hostExit = code ?? -1));
for (const stream of [host.stdout, host.stderr]) {
  let rest = "";
  stream.on("data", (chunk) => {
    hostLog.write(chunk);
    const parts = (rest + chunk).split("\n");
    rest = parts.pop();
    hostLines.push(...parts);
  });
}
const web = spawn(python, ["-m", "http.server", String(httpPort), "--bind", "127.0.0.1", "--directory", site], {
  stdio: "ignore",
});
const hostSaid = (text) => hostLines.some((l) => l.includes(text));

let browser = null;
const lines = [];
try {
  // 1. The server is up, on UDP and TCP.
  const hosting = await until(() => hostSaid("net_host: hosting") || hostExit !== null, 120_000);
  if (!check("the native server hosts", hosting && hostExit === null, hostLines.slice(-5).join(" | "))) {
    throw new Error("no server");
  }
  const plain = await until(
    () =>
      fetch(`http://127.0.0.1:${port}/`)
        .then((r) => r.text())
        .catch(() => null),
    10_000,
  );
  check("its port answers HTTP (WebSockets listen)", plain && plain.includes("AUTOMATA game server"), JSON.stringify(plain));
  await until(
    () =>
      fetch(`http://127.0.0.1:${httpPort}/player.json`)
        .then((r) => r.ok)
        .catch(() => false),
    20_000,
  );

  // 2. The browser joins as it starts.
  browser = await chromium.launch({
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
  });
  const page = await browser.newPage({ viewport: { width: 960, height: 540 } });
  page.on("console", (m) => lines.push(`[${m.type()}] ${m.text()}`));
  page.on("pageerror", (e) => lines.push(`[pageerror] ${e.message}`));
  const pageSaid = (text) => lines.some((l) => l.includes(text));
  const stats = () => page.evaluate(() => window.automata ?? null);
  await page.goto(`http://127.0.0.1:${httpPort}/?join=ws://127.0.0.1:${port}&name=Browser`);
  const joined = await until(
    async () => (pageSaid("lobby: Native joined") && pageSaid("lobby: Browser joined")) || (await stats())?.phase === "error",
    240_000,
    500,
  );
  let s = await stats();
  check(
    "the browser's game joins the native server",
    joined && s?.phase !== "error",
    `phase ${s?.phase}, error ${s?.error}, net ${JSON.stringify(s?.net)}`,
  );
  check("the server sees the browser's player", await until(() => hostSaid("lobby: Browser joined"), 10_000), "lobby: Browser joined");

  // 3. Emotes both ways.
  check("the browser sees the server's wave", await until(() => pageSaid("lobby: Native waves"), 15_000), "lobby: Native waves");
  await page.mouse.click(480, 270); // focus, as a player's first click
  await page.keyboard.down("1");
  await sleep(400);
  await page.keyboard.up("1");
  check("the server sees the browser's wave", await until(() => hostSaid("lobby: Browser waves"), 15_000), "lobby: Browser waves");
  check("and so does the browser", await until(() => pageSaid("lobby: Browser waves"), 5_000), "lobby: Browser waves");
  await sleep(500);
  await page.screenshot({ path: path.join(out, "joined.png") });
  await page.setViewportSize({ width: 640, height: 360 });
  await sleep(300);
  await page.screenshot({ path: path.join(out, "joined.jpg"), type: "jpeg", quality: 55 });

  // 4. The page's sockets.
  s = await stats();
  const net = s?.net ?? {};
  check(
    "one socket, to the ws:// URL, packets both ways",
    net.opened === 1 && net.open === 1 && net.sent > 0 && net.received > 0 && net.urls?.[0] === `ws://127.0.0.1:${port}`,
    JSON.stringify(net),
  );

  // 5. Closing the tab: gone at once, not after the time-out.
  const closedAt = Date.now();
  await page.close();
  const left = await until(() => hostLines.find((l) => l.includes("lobby: Browser left")), 15_000, 100);
  check(
    "closing the tab: the server hears the player left",
    left && left.includes("(left)") && Date.now() - closedAt < 5_000,
    `${left} after ${Date.now() - closedAt} ms`,
  );

  // 6. The server's report.
  fs.writeFileSync(stopFile, "");
  await until(() => hostExit !== null, 30_000);
  check("the server stops cleanly", hostExit === 0, `exit ${hostExit}`);
  const report = fs.existsSync(reportFile) ? JSON.parse(fs.readFileSync(reportFile, "utf8")) : null;
  check(
    "its report: both players, both waves",
    report &&
      JSON.stringify(report.seen) === JSON.stringify(["Native", "Browser"]) &&
      report.emotes.some(([who, kind]) => who === 2 && kind === "wave") &&
      report.emotes.some(([who, kind]) => who === 1 && kind === "wave"),
    JSON.stringify(report),
  );
} catch (error) {
  check("runs", false, String(error && error.stack ? error.stack : error));
} finally {
  if (browser) await browser.close().catch(() => {});
  if (hostExit === null) host.kill("SIGTERM");
  web.kill("SIGTERM");
  fs.writeFileSync(path.join(out, "console.txt"), lines.join("\n") + "\n");
}

const failed = checks.filter((c) => !c.ok);
const summary = [
  `browser player joins a native server: ${checks.length - failed.length}/${checks.length} checks passed`,
  ...checks.map((c) => `${c.ok ? "ok  " : "FAIL"}  ${c.name}: ${c.detail}`),
  "",
  "server (last lines):",
  ...hostLines.slice(-40),
  "",
  "browser console (lobby and warnings):",
  ...lines.filter((l) => /lobby:|warn|error/i.test(l)).slice(-60),
];
fs.writeFileSync(path.join(out, "report.txt"), summary.join("\n") + "\n");
await sleep(200);
process.exit(failed.length ? 1 : 0);
