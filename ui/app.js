"use strict";

const $ = (id) => document.getElementById(id);
const get = (path) => fetch(path).then((r) => r.json());
const base = (path) => path.split("/").pop();
/** `__init__.py` and `index.ts` say nothing alone, so they keep their folder. */
const label = (path) => (/^(__init__|__main__|index)\./.test(base(path)) ? path.split("/").slice(-2).join("/") : base(path));
const folder = (path) => path.split("/").slice(0, -1).join("/");
const plural = (n, word) => `${n.toLocaleString()} ${word}${n === 1 ? "" : "s"}`;

/** Builds an element. Text is always set as text, so code can never become markup. */
function make(tag, options = {}, ...children) {
  const node = document.createElement(tag);
  for (const [key, value] of Object.entries(options)) {
    if (key === "text") node.textContent = value;
    else if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
    else node.setAttribute(key, value);
  }
  node.append(...children.filter((c) => c !== null));
  return node;
}

let data = null; // everything from /api/graph
let maxScore = 1;
let marked = new Set(); // modules found by the last question
let selected = null;

// ---- colour ----

const RAMP = [[76, 100, 87], [165, 154, 88], [240, 194, 85]];

function heat(score) {
  // The square root keeps one huge hotspot from flattening all the others.
  const t = Math.sqrt(score / maxScore) * (RAMP.length - 1);
  const i = Math.min(Math.floor(t), RAMP.length - 2);
  const mix = RAMP[i].map((c, k) => Math.round(c + (RAMP[i + 1][k] - c) * (t - i)));
  return { css: `rgb(${mix})`, dark: 0.3 * mix[0] + 0.59 * mix[1] + 0.11 * mix[2] < 120 };
}

// ---- tooltip ----

function showTip(event, title, detail) {
  const tip = $("tip");
  tip.replaceChildren(make("b", { text: title }), detail);
  tip.hidden = false;
  const box = tip.getBoundingClientRect();
  tip.style.left = `${Math.min(event.clientX + 14, innerWidth - box.width - 8)}px`;
  tip.style.top = `${Math.min(event.clientY + 14, innerHeight - box.height - 8)}px`;
}
const hideTip = () => { $("tip").hidden = true; };

// ---- graph ----

const canvas = $("canvas");
const pen = canvas.getContext("2d");
const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
const view = { x: 0, y: 0, zoom: 1 };
let scene = { nodes: [], edges: [], groups: new Map() };
let hover = null;
let energy = 0;
let inside = null; // the module whose functions are on screen

function setScene(nodes, edges) {
  const byId = new Map(nodes.map((n) => [n.id, n]));
  const links = edges
    .filter(([a, b]) => byId.has(a) && byId.has(b))
    .map(([a, b, cycle]) => ({ a: byId.get(a), b: byId.get(b), cycle }));
  const groups = Map.groupBy
    ? Map.groupBy(nodes, (n) => n.group)
    : nodes.reduce((m, n) => m.set(n.group, [...(m.get(n.group) ?? []), n]), new Map());
  // Start folders around a circle, so related modules settle close together.
  const ring = 40 * Math.sqrt(nodes.length);
  let g = 0;
  for (const members of groups.values()) {
    const angle = (g++ / groups.size) * Math.PI * 2;
    members.forEach((n, i) => {
      const spread = 9 * Math.sqrt(i);
      n.x = Math.cos(angle) * ring + Math.cos(i * 2.4) * spread;
      n.y = Math.sin(angle) * ring + Math.sin(i * 2.4) * spread;
      n.vx = n.vy = 0;
    });
  }
  for (const n of nodes) n.near = new Set();
  for (const { a, b } of links) { a.near.add(b); b.near.add(a); }
  scene = { nodes, edges: links, groups };
  hover = null;
  energy = 1;
  const until = performance.now() + 500;
  while (energy > 0.02 && (still || performance.now() < until)) step();
  fit();
}

