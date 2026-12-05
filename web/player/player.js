// The AUTOMATA web player: loads Pyodide (bundled beside this file), the
// engine's wheel and the game, then runs one frame per animation frame.
//
// `player.json` names the wheel, the game and (optionally) the game's
// `name`; `automata-cli build --target web` writes it. `game` is a zip of an
// exported game folder (game.json, scenes, scripts, assets; what
// `automata-cli stage` writes), unpacked to /game and run with
// `automata.player` as the desktop launchers do; or `main` is a single
// script. Saves and settings live in /data, kept in the browser's
// IndexedDB (Emscripten's IDBFS) and synced after every write.
//
// The game's `game.run()` only starts it (on the web the browser owns the
// loop); this file then calls `automata._core.web_frame(width, height)`
// each frame until it returns false. Between frames it passes the page's input on
// (keys, mouse, pointer lock, touches, gamepads), tells the engine when
// the tab is hidden, and plays the sound the engine mixed through an
// AudioWorklet (audio-worklet.js). A multiplayer game's connections are
// WebSockets this page opens and carries the packets of (see Network).
//
// `?join=ADDRESS` joins that server as the game starts (as the
// AUTOMATA_NET_JOIN environment variable does on desktop), or the game
// with that join code (`?join=ABCD-12`) on the game's relay (`?relay=`
// names another, as AUTOMATA_NET_RELAY does), and `?name=NAME` is the
// player's name there: links that invite to a game.
//
// `window.automata` holds what CI reads: the phase, timings in
// milliseconds since navigation, frame count, errors, input and audio
// counters, and `game` (whatever the game writes there).

import { loadPyodide } from "./pyodide/pyodide.mjs";

const canvas = document.getElementById("canvas");
const status = document.getElementById("status");
const stats = (window.automata = {
  phase: "loading",
  timings: {},
  frames: 0,
  error: null,
  input: { keys: 0, unknownKeys: 0, mouse: 0, touches: 0, wheel: 0, focusLost: 0, resumed: 0, pads: 0 },
  pointer: { wanted: false, locked: false, requests: 0, errors: 0 },
  audio: { state: "off", rate: 0, posted: 0, peak: 0, played: 0, queued: 0, dropped: 0, underruns: 0 },
  storage: { mounted: false, syncs: 0, files: [], error: null },
  net: { opened: 0, open: 0, sent: 0, received: 0, closed: 0, urls: [], errors: [] },
  touchScreen: false,
  game: null,
});

function mark(name) {
  stats.timings[name] = Math.round(performance.now());
}

function fail(error) {
  stats.phase = "error";
  stats.error = String(error && error.message ? error.message : error);
  status.textContent = stats.error;
  status.className = "error";
  console.error(error);
}

// The canvas's drawing buffer follows its CSS size at the screen's pixel
// ratio; the engine draws at that size.
function fitCanvas() {
  const ratio = window.devicePixelRatio || 1;
  const width = Math.max(1, Math.round(canvas.clientWidth * ratio));
  const height = Math.max(1, Math.round(canvas.clientHeight * ratio));
  if (canvas.width !== width || canvas.height !== height) {
    canvas.width = width;
    canvas.height = height;
  }
}

// A page position in canvas (drawing buffer) pixels, as the engine counts.
function canvasPoint(event) {
  const rect = canvas.getBoundingClientRect();
  const sx = rect.width > 0 ? canvas.width / rect.width : 1;
  const sy = rect.height > 0 ? canvas.height / rect.height : 1;
  return [(event.clientX - rect.left) * sx, (event.clientY - rect.top) * sy];
}

// --- Sound ------------------------------------------------------------

const sound = { context: null, node: null };

