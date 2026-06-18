"use strict";

// ---- the frame: a sample app where every beam is an import ----

/** Rows from the ground up. Each module rests on the ones it imports. */
const ROWS = [
  { spread: 0.74, modules: { config: [], log: [], money: [] } },
  { spread: 0.8, modules: { http: ["config", "log"], db: ["config", "log"], cache: ["log"], pricing: ["money"] } },
  { spread: 0.8, modules: { mail: ["http"], users: ["db"], catalog: ["db", "cache", "pricing"], orders: ["cache", "pricing"] } },
  { spread: 0.74, modules: { account: ["mail", "users"], search: ["catalog"], cart: ["catalog", "orders"] } },
  { spread: 0.56, modules: { admin: ["account", "users"], web: ["account", "search", "cart"], jobs: ["orders", "cart"] } },
];

const NS = "http://www.w3.org/2000/svg";
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const frame = document.getElementById("frame");
const status = document.getElementById("status");
const restore = document.getElementById("restore");
const intro = status.textContent;

let plates = new Map();
let beams = [];
let floor = 0;
let pulled = null;
let running = 0;

function svg(tag, attributes, parent) {
  const node = document.createElementNS(NS, tag);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
  parent?.append(node);
  return node;
}

/** Everything that rests on `name`, directly or through something else. */
function above(name) {
  const found = new Set();
  const queue = [name];
  while (queue.length) {
    const at = queue.pop();
    for (const plate of plates.values()) {
      if (plate.needs.includes(at) && !found.has(plate.name)) {
        found.add(plate.name);
        queue.push(plate.name);
      }
    }
  }
  return found;
}

function build() {
  cancelAnimationFrame(running);
  pulled = null;
  plates = new Map();
  beams = [];
  const width = frame.clientWidth, height = frame.clientHeight;
  const small = width < 700;
  const w = small ? Math.min(82, width / 4.7) : 116, h = small ? 34 : 42;
  floor = height - 14;
  const root = svg("svg", { viewBox: `0 0 ${width} ${height}` });
  svg("rect", { class: "ground", x: 0, y: floor, width, height: 14 }, root);
  const beamLayer = svg("g", {}, root), plateLayer = svg("g", {}, root);

  const gap = (floor - h - 14) / (ROWS.length - 1);
  ROWS.forEach((row, level) => {
    const names = Object.keys(row.modules);
    const span = (small ? Math.min(1, row.spread + 0.2) : row.spread) * width - (small ? w + 8 : 0);
    names.forEach((name, i) => {
      const x = width / 2 + (i / (names.length - 1) - 0.5) * span;
      const y = floor - h / 2 - level * gap;
      plates.set(name, { name, x, y, w, h, level, needs: row.modules[name], dx: 0, dy: 0, turn: 0 });
    });
  });

  for (const plate of plates.values()) {
    for (const need of plate.needs) {
      const to = plates.get(need);
      const node = svg("g", {}, beamLayer);
      const ends = { x1: plate.x, y1: plate.y, x2: to.x, y2: to.y };
      svg("line", { class: "beam", ...ends }, node);
      svg("line", { class: "beam-core", ...ends }, node);
      beams.push({ node, from: plate.name, to: need, x: (plate.x + to.x) / 2, y: (plate.y + to.y) / 2, level: plate.level, dx: 0, dy: 0, turn: 0, fade: 1 });
    }
  }

  for (const plate of plates.values()) {
    const { x, y, name } = plate;
    const node = svg("g", { class: "plate", role: "button", tabindex: 0, "aria-label": `Pull ${name}` }, plateLayer);
    const cut = h * 0.24, l = x - w / 2, r = x + w / 2, t = y - h / 2, b = y + h / 2;
    svg("path", {
      class: "sheet",
      d: `M${l + cut} ${t}H${r - cut}L${r} ${t + cut}V${b - cut}L${r - cut} ${b}H${l + cut}L${l} ${b - cut}V${t + cut}Z`,
    }, node);
    const inset = small ? 7 : 10;
    for (const side of [l + inset, r - inset]) {
      svg("circle", { class: "head", cx: side, cy: y, r: small ? 2.5 : 4 }, node);
    }
    svg("text", { x, y: y + (small ? 5 : 6) }, node).textContent = name;
    plate.node = node;
    const lean = (on) => above(name).forEach((n) => plates.get(n).node.classList.toggle("leans", on && !pulled));
    node.addEventListener("click", () => pull(name));
    node.addEventListener("keydown", (event) => {
      if (event.key !== "Enter" && event.key !== " ") return;
      event.preventDefault();
      pull(name);
    });
    node.addEventListener("pointerenter", () => lean(true));
    node.addEventListener("pointerleave", () => lean(false));
    node.addEventListener("focus", () => lean(true));
    node.addEventListener("blur", () => lean(false));
  }
  frame.replaceChildren(root);
}