function step() {
  const { nodes, edges, groups } = scene;
  const reach = 130;
  const cells = new Map();
  for (const n of nodes) {
    const key = `${Math.floor(n.x / reach)},${Math.floor(n.y / reach)}`;
    if (!cells.has(key)) cells.set(key, []);
    cells.get(key).push(n);
  }
  // Nodes push away only their neighbours, which stays quick on large graphs.
  for (const n of nodes) {
    const cx = Math.floor(n.x / reach), cy = Math.floor(n.y / reach);
    for (let i = cx - 1; i <= cx + 1; i++) for (let j = cy - 1; j <= cy + 1; j++) {
      for (const m of cells.get(`${i},${j}`) ?? []) {
        if (m === n) continue;
        const dx = n.x - m.x || Math.random() - 0.5, dy = n.y - m.y || Math.random() - 0.5;
        const d = Math.hypot(dx, dy);
        if (d > reach) continue;
        const push = ((1 - d / reach) * (6 + n.r + m.r) * 0.32 * energy) / d;
        n.vx += dx * push;
        n.vy += dy * push;
      }
    }
  }
  for (const { a, b } of edges) {
    const dx = b.x - a.x, dy = b.y - a.y, d = Math.hypot(dx, dy) || 1;
    const pull = ((d - 60) / d) * 0.05 * energy / Math.sqrt(Math.min(a.near.size, b.near.size));
    a.vx += dx * pull; a.vy += dy * pull;
    b.vx -= dx * pull; b.vy -= dy * pull;
  }
  for (const members of groups.values()) {
    const x = members.reduce((s, n) => s + n.x, 0) / members.length;
    const y = members.reduce((s, n) => s + n.y, 0) / members.length;
    for (const n of members) {
      n.vx += ((x - n.x) * 0.03 - n.x * 0.012) * energy;
      n.vy += ((y - n.y) * 0.03 - n.y * 0.012) * energy;
    }
  }
  for (const n of nodes) {
    if (n === drag?.node) { n.vx = n.vy = 0; continue; }
    n.x += n.vx *= 0.8;
    n.y += n.vy *= 0.8;
  }
  energy *= 0.985;
}

function visible(n) {
  if (inside !== null) return true;
  if (n.test && !$("tests").checked) return false;
  if ($("only-cycles").checked && !n.cycle) return false;
  return !n.born || !months.length || n.born.slice(0, 7) <= months[$("month").value];
}

function fit() {
  const shown = scene.nodes.filter(visible);
  const { clientWidth: w, clientHeight: h } = canvas;
  if (!shown.length || !w) return;
  const xs = shown.map((n) => n.x), ys = shown.map((n) => n.y);
  const [x0, x1] = [Math.min(...xs), Math.max(...xs)], [y0, y1] = [Math.min(...ys), Math.max(...ys)];
  view.zoom = Math.min(2, (w - 120) / (x1 - x0 + 40), (h - 150) / (y1 - y0 + 40));
  view.x = w / 2 - ((x0 + x1) / 2) * view.zoom;
  view.y = h / 2 - ((y0 + y1) / 2) * view.zoom;
  draw();
}