async function startAudio(rate) {
  stats.audio.rate = rate;
  if (!window.AudioContext || !window.AudioWorkletNode) {
    stats.audio.state = "unsupported";
    return;
  }
  try {
    const context = new AudioContext({ sampleRate: rate, latencyHint: "interactive" });
    await context.audioWorklet.addModule(new URL("audio-worklet.js", import.meta.url).href);
    const node = new AudioWorkletNode(context, "automata-output", {
      numberOfInputs: 0,
      numberOfOutputs: 1,
      outputChannelCount: [2],
    });
    node.connect(context.destination);
    node.port.onmessage = (event) => Object.assign(stats.audio, event.data);
    context.onstatechange = () => (stats.audio.state = context.state);
    sound.context = context;
    sound.node = node;
    stats.audio.state = context.state;
  } catch (error) {
    stats.audio.state = "failed";
    console.warn("automata: no sound:", error);
  }
}

// Browsers start sound only after the player touches the page.
function unlockAudio() {
  if (sound.context && sound.context.state === "suspended" && !document.hidden) {
    sound.context.resume().catch(() => {});
  }
}

// Takes what the engine mixed this frame; plays it while sound runs.
function pumpAudio(core) {
  const proxy = core.web_audio();
  let bytes;
  try {
    bytes = proxy.toJs();
  } finally {
    proxy.destroy();
  }
  if (bytes.byteLength < 8) return;
  const samples = new Float32Array(bytes.byteLength / 4);
  new Uint8Array(samples.buffer).set(bytes);
  let peak = stats.audio.peak;
  for (let i = 0; i < samples.length; i += 1) {
    const v = Math.abs(samples[i]);
    if (v > peak) peak = v;
  }
  stats.audio.peak = peak;
  if (sound.node && sound.context.state === "running") {
    stats.audio.posted += samples.length / 2;
    sound.node.port.postMessage(samples, [samples.buffer]);
  }
}

// --- Input ------------------------------------------------------------

