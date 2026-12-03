// Players behind a relay (ROADMAP F1g), with a browser among them.
//
// Nobody here accepts a connection but the relay (`automata-cli relay`):
// the host and its players all connect out to it, as they would from
// behind home routers.
//
// 1. the relay starts, on UDP and (for browsers) TCP;
// 2. Net Lobby hosts natively through it (web/ci/net_host.py, `relay`)
//    and gets a join code; the relay logs the game opening;
// 3. a second native player joins with the code, over UDP;
// 4. the web build joins with the code too, in headless Chromium
//    (`?join=CODE&relay=…`, a WebSocket to the relay);
// 5. the browser sees the others (the host's player list, through the
//    relay), and its wave reaches both natives and comes back to it
//    (the natives waved before it joined);
// 6. the page's sockets: one, to the relay;
// 7. closing the tab: the relay tells the host at once ("left");
// 8. the host stops: the relay closes the game; the host's report has
//    the code and everyone.
//
// Writes report.txt, relay.log, host.log, desk.log, console.txt,
// host.json and joined.png (and a small joined.jpg for the check run) to
// OUT (default web/dist/net_relay_test/).
//
//   node web/ci/net_relay.mjs SITE [LEVEL]
//
// SITE is the web build's folder; LEVEL the scene the natives play
// (default Net Lobby's). RELAY is the automata-cli program (default
// target/release/automata-cli), PYTHON the Python with the native engine
// (default python3), RELAY_PORT the relay's port (default 7791).
import { chromium } from "playwright";
import { spawn } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const site = process.argv[2] ?? "web/dist/net_lobby";
const level = process.argv[3] ?? "examples/oberon/net_lobby/level.ron";
const out = process.env.OUT ?? "web/dist/net_relay_test";
const python = process.env.PYTHON ?? "python3";
const relayProgram = process.env.RELAY ?? "target/release/automata-cli";
const relayPort = Number(process.env.RELAY_PORT ?? 7791);
const httpPort = Number(process.env.HTTP_PORT ?? 8003);
const relayAddress = `127.0.0.1:${relayPort}`;
fs.mkdirSync(out, { recursive: true });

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

/** A process whose output lines are kept (and logged to OUT/<name>.log). */
function run(name, program, args, env = {}) {
  const proc = { lines: [], exit: null };
  const log = fs.createWriteStream(path.join(out, `${name}.log`));
  proc.child = spawn(program, args, {
    stdio: ["ignore", "pipe", "pipe"],
    env: { ...process.env, PYTHONUNBUFFERED: "1", ...env },
  });
  proc.child.on("exit", (code) => (proc.exit = code ?? -1));
  proc.child.on("error", (e) => {
    proc.lines.push(`could not start ${program}: ${e.message}`);
    proc.exit = -1;
  });
  for (const stream of [proc.child.stdout, proc.child.stderr]) {
    let rest = "";
    stream.on("data", (chunk) => {
      log.write(chunk);
      const parts = (rest + chunk).split("\n");
      rest = parts.pop();
      proc.lines.push(...parts);
    });
  }
  proc.said = (text) => proc.lines.find((l) => l.includes(text));
  return proc;
}

/** A Net Lobby player run natively (web/ci/net_host.py). */
function lobby(name, role, playerName) {
  const report = path.join(out, `${name}.json`);
  const stop = path.join(out, `${name}.stop`);
  fs.rmSync(report, { force: true });
  fs.rmSync(stop, { force: true });
  const proc = run(name, python, ["web/ci/net_host.py", level, role, report, stop, "400"], {
    AUTOMATA_NET_RELAY: relayAddress,
    LOBBY_NAME: playerName,
  });
  proc.report = report;
  proc.stop = () => fs.writeFileSync(stop, "");
  return proc;
}