function place(part) {
  const at = `translate(${part.dx} ${part.dy}) rotate(${part.turn} ${part.x} ${part.y})`;
  part.node.setAttribute("transform", at);
  part.node.setAttribute("opacity", part.fade ?? 1);
}

function say(name, count) {
  const others = plates.size - 1;
  const code = document.createElement("code");
  code.textContent = `rivet deps ${name}`;
  const text = count === 0
    ? `Nothing rests on ${name}, so it comes out cleanly. Check your own with `
    : `Without ${name}, ${count} of the other ${others} modules come${count === 1 ? "s" : ""} down. Check your own with `;
  status.replaceChildren(text, code, ".");
}

function pull(name) {
  if (pulled === name) return putBack();
  if (pulled) reset();
  pulled = name;
  const down = above(name);
  for (const plate of plates.values()) plate.node.classList.remove("leans");
  plates.get(name).node.classList.add("pulled");
  plates.get(name).node.setAttribute("aria-label", `Put ${name} back`);
  restore.hidden = false;
  say(name, down.size);

  const lowest = plates.get(name).level;
  const parts = [];
  for (const n of down) {
    const plate = plates.get(n);
    // Heap the plates loosely on the ground, clear of the ones still standing.
    parts.push({ part: plate, rest: floor - plate.h * (0.45 + Math.random() * 0.5) - plate.y, tilt: (Math.random() - 0.5) * 50 });
  }
  for (const beam of beams) {
    if (!down.has(beam.from) && beam.from !== name) continue;
    parts.push({ part: beam, rest: floor - beam.y, tilt: (Math.random() - 0.5) * 150, beam: true });
  }
  for (const p of parts) {
    // Lower parts give way first, and the rest follow.
    p.wait = still ? 0 : Math.max(0, p.part.level - lowest - 1) * 90 + Math.random() * 50;
    // Slide sideways, so nothing lands squarely on a plate that still stands.
    p.drift = (Math.random() < 0.5 ? -1 : 1) * (p.part.w ?? 40) * (0.55 + Math.random() * 0.35);
  }
  if (still) {
    for (const p of parts) settle(p, 1);
    return;
  }
  const start = performance.now();
  const tick = (now) => {
    let busy = false;
    for (const p of parts) {
      const seconds = Math.max(0, now - start - p.wait) / 1000;
      const length = Math.sqrt(Math.max(p.rest, 1) / 1100); // time to fall that far
      if (seconds < length + 0.3) busy = true;
      settle(p, seconds / length);
    }
    if (busy) running = requestAnimationFrame(tick);
  };
  running = requestAnimationFrame(tick);
}

/** Moves a falling part. `t` is 1 at the moment it lands, followed by one small bounce. */
function settle({ part, rest, tilt, drift, beam }, t) {
  const fallen = Math.min(1, t * t);
  const after = Math.max(0, t - 1);
  const bounce = !beam && !still && after > 0 && after < 0.36 ? Math.sin((after / 0.36) * Math.PI) * 9 : 0;
  part.dy = rest * fallen - bounce;
  part.dx = drift * Math.min(1, t);
  part.turn = tilt * Math.min(1, t);
  if (beam) part.fade = still ? 0 : Math.max(0, 1 - Math.max(0, t - 0.55) * 1.8);
  place(part);
}

function release() {
  const plate = plates.get(pulled);
  plate.node.classList.remove("pulled");
  plate.node.setAttribute("aria-label", `Pull ${pulled}`);
  pulled = null;
  restore.hidden = true;
}

function reset() {
  cancelAnimationFrame(running);
  release();
  for (const part of [...plates.values(), ...beams]) {
    Object.assign(part, { dx: 0, dy: 0, turn: 0 });
    if ("fade" in part) part.fade = 1;
    place(part);
  }
}