function installInput(pyodide, core) {
  const call = (name) => {
    const fn = core[name];
    return (...args) => {
      try {
        return fn(...args);
      } catch (error) {
        console.warn(`automata: ${name}:`, error);
        return false;
      }
    };
  };
  const key = call("web_key");
  const modifiers = call("web_modifiers");
  const mouseButton = call("web_mouse_button");
  const cursor = call("web_cursor");
  const mouseMotion = call("web_mouse_motion");
  const scroll = call("web_scroll");
  const touch = call("web_touch");
  const focusLost = call("web_focus_lost");
  const resume = call("web_resume");
  const gamepads = core.web_gamepads ? call("web_gamepads") : null;

  let heldModifiers = 0;
  const heldButtons = new Set();
  const modifierBits = (e) => (e.shiftKey ? 1 : 0) | (e.ctrlKey ? 2 : 0) | (e.altKey ? 4 : 0) | (e.metaKey ? 8 : 0);
  const syncModifiers = (e) => {
    const bits = modifierBits(e);
    if (bits !== heldModifiers) {
      heldModifiers = bits;
      modifiers(bits);
    }
  };

  const onKey = (down) => (e) => {
    syncModifiers(e);
    if (down) unlockAudio();
    if (key(e.code, down)) {
      stats.input.keys += 1;
      // The game's keys mustn't scroll the page or move focus, but
      // browser shortcuts (Ctrl/Cmd+…, F5, F11, F12) stay the browser's.
      if (!e.ctrlKey && !e.metaKey && !/^F\d+$/.test(e.code)) e.preventDefault();
      if (down) requestLockIfWanted();
    } else {
      stats.input.unknownKeys += 1;
    }
  };
  window.addEventListener("keydown", onKey(true));
  window.addEventListener("keyup", onKey(false));

  canvas.addEventListener("mousedown", (e) => {
    canvas.focus();
    unlockAudio();
    requestLockIfWanted();
    syncModifiers(e);
    heldButtons.add(e.button);
    mouseButton(e.button, true);
    stats.input.mouse += 1;
    e.preventDefault();
  });
  // Released anywhere (even off the canvas) is released.
  window.addEventListener("mouseup", (e) => {
    if (heldButtons.delete(e.button)) mouseButton(e.button, false);
  });
  window.addEventListener("mousemove", (e) => {
    if (document.pointerLockElement !== canvas) {
      const [x, y] = canvasPoint(e);
      cursor(x, y);
    }
    if (e.movementX || e.movementY) mouseMotion(e.movementX, e.movementY);
  });
  canvas.addEventListener(
    "wheel",
    (e) => {
      e.preventDefault();
      // About one per wheel notch, as desktop mice report: browsers send
      // pixels (≈100 a notch), lines (≈3) or pages. +y is away from you.
      const per = e.deltaMode === 1 ? 1 / 3 : e.deltaMode === 2 ? 1 : 1 / 100;
      scroll(-e.deltaX * per, -e.deltaY * per);
      stats.input.wheel += 1;
    },
    { passive: false },
  );
  canvas.addEventListener("contextmenu", (e) => e.preventDefault());

  // Touches, as pointer events (the mouse stays on the mouse events).
  const phases = { pointerdown: 0, pointermove: 1, pointerup: 2, pointercancel: 3 };
  for (const [type, phase] of Object.entries(phases)) {
    canvas.addEventListener(type, (e) => {
      if (e.pointerType !== "touch" && e.pointerType !== "pen") return;
      // No emulated mouse events after this.
      e.preventDefault();
      if (phase === 0) {
        canvas.focus();
        unlockAudio();
        stats.input.touches += 1;
      }
      const [x, y] = canvasPoint(e);
      touch(e.pointerId, phase, x, y);
    });
  }

  // Leaving the page lets go of everything held; coming back doesn't
  // count the time away as a frame.
  const letGo = () => {
    heldButtons.clear();
    heldModifiers = 0;
    focusLost();
    stats.input.focusLost += 1;
  };
  window.addEventListener("blur", letGo);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      letGo();
      if (sound.context && sound.context.state === "running") sound.context.suspend().catch(() => {});
    } else {
      resume();
      stats.input.resumed += 1;
      unlockAudio();
    }
  });

  // Pointer lock: the browser grants it only while the player has just
  // pressed something, so it's asked for then (and each frame while that
  // lasts), and given back as soon as the game lets go.
  let lockPending = false;
  const requestLock = () => {
    if (lockPending || document.pointerLockElement === canvas || !canvas.requestPointerLock) return;
    lockPending = true;
    stats.pointer.requests += 1;
    const done = () => (lockPending = false);
    const failed = () => {
      lockPending = false;
      stats.pointer.errors += 1;
    };
    try {
      const promise = canvas.requestPointerLock({ unadjustedMovement: true });
      if (promise && promise.then) {
        promise.then(done, () => {
          // No raw mouse here: plain lock.
          const retry = canvas.requestPointerLock();
          if (retry && retry.then) retry.then(done, failed);
          else done();
        });
      } else {
        done();
      }
    } catch {
      failed();
    }
  };
  function requestLockIfWanted() {
    if (stats.pointer.wanted) requestLock();
  }
  document.addEventListener("pointerlockchange", () => {
    lockPending = false;
    stats.pointer.locked = document.pointerLockElement === canvas;
  });
  // (Refusals are counted where the request's promise fails, not on
  // `pointerlockerror`: a browser without raw mouse movement refuses the
  // first try, then locks.)
  const syncPointerLock = () => {
    const wanted = Boolean(core.web_cursor_locked());
    stats.pointer.wanted = wanted;
    const locked = document.pointerLockElement === canvas;
    if (wanted && !locked) {
      const active = navigator.userActivation ? navigator.userActivation.isActive : false;
      if (active) requestLock();
    } else if (!wanted && locked) {
      document.exitPointerLock();
    }
  };

  // Gamepads: polled each frame (the Gamepad API has no change events for
  // buttons), in the standard mapping.
  let padCount = 0;
  const pollGamepads = () => {
    if (!gamepads || !navigator.getGamepads) return;
    const pads = [];
    for (const pad of navigator.getGamepads()) {
      if (!pad || !pad.connected) continue;
      pads.push([
        pad.index,
        pad.id,
        Array.from(pad.buttons, (b) => Boolean(b.pressed || b.value > 0.5)),
        Array.from(pad.axes, Number),
      ]);
    }
    if (pads.length || padCount) {
      const list = pyodide.toPy(pads);
      try {
        gamepads(list);
      } finally {
        list.destroy();
      }
    }
    padCount = pads.length;
    stats.input.pads = padCount;
  };

  return { beforeFrame: pollGamepads, afterFrame: syncPointerLock };
}