function draw() {
  const { clientWidth: w, clientHeight: h } = canvas;
  const ratio = devicePixelRatio || 1;
  if (canvas.width !== w * ratio || canvas.height !== h * ratio) {
    canvas.width = w * ratio;
    canvas.height = h * ratio;
  }
  pen.setTransform(ratio, 0, 0, ratio, 0, 0);
  pen.clearRect(0, 0, w, h);
  pen.translate(view.x, view.y);
  pen.scale(view.zoom, view.zoom);

  const focus = hover ?? scene.nodes.find((n) => n.id === selected) ?? null;
  const lit = (n) => (focus ? n === focus || focus.near.has(n) : !marked.size || marked.has(n.id));
  const px = 1 / view.zoom;

  for (const { a, b, cycle } of scene.edges) {
    if (!visible(a) || !visible(b)) continue;
    const near = focus && (a === focus || b === focus);
    pen.globalAlpha = near ? 0.95 : focus ? 0.07 : cycle ? 0.5 : 0.3;
    pen.strokeStyle = cycle ? "#ff7857" : "#a3b8aa";
    pen.lineWidth = (near ? 1.8 : 1) * px;
    const d = Math.hypot(b.x - a.x, b.y - a.y) || 1;
    const ux = (b.x - a.x) / d, uy = (b.y - a.y) / d;
    const x = b.x - ux * (b.r + 2 * px), y = b.y - uy * (b.r + 2 * px);
    pen.beginPath();
    pen.moveTo(a.x + ux * a.r, a.y + uy * a.r);
    pen.lineTo(x, y);
    if (near || view.zoom > 0.9) {
      const s = 6 * px;
      pen.moveTo(x - ux * s - uy * s * 0.5, y - uy * s + ux * s * 0.5);
      pen.lineTo(x, y);
      pen.lineTo(x - ux * s + uy * s * 0.5, y - uy * s - ux * s * 0.5);
    }
    pen.stroke();
  }
  for (const n of scene.nodes) {
    if (!visible(n)) continue;
    pen.globalAlpha = lit(n) ? 1 : 0.2;
    pen.beginPath();
    pen.arc(n.x, n.y, n.r, 0, Math.PI * 2);
    pen.fillStyle = n.fill;
    pen.fill();
    pen.lineWidth = 2 * px;
    pen.strokeStyle = n.id === selected ? "#e6efe6" : n.cycle ? "#ff7857" : "#1c2e27";
    pen.stroke();
  }

  // Labels: the biggest nodes first, skipping any that would overlap.
  pen.textAlign = "center";
  pen.font = `${12 * px}px "Avenir Next", system-ui, sans-serif`;
  const taken = [];
  const order = scene.nodes
    .filter((n) => visible(n) && lit(n))
    .sort((a, b) => (b === focus) - (a === focus) || b.r - a.r);
  for (const n of order) {
    const half = (pen.measureText(n.label).width / 2) + 4 * px;
    const box = [n.x - half, n.y + n.r + 2 * px, n.x + half, n.y + n.r + 17 * px];
    if (taken.some((t) => box[0] < t[2] && box[2] > t[0] && box[1] < t[3] && box[3] > t[1])) continue;
    taken.push(box);
    pen.globalAlpha = 1;
    pen.lineWidth = 3 * px;
    pen.strokeStyle = "#1c2e27";
    pen.strokeText(n.label, n.x, n.y + n.r + 13 * px);
    pen.fillStyle = "#e6efe6";
    pen.fillText(n.label, n.x, n.y + n.r + 13 * px);
  }
  pen.globalAlpha = 1;
}

function frame() {
  if (energy > 0.02 && !$("graph").hidden) {
    step();
    draw();
  }
  requestAnimationFrame(frame);
}

/** The checkboxes only make sense while modules are on screen. */
function setFilters(shown) {
  $("tests").parentElement.hidden = $("only-cycles").parentElement.hidden = !shown;
}

function showModules() {
  inside = null;
  $("back").hidden = true;
  setFilters(true);
  $("scrub").hidden = months.length < 2;
  setScene(
    data.modules.map((m) => ({
      ...m, label: label(m.path), group: folder(m.path),
      r: 4 + Math.sqrt(m.lines) / 3, fill: heat(m.score).css,
    })),
    data.edges,
  );
}

function showFunctions(module) {
  inside = module.id;
  $("back").hidden = false;
  setFilters(false);
  $("scrub").hidden = true;
  const most = Math.max(1, ...module.symbols.map((s) => s.complexity));
  const symbols = module.symbols.filter((s) => s.kind !== "variable");
  setScene(
    symbols.map((s) => ({
      ...s, label: s.name, group: s.name.split(".")[0], symbol: true,
      r: 5 + Math.sqrt(s.lines), fill: heat((s.complexity / most) * maxScore).css,
    })),
    module.calls,
  );
}

