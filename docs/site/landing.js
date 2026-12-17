/* AUTOMATA landing page.
 *
 * - The playground: player.py on the left runs the little platformer on the
 *   right. Its numbers are draggable, its commented lines toggle, and the
 *   lines light up as they run. The game logic below mirrors the script line
 *   for line (`step`), with a character controller standing in for Rapier.
 * - The install box: Linux and Windows tabs, picked from the platform.
 * - The hero: Conway's Game of Life as pixel art; the pointer draws cells.
 * - The API index: hovering or focusing a call shows it in a real scene,
 *   developing from a one-bit dither.
 * - Small things: reveals, copy buttons, the dithered footer wordmark.
 *
 * Works without JavaScript (the canvas stays empty and the code still
 * reads), and honours prefers-reduced-motion (the game waits for a click).
 */
(() => {
  "use strict";

  // ---------- the game: the same logic as player.py ----------

  const DEFAULTS = { SPEED: 6.0, JUMP: 9.5, GRAVITY: 20.0 };
  const SPOTS = [[-5.6, 1], [-3.5, 2.9], [0, 4.8], [3.5, 2.9], [-4, 6.7], [4, 6.7], [0, 8.6], [5.6, 1]];
  const SURFACES = [
    { x0: -6, x1: 6, top: 0, ground: true },
    { x0: -5, x1: -2, top: 2 },
    { x0: 2, x1: 5, top: 2 },
    { x0: -1.5, x1: 1.5, top: 3.9 },
    { x0: -5.5, x1: -2.5, top: 5.8 },
    { x0: 2.5, x1: 5.5, top: 5.8 },
    { x0: -1.5, x1: 1.5, top: 7.7 },
  ];
  const HALF = 0.5;   // the player's capsule: centre to feet
  const RADIUS = 0.32;
  const WALL = 6;

  function makeGame(rand = Math.random) {
    return {
      k: { ...DEFAULTS },
      on: { slow: false, sparks: false, sound: false, freeze: false },
      p: { x: -3, y: HALF, vy: 0, vx: 0, grounded: true, coins: 0, face: 1, land: 0 },
      coin: { x: SPOTS[1][0], y: SPOTS[1][1] },
      rand,
      move: 0,
      ran: "if",       // which branch of `if grounded` ran last
      events: [],
    };
  }

  function surfaceUnder(x, feet) {
    let best = null;
    for (const s of SURFACES) {
      if (x < s.x0 - 0.12 || x > s.x1 + 0.12) continue;
      if (feet >= s.top - 0.06 && (!best || s.top > best.top)) best = s;
    }
    return best;
  }

  // One frame of update(player, ctx), then the character controller moves the
  // capsule (one-way platforms, snap to ground) and grounded is read back.
  function step(g, dt, input) {
    const { k, p } = g;
    const move = input.move;                                   // ctx.input.axis("a", "d")
    let vy = p.vy;                                             // player.state.get("vy", 0.0)
    if (p.grounded) {
      vy = input.jump ? k.JUMP : -1.0;
      g.ran = "if";
    } else {
      vy -= k.GRAVITY * dt;
      g.ran = "else";
    }
    p.vy = vy;
    p.vx = move * k.SPEED;
    g.move = move;
    if (move) p.face = Math.sign(move);

    // The controller.
    const ox = p.x, feetOld = p.y - HALF;
    p.x = Math.max(-WALL + RADIUS, Math.min(WALL - RADIUS, p.x + p.vx * dt));
    let ny = p.y + vy * dt;
    const wasGrounded = p.grounded;
    p.grounded = false;
    if (vy <= 0) {
      const feetNew = ny - HALF;
      for (const s of SURFACES) {
        if (p.x < s.x0 - 0.12 || p.x > s.x1 + 0.12) continue;
        if (feetOld >= s.top - 0.06 && feetNew <= s.top + 0.02) {
          ny = s.top + HALF;
          p.grounded = true;
          break;
        }
      }
    }
    if (ny - HALF < 0) { ny = HALF; p.grounded = true; }
    if (p.grounded && !wasGrounded) p.land = 1;
    p.y = ny;
    void ox;

    // coin = ctx.scene["Coin"]; if math.dist(p, c) < 1.0: ...
    const c = g.coin;
    if (Math.hypot(p.x - c.x, p.y - c.y) < 1.0) {
      p.coins += 1;
      g.events.push({ kind: "coin", x: c.x, y: c.y });
      const far = SPOTS.filter((s) => Math.hypot(s[0] - c.x, s[1] - c.y) > 2);
      const [x, y] = far[Math.floor(g.rand() * far.length)];
      g.coin = { x, y };
    }
  }

  // The autopilot: a player who has read the constants. It walks toward the
  // coin, and climbs through the platforms it can reach with this JUMP.
  function autopilot(g, ai) {
    const { p, k, coin } = g;
    const jumpHeight = (k.JUMP * k.JUMP) / (2 * k.GRAVITY);
    let jump = false;
    if (p.grounded) {
      ai.stuck = false;
      const cur = surfaceUnder(p.x, p.y - HALF) || SURFACES[0];
      const goal = SURFACES.filter((s) => coin.x >= s.x0 && coin.x <= s.x1 && s.top <= coin.y - 0.5)
        .sort((a, b) => b.top - a.top)[0] || SURFACES[0];
      ai.goalX = coin.x;
      if (goal === cur) {
        if (coin.y > p.y + 0.7 && Math.abs(coin.x - p.x) < 0.9) jump = true;
      } else if (goal.top < cur.top) {
        // Walk off the nearer edge if the coin is underneath.
        if (coin.x > cur.x0 - 0.4 && coin.x < cur.x1 + 0.4) {
          ai.goalX = coin.x - cur.x0 < cur.x1 - coin.x ? cur.x0 - 0.6 : cur.x1 + 0.6;
        }
      } else if (goal.top > cur.top) {
        const reach = (s) => s.top > cur.top && s.top - cur.top < jumpHeight - 0.08;
        let next = reach(goal) ? goal : null;
        if (!next) {
          next = SURFACES.filter((s) => reach(s) && s.top < goal.top)
            .sort((a, b) => b.top - a.top || Math.abs((a.x0 + a.x1) / 2 - coin.x) - Math.abs((b.x0 + b.x1) / 2 - coin.x))[0];
        }
        if (next) {
          ai.goalX = Math.max(next.x0 + 0.6, Math.min(next.x1 - 0.6, p.x));
          const takeoff = k.SPEED * (k.JUMP / k.GRAVITY) * 0.55 + 0.3;
          const dir = Math.sign(ai.goalX - p.x);
          const atEdge = !cur.ground && ((dir > 0 && p.x > cur.x1 - 0.25) || (dir < 0 && p.x < cur.x0 + 0.25));
          if (Math.abs(p.x - ai.goalX) < takeoff || atEdge) jump = true;
        } else {
          ai.stuck = true;   // out of reach with this JUMP: it tries anyway
          if (Math.abs(coin.x - p.x) < 0.9) jump = true;
        }
      }
      // A beat on the ground before each jump reads better than a pogo stick.
      if (jump) {
        ai.wait = (ai.wait || 0) + 1;
        if (ai.wait < 4) return { move: 0, jump: false };
        ai.wait = 0;
      }
    }
    // Falling toward a lower coin: steer for it.
    if (p.grounded) ai.from = p.y - HALF;
    else if (p.vy < 0 && coin.y < p.y - 0.6 && p.y - HALF < ai.from - 0.3) ai.goalX = coin.x;
    const dx = ai.goalX - p.x;
    // Like a gamepad stick: full tilt far away, easing off near the goal.
    const move = Math.abs(dx) > 0.05 ? Math.max(-1, Math.min(1, dx / (k.SPEED * 0.08))) : 0;
    return { move, jump };
  }

  if (typeof module !== "undefined" && module.exports) {
    module.exports = { makeGame, step, autopilot, DEFAULTS, SPOTS };
    return;
  }

  // ---------- page ----------

  const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
  const $ = (s, el = document) => el.querySelector(s);
  const $$ = (s, el = document) => [...el.querySelectorAll(s)];
  const D = window.Dither;

  // Reveals.
  const rises = $$(".rise");
  if ("IntersectionObserver" in window && !reduced) {
    const io = new IntersectionObserver((entries) => {
      for (const e of entries) if (e.isIntersecting) { e.target.classList.add("in"); io.unobserve(e.target); }
    }, { rootMargin: "0px 0px -8% 0px" });
    rises.forEach((el) => io.observe(el));
  } else {
    rises.forEach((el) => el.classList.add("in"));
  }

  // Copy buttons: drop prompts and join "\"-continued lines.
  const plain = (pre) => pre.innerText.split("\n")
    .map((l) => l.replace(/^(\$|PS>) /, "")).join("\n").replace(/\\\n\s+/g, "").trim();
  function copier(button, source) {
    button?.addEventListener("click", async () => {
      try { await navigator.clipboard.writeText(plain(source())); button.textContent = "Copied"; button.classList.add("ok"); }
      catch { button.textContent = "Select and copy"; }
      setTimeout(() => { button.textContent = "Copy"; button.classList.remove("ok"); }, 1600);
    });
  }
  copier($("#copy"), () => $("#cmds"));

  // ---------- install: Linux / Windows tabs, preselected from the platform ----------
  const tabs = $$('#install [role="tab"]');
  function choose(tab, focus) {
    for (const t of tabs) {
      const on = t === tab;
      t.setAttribute("aria-selected", String(on));
      t.tabIndex = on ? 0 : -1;
      $("#" + t.getAttribute("aria-controls")).hidden = !on;
    }
    if (focus) tab.focus();
  }
  tabs.forEach((t, i) => {
    t.addEventListener("click", () => choose(t));
    t.addEventListener("keydown", (e) => {
      const d = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
      if (d) { e.preventDefault(); choose(tabs[(i + d + tabs.length) % tabs.length], true); }
    });
  });
  const platform = (navigator.userAgentData?.platform || navigator.platform || navigator.userAgent || "").toLowerCase();
  if (/win/.test(platform)) choose($("#tab-windows"));
  if (/mac/.test(platform) && !/iphone|ipad/.test(platform)) $("#install")?.classList.add("is-mac");
  copier($("#copy-install"), () => $('#install [role="tabpanel"]:not([hidden]) pre'));

  // ---------- the hero: Conway's Game of Life, as pixel art ----------
  // B3/S23 on a torus of 6 px cells. Newborn cells are rust, the living are
  // ink, and the dead leave a Bayer-dithered trail that fades out. The
  // pointer draws cells; a click drops a glider. A still soup when motion
  // is reduced, and paused off screen.
  const art = $("#hero-art");
  if (art) life(art, $("#life"));
  function life(box, cv) {
    const CELL = 6, RUST = "#d9622b", INKC = "#f2f0eb", TRAIL = "#5a5852", FADE = 10;
    const c = cv.getContext("2d");
    const bay = D ? D.bayer : (x, y) => ((x * 7 + y * 13) % 16) / 16;
    const genEl = $("#gen");
    let cols = 0, rows = 0, cur, next, born, dead, gen = 0, dpr = 1, timer = 0, visible = true, quiet = 0, lastPop = 0;
    const at = (x, y) => ((y + rows) % rows) * cols + ((x + cols) % cols);
    function size() {
      const r = box.getBoundingClientRect();
      dpr = Math.min(2, devicePixelRatio || 1);
      cv.width = Math.round(r.width * dpr); cv.height = Math.round(r.height * dpr);
      const nc = Math.max(8, Math.floor(r.width / CELL)), nr = Math.max(8, Math.floor(r.height / CELL));
      if (nc === cols && nr === rows) { draw(); return; }
      const old = cur, oc = cols, or = rows;
      cols = nc; rows = nr;
      cur = new Uint8Array(cols * rows); next = new Uint8Array(cols * rows);
      born = new Uint8Array(cols * rows); dead = new Uint8Array(cols * rows).fill(255);
      if (old) { for (let y = 0; y < Math.min(or, rows); y++) for (let x = 0; x < Math.min(oc, cols); x++) cur[y * cols + x] = old[y * oc + x]; }
      else soup(0.2);
      draw();
    }
    function soup(p) {
      for (let i = 0; i < cur.length; i++) if (Math.random() < p) { cur[i] = 1; born[i] = 1; }
    }
    const GLIDER = [[1, 0], [2, 1], [0, 2], [1, 2], [2, 2]];
    function glider(cx, cy) {
      const fx = Math.random() < 0.5 ? 1 : -1, fy = Math.random() < 0.5 ? 1 : -1;
      for (const [x, y] of GLIDER) { const i = at(cx + (x - 1) * fx, cy + (y - 1) * fy); cur[i] = 1; born[i] = 1; dead[i] = 255; }
    }
    function step() {
      let pop = 0;
      for (let y = 0; y < rows; y++) {
        const up = ((y + rows - 1) % rows) * cols, mid = y * cols, dn = ((y + 1) % rows) * cols;
        for (let x = 0; x < cols; x++) {
          const l = (x + cols - 1) % cols, r = (x + 1) % cols;
          const n = cur[up + l] + cur[up + x] + cur[up + r] + cur[mid + l] + cur[mid + r] + cur[dn + l] + cur[dn + x] + cur[dn + r];
          const i = mid + x, was = cur[i];
          const live = n === 3 || (was && n === 2) ? 1 : 0;
          next[i] = live;
          born[i] = live && !was ? 1 : 0;
          if (was && !live) dead[i] = 0; else if (!live && dead[i] < 255) dead[i]++;
          pop += live;
        }
      }
      [cur, next] = [next, cur];
      gen++;
      // Keep it alive: when the population settles, gliders fly in.
      quiet = Math.abs(pop - lastPop) < cols * rows * 0.002 ? quiet + 1 : 0;
      lastPop = pop;
      if (quiet > 40 || pop < cols * rows * 0.03) { for (let k = 0; k < 4; k++) glider((Math.random() * cols) | 0, (Math.random() * rows) | 0); quiet = 0; }
    }
    function draw() {
      c.setTransform(1, 0, 0, 1, 0, 0);
      c.fillStyle = "#000"; c.fillRect(0, 0, cv.width, cv.height);
      const s = CELL * dpr, g = Math.max(1, Math.round(dpr)), q = Math.max(1, Math.round(2 * dpr));
      c.fillStyle = TRAIL;
      for (let i = 0; i < cur.length; i++) {
        const a = dead[i];
        if (cur[i] || a >= FADE) continue;
        const x = i % cols, y = (i / cols) | 0;
        if ((1 - a / FADE) * 0.85 > bay(x, y)) c.fillRect(Math.round(x * s + s / 2 - q / 2), Math.round(y * s + s / 2 - q / 2), q, q);
      }
      c.fillStyle = INKC;
      for (let i = 0; i < cur.length; i++) if (cur[i] && !born[i]) c.fillRect(Math.round((i % cols) * s), Math.round(((i / cols) | 0) * s), Math.round(s) - g, Math.round(s) - g);
      c.fillStyle = RUST;
      for (let i = 0; i < cur.length; i++) if (cur[i] && born[i]) c.fillRect(Math.round((i % cols) * s), Math.round(((i / cols) | 0) * s), Math.round(s) - g, Math.round(s) - g);
      if (genEl) genEl.textContent = "gen " + String(gen).padStart(4, "0");
    }
    function tick() {
      timer = 0;
      if (!visible || document.hidden || reduced) return;
      step(); draw();
      timer = setTimeout(() => requestAnimationFrame(tick), 1000 / 12);
    }
    const kick = () => { if (!timer && visible && !document.hidden && !reduced) timer = setTimeout(tick, 0); };
    // Drawing.
    const cellAt = (e) => { const r = box.getBoundingClientRect(); return [Math.floor((e.clientX - r.left) / CELL), Math.floor((e.clientY - r.top) / CELL)]; };
    let lastPaint = null;
    box.addEventListener("pointermove", (e) => {
      const [x, y] = cellAt(e);
      if (lastPaint && lastPaint[0] === x && lastPaint[1] === y) return;
      lastPaint = [x, y];
      for (let k = 0; k < 3; k++) { const i = at(x + ((Math.random() * 3) | 0) - 1, y + ((Math.random() * 3) | 0) - 1); cur[i] = 1; born[i] = 1; }
      if (reduced) draw();
    });
    box.addEventListener("click", (e) => { const [x, y] = cellAt(e); glider(x, y); draw(); });
    if ("ResizeObserver" in window) new ResizeObserver(size).observe(box); else addEventListener("resize", size);
    if ("IntersectionObserver" in window) new IntersectionObserver(([e]) => { visible = e.isIntersecting; kick(); }).observe(box);
    document.addEventListener("visibilitychange", kick);
    size();
    if (reduced) { for (let k = 0; k < 30; k++) step(); draw(); $("#art-hint").textContent = "click to drop a glider"; }
    else if (matchMedia("(hover: none)").matches) $("#art-hint").textContent = "tap to drop a glider";
    kick();
  }

  // ---------- the API index: each switch develops from a dither ----------
  const calls = $$("#calls button");
  const figure = $("#callshot");
  const shotFrame = figure && $(".frame", figure);
  const veil = shotFrame && document.createElement("canvas");
  if (veil) { veil.setAttribute("aria-hidden", "true"); shotFrame.appendChild(veil); }
  let current = calls.find((b) => b.getAttribute("aria-pressed") === "true");
  function pick(btn) {
    if (btn === current) return;
    current = btn;
    for (const b of calls) b.setAttribute("aria-pressed", String(b === btn));
    const img = $$("img", figure).find((i) => i.dataset.name === btn.dataset.img);
    for (const i of $$("img", figure)) i.classList.toggle("on", i === img);
    const cap = $("#callcap");
    if (cap) cap.innerHTML = btn.querySelector(".what").innerHTML;
    const num = $("#callnum");
    if (num) num.textContent = `${btn.querySelector(".i").textContent} / ${String(calls.length).padStart(2, "0")}`;
    if (D && veil && img) D.reveal(veil, img, { hold: 60, duration: 420 });
  }
  for (const b of calls) {
    b.addEventListener("click", () => pick(b));
    b.addEventListener("focus", () => pick(b));
    b.addEventListener("pointerenter", (e) => { if (e.pointerType === "mouse") pick(b); });
  }

  // Oberon's screenshot develops as it scrolls in.
  const shot = $("#oberon-img");
  if (D && shot) D.develop(shot, { pixel: 2, hold: 150, duration: 1000 });

  // ---------- the footer wordmark, dithered at two CSS pixels a dot ----------
  const mark = $("#wordmark");
  if (D && mark) {
    const canvas = $("canvas", mark);
    let lastW = 0;
    const drawMark = () => {
      const w = Math.round(mark.clientWidth / 2);
      if (!w || w === lastW) return;
      lastW = w;
      canvas.width = w;
      D.wordmark(canvas, "AUTOMATA");
      mark.classList.add("drawn");
    };
    (document.fonts ? document.fonts.ready : Promise.resolve()).then(drawMark);
    if ("ResizeObserver" in window) new ResizeObserver(drawMark).observe(mark);
  }

  // ---------- the playground ----------
  const canvas = $("#game");
  if (!canvas) return;
  const ctx2d = canvas.getContext("2d");
  const game = makeGame();
  const ai = { goalX: 0, from: 0 };
  const lines = Object.fromEntries($$("#code [data-l]").map((el) => [el.dataset.l, el]));
  const ghosts = Object.fromEntries($$("#code [data-ghost]").map((el) => [el.dataset.ghost, el]));
  const status = $("#status");
  const driver = $("#driver");
  const coinsEl = $("#coins");
  const scaleEl = $("#scale");
  const reachEl = $("#reach");
  const INK = "#f2f0eb", RUST = "#d9622b";
  const bayer = D ? D.bayer : () => 0.5;

  // Status line: "Reloaded player.py", like Oberon's Console.
  let statusTimer = 0;
  function reloaded() {
    if (!status) return;
    status.textContent = "Reloaded player.py";
    status.classList.add("flash");
    clearTimeout(statusTimer);
    statusTimer = setTimeout(() => { status.textContent = "Playing"; status.classList.remove("flash"); }, 1400);
  }

  // Draggable numbers.
  const nums = $$("#code .num");
  for (const el of nums) {
    const key = el.dataset.k;
    const min = +el.dataset.min, max = +el.dataset.max, stepBy = +el.dataset.step, dec = +el.dataset.dec;
    const set = (v) => {
      v = Math.max(min, Math.min(max, Math.round(v / stepBy) * stepBy));
      game.k[key] = v;
      el.textContent = v.toFixed(dec);
      el.setAttribute("aria-valuenow", v.toFixed(dec));
      reloaded();
    };
    el.setAttribute("role", "slider");
    el.setAttribute("aria-valuemin", String(min));
    el.setAttribute("aria-valuemax", String(max));
    el.setAttribute("aria-valuenow", el.textContent);
    let drag = null;
    el.addEventListener("pointerdown", (e) => {
      e.preventDefault();
      el.setPointerCapture(e.pointerId);
      drag = { x: e.clientX, v: game.k[key] };
      el.classList.add("drag");
      document.body.classList.add("scrubbing");
    });
    el.addEventListener("pointermove", (e) => { if (drag) set(drag.v + ((e.clientX - drag.x) / 240) * (max - min)); });
    const end = () => { drag = null; el.classList.remove("drag"); document.body.classList.remove("scrubbing"); };
    el.addEventListener("pointerup", end);
    el.addEventListener("pointercancel", end);
    el.addEventListener("keydown", (e) => {
      const d = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1 }[e.key];
      if (d) { e.preventDefault(); set(game.k[key] + d * stepBy * (e.shiftKey ? 10 : 1)); }
    });
  }

  // Commented lines: click the # to switch them on.
  const toggles = $$("#code .hash");
  for (const b of toggles) {
    b.addEventListener("click", () => {
      const on = b.getAttribute("aria-pressed") !== "true";
      b.setAttribute("aria-pressed", String(on));
      b.setAttribute("aria-label", b.getAttribute("aria-label").replace(on ? "Uncomment" : "Comment out", on ? "Comment out" : "Uncomment"));
      b.closest(".ln").classList.toggle("off", !on);
      game.on[b.dataset.t] = on;
      if (on && b.dataset.t === "sound") audio();
      reloaded();
      wake();
    });
  }

  $("#reset")?.addEventListener("click", () => {
    for (const el of nums) {
      game.k[el.dataset.k] = DEFAULTS[el.dataset.k];
      el.textContent = DEFAULTS[el.dataset.k].toFixed(+el.dataset.dec);
      el.setAttribute("aria-valuenow", el.textContent);
    }
    for (const b of toggles) {
      b.setAttribute("aria-pressed", "false");
      b.setAttribute("aria-label", b.getAttribute("aria-label").replace("Comment out", "Uncomment"));
      b.closest(".ln").classList.add("off");
      game.on[b.dataset.t] = false;
    }
    reloaded();
  });

  // ctx.audio.play("assets/coin.wav"): a two-note blip, only after a click.
  let ac = null;
  function audio() {
    try { ac = ac || new (window.AudioContext || window.webkitAudioContext)(); ac.resume(); } catch { ac = null; }
  }
  function blip() {
    if (!ac) return;
    const t = ac.currentTime;
    for (const [f, dt] of [[988, 0], [1319, 0.07]]) {
      const o = ac.createOscillator(), g = ac.createGain();
      o.type = "square";
      o.frequency.value = f;
      g.gain.setValueAtTime(0.0001, t + dt);
      g.gain.exponentialRampToValueAtTime(0.06, t + dt + 0.01);
      g.gain.exponentialRampToValueAtTime(0.0001, t + dt + 0.16);
      o.connect(g).connect(ac.destination);
      o.start(t + dt);
      o.stop(t + dt + 0.18);
    }
  }

  // Keyboard: only while the game has focus, so the page still scrolls.
  const keys = new Set();
  let jumpQueued = false, manualUntil = 0;
  const LEFT = ["a", "arrowleft"], RIGHT = ["d", "arrowright"], JUMPK = [" ", "w", "arrowup"];
  canvas.addEventListener("keydown", (e) => {
    const key = e.key.toLowerCase();
    if (![...LEFT, ...RIGHT, ...JUMPK].includes(key)) return;
    e.preventDefault();
    if (JUMPK.includes(key) && !keys.has(key)) jumpQueued = true;
    keys.add(key);
    manualUntil = performance.now() + 3500;
    wake();
  });
  canvas.addEventListener("keyup", (e) => keys.delete(e.key.toLowerCase()));
  canvas.addEventListener("blur", () => keys.clear());
  canvas.addEventListener("pointerdown", () => {
    canvas.focus();
    // A tap on a touch screen jumps.
    jumpQueued = true;
    manualUntil = performance.now() + 3500;
    wake();
  });

  // ---------- drawing: pixel art on a grid of P CSS pixels ----------
  const P = 3;
  let W = 0, H = 0, dpr = 1, layer = null, slowTile = null;
  const view = { s: 30, ox: 0, oy: 0 };
  function resize() {
    const r = canvas.getBoundingClientRect();
    dpr = Math.min(2, devicePixelRatio || 1);
    W = r.width; H = r.height;
    canvas.width = Math.round(W * dpr);
    canvas.height = Math.round(H * dpr);
    // Fit 12.8 m across, or 10.6 m up, whichever is tighter.
    view.s = Math.min(W / 12.8, H / 10.6);
    view.ox = W / 2;
    view.oy = H - Math.max(view.s * 0.8, (H - view.s * 9.6) / 2);
    layer = buildLayer();
    draw();
  }
  const X = (x) => view.ox + x * view.s;
  const Y = (y) => view.oy - y * view.s;
  const cell = (v) => Math.floor(v / P);
  // Fills the cells of a box where `density(cx, cy)` beats the Bayer threshold.
  function dither(c, x0, y0, x1, y1, density) {
    for (let cy = cell(y0); cy <= cell(y1 - 0.01); cy++) {
      for (let cx = cell(x0); cx <= cell(x1 - 0.01); cx++) {
        if (density(cx, cy) > bayer(cx, cy)) c.fillRect(cx * P, cy * P, P, P);
      }
    }
  }
  function dot(c, x, y) { c.fillRect(cell(x) * P, cell(y) * P, P, P); }
  function line(c, x0, y0, x1, y1) {
    const n = Math.max(1, Math.ceil(Math.hypot(x1 - x0, y1 - y0) / P));
    for (let i = 0; i <= n; i++) dot(c, x0 + ((x1 - x0) * i) / n, y0 + ((y1 - y0) * i) / n);
  }

  // The still part, drawn once per size: the metre grid, the walls and the platforms.
  function buildLayer() {
    const off = document.createElement("canvas");
    off.width = canvas.width; off.height = canvas.height;
    const c = off.getContext("2d");
    c.setTransform(dpr, 0, 0, dpr, 0, 0);
    const s = view.s, ground = Y(0);
    // Metre dots, like Oberon's scene view; the origin column in ink.
    for (let gx = -20; gx <= 20; gx++) {
      for (let gy = 1; gy <= 24; gy++) {
        const x = X(gx), y = Y(gy);
        if (x < 0 || x > W || y < 0) continue;
        c.fillStyle = gx === 0 ? "rgba(242,240,235,.38)" : "rgba(242,240,235,.16)";
        dot(c, x, y);
      }
    }
    // The walls: a sparse dither.
    c.fillStyle = "rgba(242,240,235,.5)";
    dither(c, 0, 0, X(-WALL), ground, () => 0.07);
    dither(c, X(WALL), 0, W, ground, () => 0.07);
    // Platforms: a lit top face (in perspective), an ink edge, a front face fading down.
    const dx = s * 0.34, dy = s * 0.22;
    for (const p of SURFACES) {
      const x0 = p.ground ? 0 : X(p.x0), x1 = p.ground ? W : X(p.x1), y0 = Y(p.top);
      const h = p.ground ? H - y0 : s * 0.42;
      if (!p.ground) {
        c.fillStyle = INK;
        dither(c, x0, y0 - dy, x1 + dx, y0, (cx, cy) => {
          const py = cy * P + P / 2, px = cx * P + P / 2, k = (y0 - py) / dy;
          const left = x0 + dx * k, right = x1 + dx * k;
          return px >= left && px <= right ? 0.22 + 0.1 * (1 - k) : 0;
        });
      }
      c.fillStyle = INK;
      dither(c, x0, y0 + P, x1, y0 + h, (cx, cy) => {
        const k = (cy * P - y0) / (p.ground ? s * 3 : h);
        return p.ground ? 0.45 * Math.pow(Math.max(0, 1 - k), 2) : 0.5 - 0.3 * k;
      });
      for (let x = cell(x0) * P; x < x1; x += P) c.fillRect(x, cell(y0) * P, P, P);
    }
    // One sixteenth of rust, for time.scale.
    slowTile = document.createElement("canvas");
    slowTile.width = slowTile.height = Math.round(4 * P * dpr);
    const t = slowTile.getContext("2d");
    t.fillStyle = "rgba(217,98,43,.45)";
    t.fillRect(0, 0, Math.round(P * dpr), Math.round(P * dpr));
    return off;
  }

  // Effects.
  const sparks = [];
  let flash = 0, freezeLeft = 0, landPuffs = [];
  function burst(x, y) {
    for (let i = 0; i < 26; i++) {
      const a = Math.random() * Math.PI * 2, v = 2 + Math.random() * 6;
      sparks.push({ x, y, vx: Math.cos(a) * v, vy: Math.sin(a) * v + 2, life: 0.5 + Math.random() * 0.5, t: 0 });
    }
  }

  function draw(t = 0) {
    const c = ctx2d;
    c.setTransform(1, 0, 0, 1, 0, 0);
    c.clearRect(0, 0, canvas.width, canvas.height);
    if (layer) c.drawImage(layer, 0, 0);
    c.setTransform(dpr, 0, 0, dpr, 0, 0);
    const s = view.s;
    c.font = '11px "Departure Mono", monospace';
    c.textBaseline = "alphabetic";

    // The coin: a rust disc that spins, with a dithered core.
    const coin = game.coin;
    const bob = Math.sin(t * 3 + coin.x) * 0.12;
    const cx = X(coin.x), cy = Y(coin.y + bob);
    const r = s * 0.3, rx = Math.max(P * 0.75, r * Math.abs(Math.cos(t * 2.6)));
    c.fillStyle = RUST;
    dither(c, cx - rx, cy - r, cx + rx + P, cy + r + P, (gx, gy) => {
      const u = (gx * P + P / 2 - cx) / rx, v = (gy * P + P / 2 - cy) / r;
      const d = u * u + v * v;
      return d > 1 ? 0 : 1.15 - d * 0.6 - (u + v) * 0.12;
    });
    // Its pickup radius, math.dist(p, c) < 1.0, as dotted pixels.
    c.fillStyle = "rgba(217,98,43,.45)";
    const steps = Math.max(12, Math.round((Math.PI * 2 * s) / (P * 3)));
    for (let i = 0; i < steps; i += 1) {
      const a = (i / steps) * Math.PI * 2 + t * 0.4;
      dot(c, cx + Math.cos(a) * s, cy + Math.sin(a) * s);
    }
    c.fillStyle = RUST;
    c.fillText("Coin", Math.round(cx + s * 0.5), Math.round(cy - s * 0.5));

    // The player: an ink capsule, shaded away from where it faces.
    const p = game.p;
    const squash = 1 - p.land * 0.18;
    const pw = RADIUS * 2 * s * (2 - squash), ph = HALF * 2 * s * squash;
    const px = X(p.x), feet = Y(p.y - HALF);
    const left = px - pw / 2, top = feet - ph;
    c.fillStyle = INK;
    dither(c, left, top, left + pw, feet, (gx, gy) => {
      const u = (gx * P + P / 2 - left) / pw, v = (gy * P + P / 2 - top) / ph;
      // Round the corners off.
      const ex = Math.max(0, Math.abs(u - 0.5) - 0.2) / 0.3, ey = Math.max(0, Math.abs(v - 0.5) - 0.35) / 0.15;
      if (ex * ex + ey * ey > 1) return 0;
      const side = p.face > 0 ? 1 - u : u;
      return side > 0.72 ? 0.55 : 1.01;
    });
    c.fillStyle = "#000";
    dot(c, px + p.face * pw * 0.2, feet - ph * 0.72);
    if (p.grounded) {
      c.fillStyle = RUST;
      for (let x = px - pw * 0.4; x <= px + pw * 0.4; x += P) dot(c, x, feet + P);
    }
    // character_velocity, drawn as a pixel arrow.
    const vx = p.vx * 0.09 * s, vy = -p.vy * 0.09 * s;
    const ax = px, ay = feet - ph / 2;
    if (Math.hypot(vx, vy) > 6) {
      c.fillStyle = RUST;
      line(c, ax, ay, ax + vx, ay + vy);
      const a = Math.atan2(vy, vx), k = P * 2.4;
      line(c, ax + vx, ay + vy, ax + vx - Math.cos(a - 0.7) * k, ay + vy - Math.sin(a - 0.7) * k);
      line(c, ax + vx, ay + vy, ax + vx - Math.cos(a + 0.7) * k, ay + vy - Math.sin(a + 0.7) * k);
    }
    c.fillStyle = "rgba(242,240,235,.7)";
    c.fillText("Player", Math.round(left), Math.round(top - s * 0.3));

    // Sparks and landing puffs.
    for (const k of sparks) {
      const a = 1 - k.t / k.life;
      c.fillStyle = a > 0.5 ? INK : RUST;
      if (a > bayer(cell(X(k.x)), cell(Y(k.y))) * 0.8) dot(c, X(k.x), Y(k.y));
    }
    for (const d of landPuffs) {
      const a = 1 - d.t / 0.3;
      c.fillStyle = `rgba(242,240,235,${a * 0.6})`;
      for (const side of [-1, 1]) {
        for (let k = 0.3 + d.t * 3; k < 0.6 + d.t * 4; k += P / s) dot(c, X(d.x) + side * s * k, Y(d.y) - P);
      }
    }

    // Slow motion and hit-stop.
    if (game.on.slow && slowTile) {
      c.setTransform(1, 0, 0, 1, 0, 0);
      c.fillStyle = c.createPattern(slowTile, "repeat");
      c.fillRect(0, 0, canvas.width, canvas.height);
      c.setTransform(dpr, 0, 0, dpr, 0, 0);
    }
    if (flash > 0) { c.fillStyle = `rgba(242,240,235,${flash * 0.14})`; c.fillRect(0, 0, W, H); }
  }

  // Live values next to the code, like a debugger, ten times a second.
  let lastGhost = 0, lastRan = "", hitTimer = 0;
  const fmt = (v) => (Math.abs(v) < 0.005 ? "0.0" : v.toFixed(2).replace(/0$/, ""));
  function annotate(now) {
    if (game.ran !== lastRan) {
      lines.jump?.classList.toggle("run", game.ran === "if");
      lines.fall?.classList.toggle("run", game.ran === "else");
      lastRan = game.ran;
    }
    if (now - lastGhost < 100) return;
    lastGhost = now;
    const set = (k, v) => { if (ghosts[k] && ghosts[k].textContent !== v) ghosts[k].textContent = v; };
    set("move", `# ${fmt(game.move)}`);
    set("grounded", `# ${game.p.grounded ? "True" : "False"}`);
    set("vy", `# ${fmt(game.p.vy)}`);
    set("coins", `# ${game.p.coins}`);
    if (coinsEl) coinsEl.textContent = String(game.p.coins);
    if (driver) {
      const manual = now < manualUntil;
      driver.textContent = manual ? "You" : "Autopilot";
      driver.classList.toggle("you", manual);
    }
    if (scaleEl) scaleEl.hidden = !game.on.slow;
    if (reachEl) reachEl.hidden = !(ai.stuck && now >= manualUntil);
  }

  function onCoin(ev) {
    lines.pickup?.classList.add("hit");
    const flashLines = ["sparks", "sound", "freeze"].filter((k) => game.on[k]);
    for (const k of flashLines) lines[k]?.classList.add("hit");
    clearTimeout(hitTimer);
    hitTimer = setTimeout(() => $$("#code .hit").forEach((el) => el.classList.remove("hit")), 450);
    if (game.on.sparks) burst(ev.x, ev.y);
    if (game.on.sound) blip();
    if (game.on.freeze) { freezeLeft = 0.06; flash = 1; }
  }

  // The loop: fixed 1/60 s steps of game time, paused off screen.
  const FIXED = 1 / 60;
  let acc = 0, last = 0, t = 0, running = false, visible = true, raf = 0, started = !reduced;
  function frame(now) {
    raf = 0;
    if (!running) return;
    const real = Math.min(0.05, last ? (now - last) / 1000 : FIXED);
    last = now;
    if (freezeLeft > 0) {
      freezeLeft -= real;
    } else {
      acc += real * (game.on.slow ? 0.3 : 1);
      while (acc >= FIXED) {
        acc -= FIXED;
        t += FIXED;
        let input;
        if (performance.now() < manualUntil) {
          const l = LEFT.some((k) => keys.has(k)), r = RIGHT.some((k) => keys.has(k));
          input = { move: (r ? 1 : 0) - (l ? 1 : 0), jump: jumpQueued };
          jumpQueued = false;
        } else {
          input = autopilot(game, ai);
          jumpQueued = false;
        }
        step(game, FIXED, input);
        for (const ev of game.events.splice(0)) onCoin(ev);
        if (game.p.land >= 1) landPuffs.push({ x: game.p.x, y: game.p.y - HALF, t: 0 });
        game.p.land = Math.max(0, game.p.land - FIXED * 6);
        for (const k of sparks) { k.t += FIXED; k.x += k.vx * FIXED; k.y += k.vy * FIXED; k.vy -= 14 * FIXED; }
        for (let i = sparks.length - 1; i >= 0; i--) if (sparks[i].t > sparks[i].life) sparks.splice(i, 1);
        for (const d of landPuffs) d.t += FIXED;
        landPuffs = landPuffs.filter((d) => d.t < 0.3);
      }
    }
    flash = Math.max(0, flash - real * 6);
    draw(t);
    annotate(now);
    raf = requestAnimationFrame(frame);
  }
  function play() {
    const should = visible && started && !document.hidden;
    if (should && !running) { running = true; last = 0; raf = raf || requestAnimationFrame(frame); }
    if (!should) running = false;
  }
  function wake() { if (!started) { started = true; $("#ide")?.classList.remove("waiting"); } play(); }

  if (reduced) $("#ide")?.classList.add("waiting");
  $("#start-game")?.addEventListener("click", () => { canvas.focus(); wake(); });
  if ("IntersectionObserver" in window) {
    new IntersectionObserver((e) => { visible = e[0].isIntersecting; play(); }).observe(canvas);
  }
  document.addEventListener("visibilitychange", play);
  if ("ResizeObserver" in window) new ResizeObserver(resize).observe(canvas);
  else addEventListener("resize", resize);
  resize();
  annotate(performance.now());
  document.fonts?.ready.then(() => draw(t));
  play();
})();