const relay = run("relay", relayProgram, ["relay", "--port", String(relayPort)]);
const web = spawn(python, ["-m", "http.server", String(httpPort), "--bind", "127.0.0.1", "--directory", site], {
  stdio: "ignore",
});
let host = null;
let desk = null;
let browser = null;
let code = null;
const lines = [];
try {
  // 1. The relay.
  const up = await until(() => relay.said("relay on UDP and TCP port") || relay.exit !== null, 30_000);
  if (!check("the relay starts", up && relay.exit === null, relay.lines.slice(-5).join(" | "))) {
    throw new Error("no relay");
  }

  // 2. The host gets a join code.
  host = lobby("host", "relay", "Native");
  const said = await until(() => host.said("lobby: join code ") || host.exit !== null, 120_000);
  code = said && said.includes("join code ") ? said.split("join code ")[1].trim() : null;
  check("the host gets a join code through the relay", /^[A-Z]{4}-\d\d$/.test(code ?? ""), `${said} (${host.lines.slice(-3).join(" | ")})`);
  if (!code) throw new Error("no code");
  check("the relay logs the game", await until(() => relay.said(`game ${code} opened`), 5_000), relay.lines.slice(-3).join(" | "));

  // 3. A native player joins with the code (UDP).
  desk = lobby("desk", `join:${code}`, "Desk");
  check("a native player joins with the code", await until(() => host.said("lobby: Desk joined"), 120_000), desk.lines.slice(-3).join(" | "));
  check("and sees the host", await until(() => desk.said("lobby: Native joined"), 10_000), "lobby: Native joined");

  // 4. The browser joins with the code (a WebSocket to the relay).
  await until(
    () =>
      fetch(`http://127.0.0.1:${httpPort}/player.json`)
        .then((r) => r.ok)
        .catch(() => false),
    20_000,
  );
  browser = await chromium.launch({
    args: ["--use-angle=swiftshader", "--enable-unsafe-swiftshader", "--ignore-gpu-blocklist"],
  });
  const page = await browser.newPage({ viewport: { width: 960, height: 540 } });
  page.on("console", (m) => lines.push(`[${m.type()}] ${m.text()}`));
  page.on("pageerror", (e) => lines.push(`[pageerror] ${e.message}`));
  const pageSaid = (text) => lines.some((l) => l.includes(text));
  const stats = () => page.evaluate(() => window.automata ?? null);
  await page.goto(`http://127.0.0.1:${httpPort}/?join=${code.toLowerCase()}&relay=${relayAddress}&name=Browser`);
  const joined = await until(
    async () => (pageSaid("lobby: Native joined") && pageSaid("lobby: Browser joined")) || (await stats())?.phase === "error",
    240_000,
    500,
  );
  let s = await stats();
  check(
    "the browser's game joins with the code",
    joined && s?.phase !== "error",
    `phase ${s?.phase}, error ${s?.error}, net ${JSON.stringify(s?.net)}`,
  );
  check("the host sees the browser's player", await until(() => host.said("lobby: Browser joined"), 10_000), "lobby: Browser joined");
  check("so does the other native player", await until(() => desk.said("lobby: Browser joined"), 10_000), "lobby: Browser joined");

  // 5. Emotes, through the relay.
  check(
    "the browser sees the host and the other native",
    await until(() => pageSaid("lobby: Native joined") && pageSaid("lobby: Desk joined"), 15_000),
    "lobby: Native joined, lobby: Desk joined",
  );
  await page.mouse.click(480, 270);
  await page.keyboard.down("1");
  await sleep(400);
  await page.keyboard.up("1");
  check("the host sees the browser's wave", await until(() => host.said("lobby: Browser waves"), 15_000), "lobby: Browser waves");
  check("the other native player too", await until(() => desk.said("lobby: Browser waves"), 15_000), "lobby: Browser waves");
  check("and the wave comes back to the browser from the host", await until(() => pageSaid("lobby: Browser waves"), 5_000), "lobby: Browser waves");
  await sleep(500);
  await page.screenshot({ path: path.join(out, "joined.png") });
  await page.setViewportSize({ width: 640, height: 360 });
  await sleep(300);
  await page.screenshot({ path: path.join(out, "joined.jpg"), type: "jpeg", quality: 55 });

  // 6. The page's sockets: one, to the relay.
  s = await stats();
  const net = s?.net ?? {};
  check(
    "one socket, to the relay, packets both ways",
    net.opened === 1 && net.open === 1 && net.sent > 0 && net.received > 0 && net.urls?.[0] === `ws://${relayAddress}`,
    JSON.stringify(net),
  );

  // 7. Closing the tab: the relay tells the host at once.
  const closedAt = Date.now();
  await page.close();
  const left = await until(() => host.said("lobby: Browser left"), 15_000, 100);
  check(
    "closing the tab: the host hears the player left",
    left && left.includes("(left)") && Date.now() - closedAt < 5_000,
    `${left} after ${Date.now() - closedAt} ms`,
  );

  // 8. Everyone stops; the relay closes the game.
  desk.stop();
  check("the native player leaves", await until(() => host.said("lobby: Desk left (left)"), 30_000), "lobby: Desk left (left)");
  host.stop();
  await until(() => host.exit !== null && desk.exit !== null, 30_000);
  check("both natives stop cleanly", host.exit === 0 && desk.exit === 0, `host ${host.exit}, desk ${desk.exit}`);
  check("the relay closes the game", await until(() => relay.said(`game ${code} closed`), 10_000), relay.lines.slice(-3).join(" | "));
  const report = fs.existsSync(host.report) ? JSON.parse(fs.readFileSync(host.report, "utf8")) : null;
  check(
    "the host's report: the code, all three players, their waves",
    report &&
      report.code === code &&
      JSON.stringify(report.seen) === JSON.stringify(["Native", "Desk", "Browser"]) &&
      report.emotes.some(([who, kind]) => who === 3 && kind === "wave") &&
      report.emotes.some(([who, kind]) => who === 1 && kind === "wave"),
    JSON.stringify(report),
  );
} catch (error) {
  check("runs", false, String(error && error.stack ? error.stack : error));
} finally {
  if (browser) await browser.close().catch(() => {});
  for (const p of [host, desk, relay]) if (p && p.exit === null) p.child.kill("SIGTERM");
  web.kill("SIGTERM");
  fs.writeFileSync(path.join(out, "console.txt"), lines.join("\n") + "\n");
}

const failed = checks.filter((c) => !c.ok);
const summary = [
  `players behind a relay: ${checks.length - failed.length}/${checks.length} checks passed (code ${code})`,
  ...checks.map((c) => `${c.ok ? "ok  " : "FAIL"}  ${c.name}: ${c.detail}`),
  "",
  "relay:",
  ...relay.lines.slice(-20),
  "",
  "host (last lines):",
  ...(host ? host.lines.slice(-30) : []),
  "",
  "native player (last lines):",
  ...(desk ? desk.lines.slice(-15) : []),
  "",
  "browser console (lobby and warnings):",
  ...lines.filter((l) => /lobby:|warn|error/i.test(l)).slice(-60),
];
fs.writeFileSync(path.join(out, "report.txt"), summary.join("\n") + "\n");
await sleep(200);
process.exit(failed.length ? 1 : 0);