let drag = null;
const spot = (event) => {
  const box = canvas.getBoundingClientRect();
  return { x: event.clientX - box.left, y: event.clientY - box.top };
};
function nodeAt(point) {
  const x = (point.x - view.x) / view.zoom, y = (point.y - view.y) / view.zoom;
  const slack = 5 / view.zoom;
  return scene.nodes.findLast((n) => visible(n) && Math.hypot(n.x - x, n.y - y) < n.r + slack) ?? null;
}
canvas.addEventListener("pointerdown", (event) => {
  const point = spot(event);
  drag = { ...point, node: nodeAt(point), moved: false };
  canvas.setPointerCapture(event.pointerId);
});
canvas.addEventListener("pointermove", (event) => {
  const point = spot(event);
  if (drag) {
    const dx = point.x - drag.x, dy = point.y - drag.y;
    if (!drag.moved && Math.hypot(dx, dy) < 4) return;
    drag.moved = true;
    if (drag.node) {
      drag.node.x += dx / view.zoom;
      drag.node.y += dy / view.zoom;
      energy = Math.max(energy, still ? 0 : 0.15);
    } else {
      view.x += dx;
      view.y += dy;
    }
    Object.assign(drag, point);
    hideTip();
    draw();
    return;
  }
  const found = nodeAt(point);
  if (found !== hover) { hover = found; draw(); }
  if (!found) return hideTip();
  const detail = found.symbol
    ? `${found.kind}, ${plural(found.lines, "line")}, complexity ${found.complexity}`
    : `${plural(found.lines, "line")}, complexity ${found.complexity}, ${plural(found.commits, "commit")}`;
  showTip(event, found.path ?? found.name, detail);
});
canvas.addEventListener("pointerup", () => {
  if (drag && !drag.moved && drag.node) {
    if (drag.node.symbol) openSymbol(drag.node.id);
    else openModule(drag.node.id);
  }
  drag = null;
});
canvas.addEventListener("pointerleave", () => { hover = null; hideTip(); draw(); });
canvas.addEventListener("wheel", (event) => {
  event.preventDefault();
  zoomAt(spot(event), Math.exp(-event.deltaY * (event.ctrlKey ? 0.01 : 0.0015)));
}, { passive: false });
canvas.addEventListener("keydown", (event) => {
  const middle = { x: canvas.clientWidth / 2, y: canvas.clientHeight / 2 };
  const moves = { ArrowLeft: [60, 0], ArrowRight: [-60, 0], ArrowUp: [0, 60], ArrowDown: [0, -60] };
  if (event.key === "+" || event.key === "=") zoomAt(middle, 1.25);
  else if (event.key === "-") zoomAt(middle, 0.8);
  else if (moves[event.key]) {
    view.x += moves[event.key][0];
    view.y += moves[event.key][1];
    draw();
  } else return;
  event.preventDefault();
});
function zoomAt(point, factor) {
  const zoom = Math.min(6, Math.max(0.05, view.zoom * factor));
  view.x = point.x - ((point.x - view.x) * zoom) / view.zoom;
  view.y = point.y - ((point.y - view.y) * zoom) / view.zoom;
  view.zoom = zoom;
  draw();
}

// ---- side panel ----

function list(items, toRow) {
  return make("ul", { class: "list" }, ...items.map((item) => {
    const { title, small, num, open } = toRow(item);
    const what = make("span", { class: "what", text: title });
    if (small) what.append(make("small", { text: small }));
    const right = num === undefined ? null : make("span", { class: "num", text: num });
    return make("li", {}, make("button", { type: "button", onclick: open }, what, right));
  }));
}

function facts(pairs) {
  return make("dl", {}, ...pairs.filter((p) => p[1] !== undefined && p[1] !== null)
    .flatMap(([name, value]) => [make("dt", { text: name }), make("dd", { text: value })]));
}

const fill = (...children) => {
  $("panel").replaceChildren(...children.filter(Boolean));
  $("panel").scrollTop = 0;
};
const heading = (text) => make("h3", { text });
const toModule = (m) => ({ title: m.name, open: () => openModule(m.id) });
const toSymbol = (s) => ({ title: s.name, small: s.location, open: () => openSymbol(s.id) });

function welcome() {
  const cycles = data.edges.filter((e) => e[2]).length;
  const busiest = [...data.modules].filter((m) => m.score && !m.test)
    .sort((a, b) => b.score - a.score).slice(0, 8);
  const examples = [
    "functions where complexity > 10 sort by complexity",
    "modules where in_cycle",
    "functions where unused",
    "modules where churn > 5 sort by churn",
  ];
  fill(
    make("h2", { text: data.name ?? "This project" }),
    facts([
      ["Modules", data.modules.length.toLocaleString()],
      ["Symbols", data.symbols.toLocaleString()],
      ["Imports", data.edges.length.toLocaleString()],
      ["Imports inside cycles", cycles.toLocaleString()],
    ]),
    busiest.length ? heading("Busiest complex modules") : null,
    list(busiest, (m) => ({ title: m.path, num: m.score.toLocaleString(), open: () => openModule(m.id) })),
    heading("Questions to try"),
    list(examples, (q) => ({ title: q, open: () => { $("question").value = q; ask(q); } })),
  );
}