function putBack() {
  if (!pulled) return;
  status.textContent = intro;
  if (still) return reset();
  cancelAnimationFrame(running);
  release();
  const parts = [...plates.values(), ...beams].map((part) => ({ part, from: { ...part } }));
  const start = performance.now();
  const tick = (now) => {
    const t = Math.min(1, (now - start) / 520);
    const left = (1 - t) ** 3;
    for (const { part, from } of parts) {
      part.dx = from.dx * left;
      part.dy = from.dy * left;
      part.turn = from.turn * left;
      if ("fade" in part) part.fade = 1 - (1 - from.fade) * left;
      place(part);
    }
    if (t < 1) running = requestAnimationFrame(tick);
  };
  running = requestAnimationFrame(tick);
}

/** Page load: the frame goes up once, row by row from the ground. */
function raise() {
  if (still) return;
  const parts = [...plates.values(), ...beams];
  const start = performance.now();
  const tick = (now) => {
    let busy = false;
    for (const part of parts) {
      const wait = part.level * 130 + (part.node.classList.contains("plate") ? 90 : 0);
      const t = Math.min(1, Math.max(0, (now - start - wait) / 260));
      if (t < 1) busy = true;
      part.dy = -46 * (1 - t) ** 2;
      part.node.setAttribute("transform", `translate(0 ${part.dy})`);
      part.node.setAttribute("opacity", Math.min(1, t * 2.5));
    }
    if (busy) running = requestAnimationFrame(tick);
  };
  running = requestAnimationFrame(tick);
}

restore.addEventListener("click", () => {
  const plate = plates.get(pulled);
  putBack();
  plate?.node.focus({ preventScroll: true });
});
let builtWidth = frame.clientWidth;
addEventListener("resize", () => {
  // Phones fire this when the address bar hides, which changes nothing here.
  if (frame.clientWidth === builtWidth) return;
  builtWidth = frame.clientWidth;
  restore.hidden = true;
  status.textContent = intro;
  build();
});
build();
raise();

// ---- questions, with answers Rivet gave for the Flask repository ----

const ANSWERS = {
  q1: ["rivet query 'functions where complexity > 11 and churn > 100 and not test sort by complexity'",
`complexity  churn
        22    112  Blueprint.register   sansio/blueprints.py:273
        13    182  load_dotenv          cli.py:698
        13    182  routes_command       cli.py:1060
        12    182  find_app_by_string   cli.py:120
        12    476  App.add_url_rule     sansio/app.py:606

5 found`],
  q2: ["rivet callers get_debug_flag",
`get_debug_flag is called by 5
  Flask.run                       app.py:723
  ScriptInfo.load_app             cli.py:369
  run_command                     cli.py:972
  App.make_config                 sansio/app.py:493
  TestHelpers.test_get_debug_flag test_helpers.py:340`],
  q3: ["rivet search \"read settings from environment variables\"",
`34%  App.create_jinja_environment   sansio/app.py:477
29%  Config.from_envvar             config.py:102
     Loads a configuration from an environment
     variable pointing to
27%  test_session_cookie_setting    test_basic.py:512`],
  q4: ["rivet deps src/flask/globals.py",
`needs: 4 direct, 21 in total
  app.py
  ctx.py
  sessions.py
  wrappers.py

needed by: 17 direct, 74 in total
  __init__.py
  app.py
  blueprints.py
  ... and 71 more`],
  q5: ["rivet hotspots",
`score  complexity  commits  module
54252         274      198  tests/test_basic.py
40936          86      476  sansio/app.py
28028         154      182  cli.py
14276         166       86  tests/test_blueprints.py
13920          48      290  helpers.py`],
};

const tabs = [...document.querySelectorAll('[role="tab"]')];
const answer = document.getElementById("answer");

function choose(tab, focus) {
  for (const other of tabs) {
    other.setAttribute("aria-selected", other === tab);
    other.tabIndex = other === tab ? 0 : -1;
  }
  const [command, output] = ANSWERS[tab.id];
  const line = document.createElement("b");
  line.textContent = command;
  answer.replaceChildren(line, output);
  answer.setAttribute("aria-labelledby", tab.id);
  if (focus) tab.focus();
}
tabs.forEach((tab, i) => {
  tab.addEventListener("click", () => choose(tab));
  tab.addEventListener("keydown", (event) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
    if (!step) return;
    event.preventDefault();
    choose(tabs[(i + step + tabs.length) % tabs.length], true);
  });
});
choose(tabs[0]);

// ---- copy buttons ----

for (const button of document.querySelectorAll("[data-copy]")) {
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(button.previousElementSibling.textContent);
      button.textContent = "Copied";
    } catch {
      button.textContent = "Select and copy";
    }
    setTimeout(() => { button.textContent = "Copy"; }, 1600);
  });
}