// Full screen: browsers allow it only from a click, so the page has a
// button (F11 works too).
function installFullscreen() {
  const button = document.getElementById("fullscreen");
  const root = document.documentElement;
  if (!button || !root.requestFullscreen) return;
  button.hidden = false;
  button.addEventListener("click", () => {
    root.requestFullscreen({ navigationUI: "hide" }).catch(() => {});
    canvas.focus();
  });
}

// --- Network ----------------------------------------------------------

// A server's address as a WebSocket URL: `ws://` and `wss://` URLs as
// they are; a host (and port, else 7777) with this page's kind: an HTTPS
// page (itch.io) may only open `wss://`.
function socketUrl(address) {
  if (/^wss?:\/\//i.test(address)) return address;
  const scheme = location.protocol === "https:" ? "wss" : "ws";
  let host = address;
  if ((host.match(/:/g) || []).length > 1 && !host.startsWith("[")) host = `[${host}]`; // bare IPv6
  if (!/:\d+$/.test(host)) host = `${host}:7777`;
  return `${scheme}://${host}`;
}

// The game's connections: after each frame the engine says which sockets
// to open, what to send and which to close (`web_net_take`, packed as
// `[kind u8][socket u32][length u32][bytes]`); before the next, the page
// hands over what arrived (`web_net_deliver`) and which sockets closed
// (`web_net_closed`). One binary message is one packet.
function installNet(core) {
  const net = stats.net;
  const sockets = new Map();
  const arrived = [];
  const ended = [];
  const text = new TextDecoder();
  const end = (id, reason) => {
    sockets.delete(id);
    ended.push([id, reason]);
    net.closed += 1;
    if (net.errors.length < 20) net.errors.push(reason);
  };
  const open = (id, address) => {
    let url = address;
    try {
      url = socketUrl(address);
      net.urls.push(url);
      const ws = new WebSocket(url);
      ws.binaryType = "arraybuffer";
      const socket = { ws, open: false, waiting: [] };
      sockets.set(id, socket);
      net.opened += 1;
      ws.onopen = () => {
        socket.open = true;
        net.open += 1;
        for (const packet of socket.waiting) ws.send(packet);
        socket.waiting = [];
      };
      ws.onmessage = (event) => {
        if (event.data instanceof ArrayBuffer) arrived.push([id, new Uint8Array(event.data)]);
      };
      // Browsers follow a failed connection's error with a close; not
      // every WebSocket does, so the error already says it.
      ws.onerror = () => {
        if (!socket.open && sockets.get(id) === socket) end(id, `couldn't reach ${url}`);
      };
      ws.onclose = (event) => {
        if (sockets.get(id) !== socket) return; // the game closed it
        if (socket.open) net.open -= 1;
        end(id, socket.open ? `connection closed (${event.code})` : `couldn't reach ${url}`);
      };
    } catch (error) {
      // An HTTPS page may not open ws:// (mixed content): it throws.
      const reason =
        location.protocol === "https:" && /^ws:/i.test(url)
          ? `${url}: an HTTPS page can only reach wss:// servers (see the multiplayer guide)`
          : `${url}: ${error && error.message ? error.message : error}`;
      console.warn("automata:", reason);
      end(id, reason);
    }
  };
  const run = (bytes) => {
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    let at = 0;
    while (at + 9 <= bytes.byteLength) {
      const kind = view.getUint8(at);
      const id = view.getUint32(at + 1, true);
      const length = view.getUint32(at + 5, true);
      const data = bytes.slice(at + 9, at + 9 + length);
      at += 9 + length;
      const socket = sockets.get(id);
      if (kind === 1) {
        open(id, text.decode(data));
      } else if (kind === 2 && socket) {
        net.sent += 1;
        if (socket.open) socket.ws.send(data);
        else if (socket.waiting.length < 64) socket.waiting.push(data);
      } else if (kind === 3 && socket) {
        sockets.delete(id);
        if (socket.open) net.open -= 1;
        socket.ws.close(1000);
      }
    }
  };
  return {
    beforeFrame() {
      for (const [id, packet] of arrived.splice(0)) {
        net.received += 1;
        core.web_net_deliver(id, packet);
      }
      for (const [id, reason] of ended.splice(0)) core.web_net_closed(id, reason);
    },
    afterFrame() {
      const proxy = core.web_net_take();
      let bytes;
      try {
        bytes = proxy.toJs();
      } finally {
        proxy.destroy();
      }
      if (bytes.byteLength) run(bytes);
    },
  };
}

// `?join=`, `?relay=` and `?name=`: the environment the game starts with.
function startEnvironment() {
  const params = new URLSearchParams(location.search);
  const env = {};
  if (params.get("join")) env.AUTOMATA_NET_JOIN = params.get("join");
  if (params.get("relay")) env.AUTOMATA_NET_RELAY = params.get("relay");
  if (params.get("name")) env.AUTOMATA_PLAYER_NAME = params.get("name");
  return env;
}

// --- Saves and settings ----------------------------------------------

// Where games keep saves and settings (automata.script_api.WEB_DATA_DIR).
const DATA_DIR = "/data";

function listFiles(FS, dir, out = []) {
  for (const name of FS.readdir(dir)) {
    if (name === "." || name === "..") continue;
    const path = `${dir}/${name}`;
    if (FS.isDir(FS.stat(path).mode)) listFiles(FS, path, out);
    else out.push(path);
  }
  return out;
}

// Mounts IndexedDB storage at /data and loads what's kept there; returns
// `sync()`, which copies changes back (one at a time, coalescing calls
// made meanwhile). Without IndexedDB (some private windows) saves last
// until the page closes.
async function mountStorage(pyodide) {
  const FS = pyodide.FS;
  const syncfs = (populate) =>
    new Promise((resolve, reject) => FS.syncfs(populate, (error) => (error ? reject(error) : resolve())));
  FS.mkdirTree(DATA_DIR);
  try {
    FS.mount(FS.filesystems.IDBFS, {}, DATA_DIR);
    await syncfs(true);
    stats.storage.mounted = true;
    stats.storage.files = listFiles(FS, DATA_DIR);
  } catch (error) {
    stats.storage.error = String(error);
    console.warn("automata: saves won't outlast this page:", error);
    return () => {};
  }
  let running = null;
  let again = false;
  const sync = () => {
    if (running) {
      again = true;
      return running;
    }
    running = syncfs(false)
      .then(() => {
        stats.storage.syncs += 1;
        stats.storage.files = listFiles(FS, DATA_DIR);
      })
      .catch((error) => {
        stats.storage.error = String(error);
        console.warn("automata: couldn't keep the save:", error);
      })
      .finally(() => {
        running = null;
        if (again) {
          again = false;
          sync();
        }
      });
    return running;
  };
  // Saves are written in the frame they change: sync right after it.
  let timer = 0;
  window.automataStored = () => {
    clearTimeout(timer);
    timer = setTimeout(sync, 50);
  };
  pyodide.runPython(
    "import automata.script_api as _api\nfrom js import automataStored\n" +
      "_api.store_hooks.append(lambda path: automataStored(path))",
  );
  // And before the page goes away or out of sight.
  window.addEventListener("pagehide", sync);
  document.addEventListener("visibilitychange", () => document.hidden && sync());
  return sync;
}

// Whether the game should show its touch controls: on phones and tablets
// (a coarse main pointer), or as `?touch=1` / `?touch=0` says.
function touchScreen() {
  const param = new URLSearchParams(location.search).get("touch");
  if (param === "1" || param === "0") return param === "1";
  return Boolean(window.matchMedia && window.matchMedia("(pointer: coarse)").matches);
}

// --- Start ------------------------------------------------------------

/** Fetches a file beside the page: its bytes, or its text. */
async function download(url, as = "bytes") {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`couldn't load ${url}: ${response.status}`);
  return as === "text" ? response.text() : response.arrayBuffer();
}