async function openModule(id) {
  const m = await get(`/api/module?id=${id}`);
  selected = id;
  const info = data.modules[id];
  const share = m.owner ? `${m.owner[0]} (${Math.round(m.owner[1] * 100)}%)` : undefined;
  const symbols = m.symbols.filter((s) => s.kind !== "variable");
  const shown = make("button", { type: "button", text: "Show its functions", onclick: () => {
    show("graph");
    showFunctions(m);
  } });
  fill(
    make("h2", { text: m.path }),
    info.cycle ? make("p", { class: "warn", text: "Part of an import cycle" }) : null,
    facts([
      ["Lines", info.lines.toLocaleString()],
      ["Complexity", info.complexity],
      ["Commits", m.history?.commits],
      ["Main author", share],
      ["First seen", m.history?.first],
      ["Last change", m.history?.last],
    ]),
    symbols.length ? shown : null,
    m.findings.length ? heading("Worth a look") : null,
    ...m.findings.map((f) => make("p", { class: "warn", text: `Line ${f.line}: ${f.message}` })),
    symbols.length ? heading("Defined here") : null,
    list(symbols, (s) => ({
      title: s.name, num: s.complexity || "", small: `${s.kind}, line ${s.line}`,
      open: () => openSymbol(s.id),
    })),
    m.imports.length ? heading(`Imports ${plural(m.imports.length, "module")}`) : null,
    list(m.imports, toModule),
    m.imported_by.length ? heading(`Imported by ${plural(m.imported_by.length, "module")}`) : null,
    list(m.imported_by, toModule),
    m.external.length ? heading("Outside packages") : null,
    m.external.length ? make("p", { text: m.external.join(", ") }) : null,
  );
  draw();
}

async function openSymbol(id) {
  const s = await get(`/api/symbol?id=${id}`);
  selected = inside === null ? s.module : id;
  fill(
    make("h2", { text: s.name }),
    make("p", { text: `${s.kind} at ${s.path}:${s.line}` }),
    s.doc ? make("p", { text: s.doc }) : null,
    facts([["Lines", s.lines], ["Complexity", s.complexity || undefined]]),
    make("button", { type: "button", text: "Open its module", onclick: () => openModule(s.module) }),
    make("pre", { tabindex: "0", text: s.source }),
    s.callers.length ? heading(`Called by ${s.callers.length}`) : null,
    list(s.callers, (c) => (c.location.includes(":") ? toSymbol(c) : toModule(c))),
    s.calls.length ? heading(`Calls ${s.calls.length}`) : null,
    list(s.calls, toSymbol),
  );
  draw();
}

async function ask(text) {
  const answer = await get(`/api/ask?q=${encodeURIComponent(text)}`);
  selected = null;
  marked = new Set((answer.rows ?? []).map((r) => r.module));
  draw();
  if (answer.error) {
    // The last two lines are the question and a marker under the mistake.
    const lines = answer.error.split("\n");
    fill(
      make("h2", { text: "That question has a mistake" }),
      ...lines.slice(0, -2).map((line) => make("p", { text: line })),
      make("pre", { text: lines.slice(-2).join("\n") }),
    );
    return;
  }
  const title = answer.total ? plural(answer.total, answer.mode === "search" ? "match" : "result")
    .replace("matchs", "matches") : "Nothing found";
  fill(
    make("h2", { text: title }),
    make("p", { text: answer.total ? text : "Try fewer conditions, or describe what the code does." }),
    list(answer.rows, (r) => ({
      title: r.name,
      small: [r.location === r.name ? "" : r.location, ...r.notes].filter(Boolean).join(", "),
      open: () => (r.id === r.module ? openModule(r.id) : openSymbol(r.id)),
    })),
  );
}

$("ask").addEventListener("submit", (event) => {
  event.preventDefault();
  const text = $("question").value.trim();
  if (text) ask(text);
  else reset();
});
function reset() {
  marked = new Set();
  selected = null;
  welcome();
  draw();
}
addEventListener("keydown", (event) => {
  if (event.key === "/" && document.activeElement !== $("question")) {
    event.preventDefault();
    $("question").focus();
  } else if (event.key === "Escape") {
    $("question").value = "";
    reset();
  }
});

// ---- heatmap ----

/** Squarified treemap: keeps blocks close to square, so sizes are easy to compare. */
function squarify(items, x, y, w, h) {
  const total = items.reduce((s, i) => s + i.lines, 0);
  const scale = (w * h) / total;
  const out = [];
  let rest = items;
  while (rest.length) {
    const side = Math.min(w, h);
    let row = [], sum = 0, worst = Infinity;
    for (const item of rest) {
      const next = sum + item.lines * scale;
      const biggest = Math.max(row[0]?.lines ?? 0, item.lines) * scale;
      const ratio = Math.max((side * side * biggest) / (next * next), (next * next) / (side * side * item.lines * scale));
      if (ratio > worst) break;
      row.push(item);
      sum = next;
      worst = ratio;
    }
    const depth = sum / side;
    let at = 0;
    for (const item of row) {
      const length = (item.lines * scale) / depth;
      out.push(w >= h ? { item, x, y: y + at, w: depth, h: length } : { item, x: x + at, y, w: length, h: depth });
      at += length;
    }
    if (w >= h) { x += depth; w -= depth; } else { y += depth; h -= depth; }
    rest = rest.slice(row.length);
  }
  return out;
}

function showHeat() {
  const map = $("treemap");
  const items = data.modules.filter((m) => m.lines > 0).sort((a, b) => b.lines - a.lines).slice(0, 400);
  map.replaceChildren(...squarify(items, 0, 0, map.clientWidth, map.clientHeight).map(({ item, x, y, w, h }) => {
    const color = heat(item.score);
    const cell = make("button", {
      class: "cell", type: "button", "aria-label": `${item.path}, hotspot score ${item.score}`,
      onclick: () => openModule(item.id),
      onpointermove: (e) => showTip(e, item.path,
        `${plural(item.lines, "line")}, complexity ${item.complexity}, ${plural(item.commits, "commit")}`),
      onpointerleave: hideTip,
      text: w > 54 && h > 22 ? label(item.path) : "",
    });
    cell.style.cssText = `left:${x}px;top:${y}px;width:${Math.max(1, w - 2)}px;height:${Math.max(1, h - 2)}px;` +
      `background:${color.css};color:${color.dark ? "#fff" : "#16241e"};padding:${w > 54 && h > 22 ? "" : 0}`;
    return cell;
  }));
  const top = [...data.modules].sort((a, b) => b.score - a.score || b.complexity - a.complexity).slice(0, 25);
  $("hot-table").replaceChildren(
    make("thead", {}, make("tr", {}, ...["Module", "Lines", "Complexity", "Commits", "Score"]
      .map((t) => make("th", { scope: "col", text: t })))),
    make("tbody", {}, ...top.map((m) => make("tr", {}, ...[m.path, m.lines, m.complexity, m.commits, m.score]
      .map((v) => make("td", { text: v.toLocaleString() }))))),
  );
}

// ---- timeline ----

let months = [];

/** Every month between the first and last commit, so quiet times show as gaps. */
function monthRange(names) {
  if (!names.length) return [];
  const out = [];
  let [year, month] = names[0].split("-").map(Number);
  for (let name = names[0]; name <= names.at(-1);) {
    out.push(name);
    month = month === 12 ? 1 : month + 1;
    if (month === 1) year++;
    name = `${year}-${String(month).padStart(2, "0")}`;
  }
  return out;
}

const monthName = (m) => new Date(`${m}-15`).toLocaleDateString(undefined, { month: "short", year: "numeric" });

function svg(tag, attributes, text) {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
  if (text !== undefined) node.textContent = text;
  return node;
}