async function start() {
  const config = await (await fetch("player.json")).json();
  if (config.name) document.title = config.name;
  // The game downloads while Python starts.
  const game = config.game ? download(config.game) : download(config.main, "text");
  game.catch(() => {}); // handled where it's awaited, not reported twice
  const pyodide = await loadPyodide({
    indexURL: new URL("pyodide/", location.href).href,
    stdout: (line) => console.log(line),
    stderr: (line) => console.warn(line),
  });
  mark("pyodide");
  stats.phase = "engine";
  status.textContent = "Loading the engine…";
  fitCanvas();
  pyodide.canvas.setCanvas3D(canvas);
  await pyodide.loadPackage(new URL(config.wheel, location.href).href);
  mark("engine");

  const core = pyodide.pyimport("automata._core");
  // For CI: the physics determinism check's fingerprint in this browser
  // (web/ci/smoke.mjs compares it with tests/determinism/expected.txt).
  window.automataDeterminism = () => String(core.determinism_check());
  const audioReady = startAudio(core.web_sample_rate());

  await mountStorage(pyodide);
  stats.touchScreen = touchScreen();
  const env = startEnvironment();
  if (stats.touchScreen) env.AUTOMATA_TOUCH_CONTROLS = "1";
  if (Object.keys(env).length) {
    pyodide.globals.set("_automata_env", pyodide.toPy(env));
    pyodide.runPython("import os\nos.environ.update(_automata_env)\ndel _automata_env");
  }

  stats.phase = "game";
  status.textContent = "Starting the game…";
  // Games run as on desktop; `game.run()` returns at once here.
  if (config.game) {
    pyodide.unpackArchive(await game, "zip", { extractDir: "/game" });
    mark("unpacked");
    try {
      const manifest = JSON.parse(pyodide.FS.readFile("/game/game.json", { encoding: "utf8" }));
      if (manifest.name) document.title = manifest.name;
    } catch {
      // automata.player says what's wrong with game.json
    }
    pyodide.runPython("import automata.player\nautomata.player.main(['/game'])");
  } else {
    pyodide.FS.writeFile(config.main, await game);
    pyodide.runPython(`import runpy\nrunpy.run_path(${JSON.stringify(config.main)}, run_name="__main__")`);
  }
  mark("game");
  await audioReady;

  const webFrame = core.web_frame;
  const input = installInput(pyodide, core);
  const net = installNet(core);
  installFullscreen();
  stats.phase = "running";
  status.textContent = "";
  canvas.focus();
  const tick = () => {
    fitCanvas();
    let going;
    try {
      input.beforeFrame();
      net.beforeFrame();
      going = webFrame(canvas.width, canvas.height);
      input.afterFrame();
      net.afterFrame();
      pumpAudio(core);
    } catch (error) {
      fail(error);
      return;
    }
    stats.frames += 1;
    if (stats.frames === 1) mark("first_frame");
    if (going) {
      requestAnimationFrame(tick);
    } else {
      stats.phase = "finished";
      if (document.pointerLockElement === canvas) document.exitPointerLock();
      if (sound.context) sound.context.close().catch(() => {});
    }
  };
  requestAnimationFrame(tick);
}

start().catch(fail);