function chart(title, value) {
  const width = $("charts").clientWidth, height = 190, left = 44, floor = height - 22;
  const values = months.map((m) => (data.months[m] ? value(data.months[m]) : 0));
  const top = Math.max(1, ...values);
  const slot = (width - left) / months.length;
  const root = svg("svg", { viewBox: `0 0 ${width} ${height}`, role: "img", "aria-label": `${title} by month, highest ${top}` });
  for (const mark of new Set([0, Math.round(top / 2), top])) {
    const y = floor - (mark / top) * (floor - 12);
    root.append(svg("line", { x1: left, x2: width, y1: y, y2: y }),
      svg("text", { x: left - 8, y: y + 4, "text-anchor": "end" }, mark.toLocaleString()));
  }
  const every = Math.ceil(80 / slot);
  months.forEach((month, i) => {
    const x = left + i * slot, bar = Math.min(24, Math.max(1, slot - 2));
    const tall = (values[i] / top) * (floor - 12);
    if (tall > 0) {
      root.append(svg("rect", { class: "bar", x: x + (slot - bar) / 2, y: floor - tall, width: bar, height: tall, rx: Math.min(3, bar / 4) }));
    }
    if (i % every === 0) root.append(svg("text", { x, y: height - 4 }, monthName(month)));
    const hit = svg("rect", { class: "hit", x, y: 0, width: slot, height: floor });
    hit.addEventListener("pointermove", (e) => showTip(e, monthName(month), `${title}: ${values[i].toLocaleString()}`));
    hit.addEventListener("pointerleave", hideTip);
    root.append(hit);
  });
  return make("div", { class: "chart" }, make("h2", { text: title }), root);
}

function showTime() {
  if (!months.length) {
    $("charts").replaceChildren(make("p", { class: "lead", text: "This folder has no Git history yet. Commit something, then reload." }));
    return;
  }
  $("charts").replaceChildren(
    chart("Commits", (m) => m.commits),
    chart("Lines added", (m) => m.added),
    chart("New files", (m) => m.new_files),
    chart("People committing", (m) => m.authors.length),
  );
}

// ---- debt ----

async function showDebt() {
  const debt = await get("/api/debt");
  const table = (title, about, unit, rows) => make("section", {},
    make("h2", { text: `${title}: ${rows.length}` }),
    make("p", { class: "lead", text: about }),
    rows.length ? make("table", {},
      make("thead", {}, make("tr", {}, ...["Name", "Where", unit].map((t) => make("th", { scope: "col", text: t })))),
      make("tbody", {}, ...rows.slice(0, 100).map((r) => make("tr", {},
        ...[r.name, r.location, r.value].map((v) => make("td", { text: v })))))) : null);
  const copies = debt.duplicates.map((d) => ({
    name: d.copies.map((c) => c.name).join(", "),
    location: d.copies.map((c) => c.location).join(", "),
    value: d.lines,
  }));
  $("debt").replaceChildren(
    table("Complex functions", "More than 10 independent paths through the code.", "Complexity", debt.complex),
    table("Large classes", "Over 300 lines.", "Lines", debt.large_classes),
    table("Duplicated functions", "The same code with different local names or values.", "Lines", copies),
    table("Unused code", "Names that appear nowhere else in the repository.", "Lines", debt.unused),
  );
}

// ---- start ----

const views = { graph: () => (scene.nodes.length ? fit() : showModules()), heat: showHeat, time: showTime, debt: showDebt };

function show(name) {
  for (const button of document.querySelectorAll("nav button")) {
    button.setAttribute("aria-pressed", button.dataset.view === name);
  }
  for (const key of Object.keys(views)) $(key).hidden = key !== name;
  hideTip();
  views[name]();
}

document.querySelectorAll("nav button").forEach((b) => b.addEventListener("click", () => show(b.dataset.view)));
$("back").addEventListener("click", showModules);
$("fit").addEventListener("click", fit);
$("tests").addEventListener("change", fit);
$("only-cycles").addEventListener("change", fit);
$("month").addEventListener("input", () => {
  $("month-name").textContent = monthName(months[$("month").value]);
  draw();
});
let resizing = 0;
addEventListener("resize", () => {
  clearTimeout(resizing);
  resizing = setTimeout(() => {
    const open = Object.keys(views).find((key) => !$(key).hidden);
    if (open !== "debt") views[open]();
  }, 120);
});

get("/api/graph").then((answer) => {
  data = answer;
  maxScore = Math.max(1, ...data.modules.map((m) => m.score));
  document.title = `${data.name ?? "Project"} in Rivet`;
  $("project").textContent = data.name ?? "Rivet";
  months = monthRange(Object.keys(data.months));
  if (months.length) {
    $("month").max = months.length - 1; // must come first, since it caps the value
    $("month").value = months.length - 1;
    $("month-name").textContent = monthName(months.at(-1));
  }
  welcome();
  show("graph");
  requestAnimationFrame(frame);
});
