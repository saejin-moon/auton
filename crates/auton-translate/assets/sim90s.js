// AUTON // 1993 Sim-Workstation Pure-Canvas Desktop UI (Option A: Classic Beveled Gray)
// Strictly local, zero external CDNs, zero rounded corners, chunky bold 8x12 bitmap font,
// Multi-Color 4x4 Bayer Cultural Atlas, High-Contrast Co-Habitation Zones, and Obsidian-Style
// Live Animated Faction Constellation Graph.
(function () {
  "use strict";

  const PF = window.PixelFont;
  const canvas = document.getElementById("screen");
  const ctx = canvas.getContext("2d");
  const kbdBridge = document.getElementById("kbd-bridge");

  const PAL = {
    face: "#c0c0c0",
    hi: "#ffffff",
    hi2: "#dfdfdf",
    sh: "#808080",
    dark: "#000000",
    titleOn: "#000080",
    titleOff: "#7a7a7a",
    parchment: "#f4f1e6",
    well: "#ffffff",
    crt: "#0a1612",
    crtGrid: "#1c382e",
    mapBg: "#071626",
    graphBg: "#091119",
    tooltip: "#ffffcc",
    link: "#000080",
    warn: "#8b3a00",
    ok: "#005a28",
  };

  // Upscaled 1993 Classic-Gray Chrome Metrics (~1.45x for bold 8x12 readability)
  const H_TOP = 36;
  const H_SUB = 34;
  const Y_SUB = H_TOP + H_SUB; // 70
  const H_BOT = 30;
  const H_TITLE = 24;
  const H_FSTRIP = 30;

  // --- GLOBAL STATE ---
  let W = window.innerWidth;
  let H = window.innerHeight;
  let DPR = 1;
  let meta = null;
  let chronicle = [];
  let synopsisData = null;
  let storyChapterIdx = 0;
  let labData = null;

  let mode = "map"; // "map" | "agents" | "culture" | "lab"
  let proseMode = "narrative"; // "narrative" | "field_journal" | "raw_evidence"
  let currentYear = 0;
  let playTimer = null;

  // Map state
  let mapCam = { x: 128, y: 128, zoom: 2.0 };
  let baseLayer = "terrain";
  let heatLayers = { scent: true, pathogens: false, structures: true, compaction: false, marks: false, em_pulses: false };
  let commLayers = { social: true, dialect: true, spatial: false };
  let spriteLayers = { agents: true, assemblies: true };
  let overlay = null;
  let agentsBin = null; // { year, count, ids, xs, ys, endos, locos }
  let mapSpatialBuckets = new Map();
  let xyzTileCache = new Map();
  let xyzInflight = new Set();
  let glSprite = null;
  let rasterCache = new Map();
  let selectedPath = null;
  let selectedPathLabel = "";
  let hoveredMapHub = null;
  let pinnedMapHub = null;

  // Per-cluster crisp 8x8 diagonal hatch pattern cache for consistent 12-color zones
  const hatchCache = new Map();
  function parseHexRgb(hex) {
    if (!hex || hex[0] !== "#" || hex.length < 7) return [240, 140, 255];
    return [
      parseInt(hex.slice(1, 3), 16) || 0,
      parseInt(hex.slice(3, 5), 16) || 0,
      parseInt(hex.slice(5, 7), 16) || 0,
    ];
  }
  function getHatchPattern(hex, reverse) {
    const key = `${hex}:${reverse ? 1 : 0}`;
    if (hatchCache.has(key)) return hatchCache.get(key);
    const [r, g0, b] = parseHexRgb(hex);
    const p = document.createElement("canvas");
    p.width = 8;
    p.height = 8;
    const g = p.getContext("2d");
    g.fillStyle = `rgba(${r}, ${g0}, ${b}, 0.16)`;
    g.fillRect(0, 0, 8, 8);
    g.fillStyle = `rgba(${r}, ${g0}, ${b}, 0.42)`;
    for (let i = 0; i < 8; i++) {
      const x = reverse ? (7 - i) : i;
      g.fillRect(x, i, 1, 1);
      g.fillRect((x + 1) & 7, i, 1, 1);
    }
    const pat = ctx.createPattern(p, "repeat");
    hatchCache.set(key, pat);
    return pat;
  }

  // --- OBSIDIAN-STYLE ALL-NODES CONSTELLATION ENGINE ---
  let netData = null;
  let netLayout = "constellation"; // "constellation" | "generation" | "map"
  let netEdgesOn = { tom_positive: true, tom_fear: true, lineage: true, genetic_similarity: true, co_parent: true, dialect: false };
  let netCam = { ox: 0, oy: 0, zoom: 1.0 };
  let simNodes = new Map(); // id -> sim node obj (kept for compatibility & O(1) lookup)
  let simNodeList = []; // flat array of { idx, id, nd, x, y, vx, vy, deg, r, group, color, fade }
  let simEdges = []; // pre-resolved { srcIdx, dstIdx, kind, raw }
  let simAdj = new Map(); // id -> Set<peerId> (for currently active edges)
  let simFactionAnchors = new Map(); // factionId -> { x, y, color, count }
  let simFactionLabels = []; // [{ id, x, y, w, h, color, count }]
  let simStaticBoxes = []; // used for generation & map layouts
  let simAlpha = 0.0;
  let rafId = null;

  // Zero-allocation Int32Array spatial hash buffers & settled idle web offscreen cache
  const GRID_BUCKETS = 4096;
  const gridHead = new Int32Array(GRID_BUCKETS);
  let nodeNext = new Int32Array(0);
  let webCacheCanvas = document.createElement("canvas");
  let webCacheKey = "";
  let webCacheDirty = true;
  function invalidateWebCache() { webCacheDirty = true; }

  let hoveredNetNode = null;
  let pinnedNetNode = null;
  let hoveredFactionId = null;
  let dragSimNode = null;

  // Culture bipartite state
  let cultData = null;
  let cultMultiOnly = true;
  let cultShowSymbols = true;
  let cultShowHabits = true;
  let cultScrollY = 0;
  let cultSearch = "";
  let cultSearchActive = false;
  let hoveredCultNode = null;
  let cultRowBoxes = [];

  // Lab split-screen state
  let labLayer = "terrain";
  let labCam = { ox: 0, oy: 0, zoom: 1.0 };
  let labRasterA = null;
  let labRasterB = null;

  // Chronicle & Inspector state
  let chronCat = "ALL";
  let inspectData = null;
  let hoverStatus = "CLICK MAP OR NODE TO INSPECT · DRAG TO PAN · WHEEL TO ZOOM";
  let toastText = "";
  let toastUntil = 0;

  // Floating 1990s windows (proportionally upscaled + resizable minW/minH)
  const windows = [
    { id: "layers",    title: "LAYERS",           x: 10,  y: H_TOP + 10,  w: 248, h: 536, minW: 220, minH: 240, open: true,  min: false, scroll: 0, maxScroll: 0 },
    { id: "time",      title: "TIME DECK",        x: 10,  y: H_TOP + 556, w: 326, h: 122, minW: 296, minH: 118, open: true,  min: false, scroll: 0, maxScroll: 0 },
    { id: "inspect",   title: "INSPECTOR",        x: 0,   y: H_TOP + 10,  w: 420, h: 520, minW: 290, minH: 220, open: true,  min: false, scroll: 0, maxScroll: 0 },
    { id: "chronicle", title: "WORLD CHRONICLE",  x: 268, y: H_TOP + 24,  w: 580, h: 460, minW: 380, minH: 220, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "story",     title: "WORLD STORY",      x: 190, y: H_TOP + 18,  w: 640, h: 500, minW: 400, minH: 240, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "charts",    title: "EVOLUTION CHARTS", x: 10,  y: H_TOP + 120, w: 416, h: 386, minW: 300, minH: 220, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "legend",    title: "KEY / LEGEND",     x: 268, y: H_TOP + 10,  w: 288, h: 340, minW: 230, minH: 180, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "labwin",    title: "ABLATION LAB",     x: 18,  y: Y_SUB + 12,  w: 516, h: 450, minW: 380, minH: 220, open: false, min: false, scroll: 0, maxScroll: 0 },
  ];
  function getWin(id) { return windows.find((w) => w.id === id); }
  function bringToFront(win) {
    const idx = windows.indexOf(win);
    if (idx >= 0 && idx < windows.length - 1) {
      windows.splice(idx, 1);
      windows.push(win);
    }
  }

  // Immediate-mode hitboxes rebuilt each frame (layered for strict z-order occlusion)
  let hitboxes = [];
  let currentHitLayer = "backdrop";
  function addHit(x, y, w, h, onClick, cursor) {
    hitboxes.push({ x, y, w, h, layer: currentHitLayer, onClick, cursor: cursor || "pointer" });
  }

  // Interaction state
  let mouse = { x: 0, y: 0, down: false };
  let dragWin = null;
  let resizeWin = null;
  let dragBackdrop = null;
  let dragMoved = 0;
  let clickedUiOnDown = false;
  let didInitialFit = false;
  let didDockInspector = false;

  // --- DRAWING PRIMITIVES (0px SHARP 1993 BEVELS) ---
  function rect(x, y, w, h, fill) {
    ctx.fillStyle = fill;
    ctx.fillRect(Math.floor(x), Math.floor(y), Math.floor(w), Math.floor(h));
  }
  function bevelRaised(x, y, w, h, fill) {
    x = Math.floor(x); y = Math.floor(y); w = Math.floor(w); h = Math.floor(h);
    rect(x, y, w, h, fill || PAL.face);
    rect(x, y, w - 1, 1, PAL.hi);
    rect(x, y, 1, h - 1, PAL.hi);
    rect(x, y + h - 1, w, 1, PAL.dark);
    rect(x + w - 1, y, 1, h, PAL.dark);
    if (w > 3 && h > 3) {
      rect(x + 1, y + 1, w - 3, 1, PAL.hi2);
      rect(x + 1, y + 1, 1, h - 3, PAL.hi2);
      rect(x + 1, y + h - 2, w - 2, 1, PAL.sh);
      rect(x + w - 2, y + 1, 1, h - 2, PAL.sh);
    }
  }
  function bevelSunken(x, y, w, h, fill) {
    x = Math.floor(x); y = Math.floor(y); w = Math.floor(w); h = Math.floor(h);
    rect(x, y, w, h, fill || PAL.well);
    rect(x, y, w - 1, 1, PAL.sh);
    rect(x, y, 1, h - 1, PAL.sh);
    rect(x + 1, y + 1, w - 3, 1, PAL.dark);
    rect(x + 1, y + 1, 1, h - 3, PAL.dark);
    rect(x, y + h - 1, w, 1, PAL.hi);
    rect(x + w - 1, y, 1, h, PAL.hi);
    rect(x + 1, y + h - 2, w - 2, 1, PAL.hi2);
    rect(x + w - 2, y + 1, 1, h - 2, PAL.hi2);
  }
  function drawBtn(x, y, w, h, label, active, onClick, textColor) {
    const tw = PF.measure(label, 1);
    const ty = y + Math.floor((h - 9) / 2);
    if (active) {
      bevelSunken(x, y, w, h, "#d8d8d8");
      PF.draw(ctx, label, x + Math.floor((w - tw) / 2) + 1, ty + 1, textColor || PAL.titleOn, 1);
    } else {
      bevelRaised(x, y, w, h, PAL.face);
      PF.draw(ctx, label, x + Math.floor((w - tw) / 2), ty, textColor || PAL.dark, 1);
    }
    if (onClick) addHit(x, y, w, h, onClick);
  }
  function drawCheckbox(x, y, w, label, checked, swatch, onClick) {
    bevelSunken(x, y + 2, 15, 15, PAL.well);
    if (checked) {
      rect(x + 4, y + 6, 7, 7, PAL.dark);
      rect(x + 5, y + 7, 5, 5, PAL.titleOn);
    }
    let tx = x + 20;
    if (swatch) {
      rect(tx, y + 3, 11, 13, PAL.dark);
      rect(tx + 1, y + 4, 9, 11, swatch);
      tx += 16;
    }
    PF.draw(ctx, label, tx, y + 5, PAL.dark, 1);
    addHit(x, y, w, 20, onClick);
  }
  function drawRadio(x, y, w, label, selected, onClick) {
    bevelSunken(x, y + 2, 15, 15, PAL.well);
    if (selected) {
      rect(x + 5, y + 5, 5, 9, PAL.titleOn);
      rect(x + 4, y + 6, 7, 7, PAL.titleOn);
    }
    PF.draw(ctx, label, x + 20, y + 5, selected ? PAL.titleOn : PAL.dark, 1);
    addHit(x, y, w, 20, onClick);
  }

  // Deterministic procedural 7x7 symmetric pixel glyph from full 64-bit hex string
  function drawPixelGlyph(bitsStr, x, y, cellPx, fg, bg) {
    const s = cellPx || 2;
    const total = s * 7 + 2;
    rect(x, y, total, total, PAL.dark);
    rect(x + 1, y + 1, total - 2, total - 2, bg || "#101c24");
    let h1 = 0x9e3779b9;
    let h2 = 0x85ebca6b;
    const str = String(bitsStr);
    for (let i = 0; i < str.length; i++) {
      h1 = Math.imul(h1 ^ str.charCodeAt(i), 2654435761) >>> 0;
      h2 = Math.imul(h2 ^ (str.charCodeAt(i) + i * 17), 2246822519) >>> 0;
    }
    ctx.fillStyle = fg || "#ffbf40";
    for (let row = 0; row < 5; row++) {
      for (let col = 0; col < 3; col++) {
        const bitIdx = row * 3 + col;
        const src = bitIdx < 15 ? h1 : h2;
        if ((src >>> (bitIdx % 31)) & 1) {
          ctx.fillRect(x + 1 + (col + 1) * s, y + 1 + (row + 1) * s, s, s);
          ctx.fillRect(x + 1 + (5 - col) * s, y + 1 + (row + 1) * s, s, s);
        }
      }
    }
  }

  function showToast(msg) {
    toastText = msg;
    toastUntil = performance.now() + 2600;
    render();
  }

  // --- NETWORK / DATA FETCHING (Single-entry LRU cache + try/catch) ---
  async function fetchRaster(yr, layer, run) {
    const key = `${run}:${yr}:${layer}`;
    if (rasterCache.has(key)) {
      const hit = rasterCache.get(key);
      rasterCache.delete(key);
      rasterCache.set(key, hit);
      return hit;
    }
    try {
      const res = await fetch(`/api/year/${yr}/raster/${layer}?run=${run}`);
      if (!res.ok) return null;
      const rw = parseInt(res.headers.get("X-Raster-Width") || "0", 10);
      const rh = parseInt(res.headers.get("X-Raster-Height") || "0", 10);
      const buf = new Uint8ClampedArray(await res.arrayBuffer());
      if (rw <= 0 || rh <= 0 || buf.length !== rw * rh * 4) return null;
      const off = document.createElement("canvas");
      off.width = rw;
      off.height = rh;
      off.getContext("2d").putImageData(new ImageData(buf, rw, rh), 0, 0);
      const obj = { canvas: off, width: rw, height: rh };
      while (rasterCache.size >= 36) {
        const oldestKey = rasterCache.keys().next().value;
        rasterCache.delete(oldestKey);
      }
      rasterCache.set(key, obj);
      return obj;
    } catch (_err) {
      return null;
    }
  }

  function initGlSprites() {
    if (glSprite !== null) return glSprite;
    try {
      const c = document.createElement("canvas");
      const gl = c.getContext("webgl2", { alpha: true, premultipliedAlpha: false, antialias: false });
      if (!gl) { glSprite = false; return false; }
      const vs = `#version 300 es
        in vec2 aPos; in float aEndo; in float aLoco;
        uniform vec2 uRes; uniform vec2 uCam; uniform float uZoom; uniform float uTopBot;
        out vec3 vCol;
        void main() {
          float sx = (aPos.x + 0.5 - uCam.x) * uZoom + uRes.x * 0.5;
          float sy = (aPos.y + 0.5 - uCam.y) * uZoom + uTopBot;
          vec2 ndc = vec2((sx / uRes.x) * 2.0 - 1.0, 1.0 - (sy / uRes.y) * 2.0);
          gl_Position = vec4(ndc, 0.0, 1.0);
          gl_PointSize = clamp(uZoom * 1.4, 4.0, 10.0);
          vCol = aEndo >= 0.6 ? vec3(1.0, 0.33, 0.40) : (aEndo <= 0.35 ? vec3(0.27, 0.93, 0.53) : vec3(1.0, 0.87, 0.27));
          if (aLoco > 1.5) vCol = mix(vCol, vec3(1.0), 0.15);
        }`;
      const fs = `#version 300 es
        precision mediump float; in vec3 vCol; out vec4 outColor;
        void main() {
          vec2 p = gl_PointCoord * 2.0 - 1.0;
          if (max(abs(p.x), abs(p.y)) > 0.72) outColor = vec4(0.0, 0.0, 0.0, 1.0);
          else outColor = vec4(vCol, 1.0);
        }`;
      const comp = (t, src) => { const s = gl.createShader(t); gl.shaderSource(s, src); gl.compileShader(s); return s; };
      const prog = gl.createProgram();
      gl.attachShader(prog, comp(gl.VERTEX_SHADER, vs));
      gl.attachShader(prog, comp(gl.FRAGMENT_SHADER, fs));
      gl.linkProgram(prog);
      const vao = gl.createVertexArray();
      const vbo = gl.createBuffer();
      gl.bindVertexArray(vao);
      gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
      gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 16, 0);
      gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 16, 8);
      gl.enableVertexAttribArray(2); gl.vertexAttribPointer(2, 1, gl.FLOAT, false, 16, 12);
      glSprite = { canvas: c, gl, prog, vao, vbo, uploadedYear: -1, count: 0 };
      return glSprite;
    } catch (_e) {
      glSprite = false;
      return false;
    }
  }

  function fetchXyzTile(yr, layer, z, tx, ty) {
    const key = `primary:${yr}:${layer}:${z}:${tx}:${ty}`;
    if (xyzTileCache.has(key)) {
      const hit = xyzTileCache.get(key);
      xyzTileCache.delete(key);
      xyzTileCache.set(key, hit);
      return hit;
    }
    if (!xyzInflight.has(key)) {
      xyzInflight.add(key);
      fetch(`/api/year/${yr}/tiles/${layer}/${z}/${tx}/${ty}?run=primary`)
        .then((res) => (res.ok ? res.arrayBuffer() : null))
        .then((ab) => {
          xyzInflight.delete(key);
          if (!ab || ab.byteLength !== 256 * 256 * 4) return;
          const off = document.createElement("canvas");
          off.width = 256;
          off.height = 256;
          off.getContext("2d").putImageData(new ImageData(new Uint8ClampedArray(ab), 256, 256), 0, 0);
          while (xyzTileCache.size >= 128) {
            xyzTileCache.delete(xyzTileCache.keys().next().value);
          }
          xyzTileCache.set(key, off);
          if (yr === currentYear && mode === "map") render();
        })
        .catch(() => xyzInflight.delete(key));
    }
    return null;
  }

  async function fetchAgentsBin(yr) {
    try {
      const res = await fetch(`/api/year/${yr}/agents.bin?run=primary`);
      if (!res.ok || yr !== currentYear) return null;
      const ab = await res.arrayBuffer();
      if (yr !== currentYear) return null;
      const count = Math.floor(ab.byteLength / 24);
      const dv = new DataView(ab);
      const ids = new Float64Array(count);
      const xs = new Uint16Array(count);
      const ys = new Uint16Array(count);
      const endos = new Float32Array(count);
      const locos = new Uint8Array(count);
      const vbuf = new Float32Array(count * 4);
      const buckets = new Map();
      for (let i = 0; i < count; i++) {
        const off = i * 24;
        const lo = dv.getUint32(off, true);
        const hi = dv.getUint32(off + 4, true);
        ids[i] = hi * 4294967296 + lo;
        const x = dv.getUint16(off + 8, true);
        const y = dv.getUint16(off + 10, true);
        const endo = dv.getFloat32(off + 12, true);
        const loco = dv.getUint8(off + 20);
        xs[i] = x; ys[i] = y; endos[i] = endo; locos[i] = loco;
        vbuf[i * 4] = x; vbuf[i * 4 + 1] = y; vbuf[i * 4 + 2] = endo; vbuf[i * 4 + 3] = loco;
        const bk = ((y >> 4) << 12) | (x >> 4);
        let arr = buckets.get(bk);
        if (!arr) { arr = []; buckets.set(bk, arr); }
        arr.push(i);
      }
      agentsBin = { year: yr, count, ids, xs, ys, endos, locos, vbuf };
      mapSpatialBuckets = buckets;
      if (glSprite && glSprite !== false) glSprite.uploadedYear = -1;
      return agentsBin;
    } catch (_err) {
      return null;
    }
  }

  async function loadYearData(yr) {
    const reqYr = yr;
    try {
      if (mode === "map") {
        const ps = [fetchRaster(yr, baseLayer, "primary")];
        if (commLayers.dialect) ps.push(fetchRaster(yr, "culture", "primary"));
        for (const [k, on] of Object.entries(heatLayers)) {
          if (on) ps.push(fetchRaster(yr, k, "primary"));
        }
        const ovP = fetch(`/api/year/${yr}/overlay?run=primary`).then((r) => (r.ok ? r.json() : null));
        const binP = fetchAgentsBin(yr);
        await Promise.all(ps);
        const [nextOv] = await Promise.all([ovP, binP]);
        if (reqYr !== currentYear) return;
        overlay = nextOv;
        render();
      } else if (mode === "agents") {
        const res = await fetch(`/api/network/${yr}?run=primary`);
        if (reqYr !== currentYear) return;
        netData = res.ok ? await res.json() : null;
        hoveredNetNode = null;
        pinnedNetNode = null;
        hoveredFactionId = null;
        initAgentLayout(true);
        render();
      } else if (mode === "culture") {
        const res = await fetch(`/api/culture/${yr}?run=primary`);
        if (reqYr !== currentYear) return;
        cultData = res.ok ? await res.json() : null;
        cultScrollY = 0;
        render();
      } else if (mode === "lab") {
        const [ra, rb] = await Promise.all([
          fetchRaster(yr, labLayer, "primary"),
          meta && meta.has_compare ? fetchRaster(yr, labLayer, "compare") : Promise.resolve(null),
        ]);
        if (reqYr !== currentYear) return;
        labRasterA = ra;
        labRasterB = rb;
        render();
      }
    } catch (_err) {
      hoverStatus = `DATA LOAD ERROR FOR Y${String(yr).padStart(3, "0")} · CHECK LOCAL SERVER`;
      render();
    }
  }

  async function inspectEntity(url) {
    const w = getWin("inspect");
    w.open = true;
    w.min = false;
    w.scroll = 0;
    bringToFront(w);
    try {
      const res = await fetch(url);
      if (!res.ok) {
        inspectData = {
          kind: "error",
          title: "NO RECORD",
          subtitle: `HTTP ${res.status}`,
          text: { narrative: "No record exists for this selection in the current year.", field_journal: "", raw_evidence: "" },
          stats: [], items: [], links: [], path: [], glyphs: [], blueprint_nodes: [], blueprint_joints: [],
        };
        selectedPath = null;
        render();
        return;
      }
      inspectData = await res.json();
      if (inspectData.path && inspectData.path.length >= 2) {
        selectedPath = inspectData.path;
        selectedPathLabel = inspectData.title;
      } else {
        selectedPath = null;
        selectedPathLabel = "";
      }
      render();
    } catch (_err) {
      inspectData = {
        kind: "error",
        title: "CONNECTION ERROR",
        subtitle: "LOCAL SERVER UNREACHABLE",
        text: { narrative: "Unable to fetch entity details from the local server.", field_journal: "", raw_evidence: "" },
        stats: [], items: [], links: [], path: [], glyphs: [], blueprint_nodes: [], blueprint_joints: [],
      };
      selectedPath = null;
      render();
    }
  }

  function setYear(yr) {
    if (!meta || !meta.years.length) return;
    currentYear = yr;
    loadYearData(yr);
    render();
  }

  function switchMode(nextMode) {
    mode = nextMode;
    if (nextMode !== "agents") {
      stopAnimLoop();
    }
    if (nextMode === "map") {
      getWin("layers").open = true;
      getWin("labwin").open = false;
    } else if (nextMode === "agents") {
      getWin("layers").open = false;
      getWin("labwin").open = false;
      getWin("charts").open = false;
    } else if (nextMode === "culture") {
      getWin("layers").open = false;
      getWin("labwin").open = false;
    } else if (nextMode === "lab") {
      getWin("layers").open = false;
      getWin("labwin").open = true;
      bringToFront(getWin("labwin"));
      if (labData && labData.compare && labData.compare.aligned_years.length) {
        if (!labData.compare.aligned_years.includes(currentYear)) {
          currentYear = labData.compare.aligned_years[labData.compare.aligned_years.length - 1];
        }
      }
    }
    loadYearData(currentYear);
    render();
  }

  // --- MAP CAMERA ---
  function fitMapCamera() {
    if (!meta) return;
    const availW = W - 20;
    const availH = H - H_TOP - H_BOT - 12;
    mapCam.zoom = Math.max(0.5, Math.min(availW / meta.width, availH / meta.height) * 0.94);
    mapCam.x = meta.width / 2;
    mapCam.y = meta.height / 2;
  }
  function mapWorldToScreen(wx, wy) {
    return [(wx - mapCam.x) * mapCam.zoom + W / 2, (wy - mapCam.y) * mapCam.zoom + (H + H_TOP - H_BOT) / 2];
  }
  function mapScreenToWorld(sx, sy) {
    return [(sx - W / 2) / mapCam.zoom + mapCam.x, (sy - (H + H_TOP - H_BOT) / 2) / mapCam.zoom + mapCam.y];
  }

  // --- OBSIDIAN-STYLE ANIMATED CONSTELLATION ENGINE ---
  function isEdgeVisible(e) {
    return !!netEdgesOn[e.kind] || (e.kind === "co_parent" && !!netEdgesOn.genetic_similarity);
  }

  function rebuildActiveAdj() {
    simAdj.clear();
    simEdges = [];
    invalidateWebCache();
    if (!netData) return;
    const baseR = simNodeList.length > 1200 ? 2.4 : simNodeList.length > 600 ? 2.8 : 3.2;
    for (let i = 0; i < simNodeList.length; i++) {
      const n = simNodeList[i];
      n.deg = 0;
      simAdj.set(n.id, new Set());
    }
    for (let i = 0; i < netData.edges.length; i++) {
      const e = netData.edges[i];
      if (!isEdgeVisible(e)) continue;
      const a = simNodes.get(e.source);
      const b = simNodes.get(e.target);
      if (!a || !b) continue;
      simEdges.push({ srcIdx: a.idx, dstIdx: b.idx, kind: e.kind, raw: e });
      simAdj.get(e.source).add(e.target);
      simAdj.get(e.target).add(e.source);
    }
    for (let i = 0; i < simNodeList.length; i++) {
      const n = simNodeList[i];
      const s = simAdj.get(n.id);
      n.deg = s ? s.size : 0;
      n.r = Math.min(7.5, baseR + Math.sqrt(n.deg) * (simNodeList.length > 900 ? 0.42 : 0.58));
    }
  }

  function fitConstellationCamera() {
    if (!simNodeList.length) return;
    let minX = Infinity, maxX = -Infinity, minY = Infinity, maxY = -Infinity;
    for (let i = 0; i < simNodeList.length; i++) {
      const n = simNodeList[i];
      if (n.x < minX) minX = n.x;
      if (n.x > maxX) maxX = n.x;
      if (n.y < minY) minY = n.y;
      if (n.y > maxY) maxY = n.y;
    }
    const spanX = Math.max(140, maxX - minX + 140);
    const spanY = Math.max(140, maxY - minY + 140);
    const viewW = Math.max(280, W - 40);
    const viewH = Math.max(220, H - Y_SUB - H_BOT - H_FSTRIP - 20);
    netCam.zoom = Math.max(0.18, Math.min(1.6, Math.min(viewW / spanX, viewH / spanY) * 0.88));
    const cx = (minX + maxX) / 2;
    const cy = (minY + maxY) / 2;
    netCam.ox = W / 2 - cx * netCam.zoom;
    netCam.oy = Y_SUB + (H - Y_SUB - H_BOT - H_FSTRIP) / 2 - cy * netCam.zoom;
    invalidateWebCache();
  }

  function initAgentLayout(resetCam) {
    simNodes.clear();
    simNodeList = [];
    simEdges = [];
    simFactionAnchors.clear();
    simStaticBoxes = [];
    invalidateWebCache();
    if (!netData || !netData.nodes.length) return;

    const nodes = netData.nodes;
    const factions = netData.factions || [];
    if (nodeNext.length < nodes.length) nodeNext = new Int32Array(nodes.length);

    if (netLayout === "constellation") {
      // Scale constellation spacing smoothly for large populated campaigns (`N = 200..5,000+`)
      const golden = 2.399963229728653;
      const nonSol = factions.filter((f) => f.id !== "solitary");
      const baseSpacing = nodes.length > 900 ? 225 : 175;
      nonSol.forEach((f, idx) => {
        const ringR = idx === 0 ? 0 : baseSpacing * Math.sqrt(idx) * 1.18;
        const ang = idx * golden;
        simFactionAnchors.set(f.id, {
          x: Math.cos(ang) * ringR,
          y: Math.sin(ang) * ringR * 0.78,
          color: f.color_hex || "#38d9f5",
          count: f.member_count,
        });
      });
      const solF = factions.find((f) => f.id === "solitary");
      if (solF) {
        const outerR = Math.max(280, baseSpacing * Math.sqrt(Math.max(1, nonSol.length)) * 1.38);
        simFactionAnchors.set("solitary", { x: outerR, y: 0, color: "#7c94a8", count: solF.member_count });
      }

      const perGroupIdx = new Map();
      for (let i = 0; i < nodes.length; i++) {
        const nd = nodes[i];
        const g = nd.group || "solitary";
        const anchor = simFactionAnchors.get(g) || { x: 0, y: 0, color: nd.color_hex || "#38d9f5", count: 1 };
        const gi = perGroupIdx.get(g) || 0;
        perGroupIdx.set(g, gi + 1);
        const rad = 16 + Math.sqrt(gi + 1) * 13;
        const ang = gi * golden;
        const sn = {
          idx: i,
          id: nd.id,
          nd,
          x: anchor.x + Math.cos(ang) * rad,
          y: anchor.y + Math.sin(ang) * rad,
          vx: 0,
          vy: 0,
          deg: 0,
          r: 4,
          group: g,
          color: nd.color_hex || anchor.color || "#38d9f5",
          fade: 0.92,
        };
        simNodes.set(nd.id, sn);
        simNodeList.push(sn);
      }
      rebuildActiveAdj();
      simAlpha = 0.85;
      const warmSteps = nodes.length > 1500 ? 18 : 26;
      for (let k = 0; k < warmSteps; k++) stepConstellationPhysics();
      simAlpha = 0.36;
      if (resetCam) fitConstellationCamera();
      ensureAnimLoop();
    } else if (netLayout === "map") {
      const mw = meta ? meta.width : 256;
      const mh = meta ? meta.height : 256;
      const areaW = Math.max(320, W - 120);
      const areaH = Math.max(260, H - Y_SUB - H_BOT - H_FSTRIP - 40);
      const sc = Math.min(areaW / mw, areaH / mh) * 0.9;
      const ox = (W - mw * sc) / 2;
      const oy = Y_SUB + 20 + (areaH - mh * sc) / 2;
      simStaticBoxes.push({ x: ox, y: oy, w: mw * sc, h: mh * sc, label: "WORLD COORDINATES" });
      for (let i = 0; i < nodes.length; i++) {
        const nd = nodes[i];
        const sn = {
          idx: i, id: nd.id, nd,
          x: ox + nd.x * sc, y: oy + nd.y * sc,
          vx: 0, vy: 0, deg: 0, r: nodes.length > 900 ? 3.0 : 4.2,
          group: nd.group || "solitary",
          color: nd.color_hex || "#38d9f5",
          fade: 0.92,
        };
        simNodes.set(nd.id, sn);
        simNodeList.push(sn);
      }
      rebuildActiveAdj();
      simAlpha = 0;
      if (resetCam) { netCam.ox = 0; netCam.oy = 0; netCam.zoom = 1.0; }
    } else if (netLayout === "generation") {
      const byGen = new Map();
      for (let i = 0; i < nodes.length; i++) {
        const nd = nodes[i];
        const g = nd.generation || 0;
        if (!byGen.has(g)) byGen.set(g, []);
        byGen.get(g).push({ nd, idx: i });
      }
      const gens = Array.from(byGen.keys()).sort((a, b) => a - b);
      const areaX = 28;
      const areaY = Y_SUB + 16;
      const areaW = Math.max(400, W - 56);
      const areaH = Math.max(260, H - Y_SUB - H_BOT - H_FSTRIP - 32);
      const colW = Math.max(120, areaW / Math.max(1, gens.length));
      gens.forEach((g, gi) => {
        const list = byGen.get(g);
        const bx = areaX + gi * colW + 4;
        const bw = colW - 8;
        simStaticBoxes.push({ x: bx, y: areaY, w: bw, h: areaH, label: `GEN ${g} (${list.length})` });
        const cols = Math.max(1, Math.floor((bw - 20) / (list.length > 150 ? 12 : 18)));
        const rows = Math.max(1, Math.ceil(list.length / cols));
        const stepX = (bw - 24) / Math.max(1, cols);
        const stepY = Math.max(8, (areaH - 42) / Math.max(1, rows));
        list.forEach(({ nd, idx }, i) => {
          const sn = {
            idx, id: nd.id, nd,
            x: bx + 12 + (i % cols + 0.5) * stepX,
            y: areaY + 32 + (Math.floor(i / cols) + 0.5) * stepY,
            vx: 0, vy: 0, deg: 0, r: nodes.length > 900 ? 3.0 : 4.2,
            group: nd.group || "solitary",
            color: nd.color_hex || "#38d9f5",
            fade: 0.92,
          };
          simNodes.set(nd.id, sn);
          simNodeList.push(sn);
        });
      });
      rebuildActiveAdj();
      simAlpha = 0;
      if (resetCam) { netCam.ox = 0; netCam.oy = 0; netCam.zoom = 1.0; }
    }
  }

  function stepConstellationPhysics() {
    if (!simNodeList.length || netLayout !== "constellation") return;
    const nLen = simNodeList.length;
    const alpha = Math.max(0.02, simAlpha);
    invalidateWebCache();

    // 1. Zero-allocation integer linked-list spatial hash repulsion (O(N) -> 60 FPS for 5,000+ nodes!)
    const cellSz = 56;
    gridHead.fill(-1);
    for (let i = 0; i < nLen; i++) {
      const a = simNodeList[i];
      const cx = Math.floor(a.x / cellSz);
      const cy = Math.floor(a.y / cellSz);
      const h = ((Math.imul(cx, 73856093) ^ Math.imul(cy, 19349663)) >>> 0) & (GRID_BUCKETS - 1);
      nodeNext[i] = gridHead[h];
      gridHead[h] = i;
    }

    const repulseK = 420 * alpha;
    const maxDistSq = cellSz * cellSz * 2.2;
    for (let i = 0; i < nLen; i++) {
      const a = simNodeList[i];
      const cx = Math.floor(a.x / cellSz);
      const cy = Math.floor(a.y / cellSz);
      for (let ox = -1; ox <= 1; ox++) {
        for (let oy = -1; oy <= 1; oy++) {
          const h = ((Math.imul(cx + ox, 73856093) ^ Math.imul(cy + oy, 19349663)) >>> 0) & (GRID_BUCKETS - 1);
          let j = gridHead[h];
          let steps = 0;
          while (j !== -1 && steps < 28) {
            steps++;
            if (j !== i) {
              const b = simNodeList[j];
              let dx = a.x - b.x;
              let dy = a.y - b.y;
              let d2 = dx * dx + dy * dy;
              if (d2 <= maxDistSq) {
                if (d2 < 4) { dx = 1.5; dy = 0.8; d2 = 4; }
                const f = repulseK / (d2 + 36);
                const invD = 1 / Math.sqrt(d2);
                a.vx += dx * invD * f;
                a.vy += dy * invD * f;
              }
            }
            j = nodeNext[j];
          }
        }
      }
    }

    // 2. Integer-indexed active edge springs (zero string Map lookups!)
    for (let i = 0; i < simEdges.length; i++) {
      const e = simEdges[i];
      const a = simNodeList[e.srcIdx];
      const b = simNodeList[e.dstIdx];
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dist = Math.sqrt(dx * dx + dy * dy) || 0.01;
      const sameGroup = a.group === b.group;
      const targetLen = sameGroup ? 34 : 175;
      const k = (sameGroup ? 0.022 : 0.0045) * alpha;
      const pull = (dist - targetLen) * k;
      const fx = (dx / dist) * pull;
      const fy = (dy / dist) * pull;
      a.vx += fx; a.vy += fy;
      b.vx -= fx; b.vy -= fy;
    }

    // 3. Faction constellation gravity + inter-faction galaxy separation
    if (simFactionAnchors.size > 1) {
      const fList = Array.from(simFactionAnchors.values());
      for (let i = 0; i < fList.length; i++) {
        for (let j = i + 1; j < fList.length; j++) {
          const fa = fList[i], fb = fList[j];
          const dx = fb.x - fa.x;
          const dy = fb.y - fa.y;
          const d2 = dx * dx + dy * dy;
          if (d2 > 1 && d2 < 240 * 240) {
            const d = Math.sqrt(d2);
            const push = ((240 - d) / 240) * 0.45 * alpha;
            const px = (dx / d) * push, py = (dy / d) * push;
            fa.x -= px; fa.y -= py;
            fb.x += px; fb.y += py;
          }
        }
      }
    }

    for (let i = 0; i < nLen; i++) {
      const a = simNodeList[i];
      if (a === dragSimNode) {
        a.vx = 0; a.vy = 0;
        continue;
      }
      const anchor = simFactionAnchors.get(a.group);
      if (anchor) {
        a.vx += (anchor.x - a.x) * 0.024 * alpha;
        a.vy += (anchor.y - a.y) * 0.024 * alpha;
      } else {
        a.vx += -a.x * 0.008 * alpha;
        a.vy += -a.y * 0.008 * alpha;
      }
      a.vx *= 0.80;
      a.vy *= 0.80;
      const spd = Math.hypot(a.vx, a.vy);
      if (spd > 14) {
        a.vx = (a.vx / spd) * 14;
        a.vy = (a.vy / spd) * 14;
      }
      a.x += a.vx;
      a.y += a.vy;
    }

    if (!dragSimNode) {
      simAlpha *= 0.980;
      if (simAlpha < 0.0025) simAlpha = 0;
    }
  }

  function stepFocusFades() {
    const activeNode = hoveredNetNode || pinnedNetNode;
    const activeSet = activeNode ? simAdj.get(activeNode.id) : null;
    let moving = false;
    for (let i = 0; i < simNodeList.length; i++) {
      const n = simNodeList[i];
      let target = 0.92;
      if (activeNode) {
        target = (n.id === activeNode.id || (activeSet && activeSet.has(n.id))) ? 1.0 : 0.11;
      } else if (hoveredFactionId) {
        target = n.group === hoveredFactionId ? 1.0 : 0.11;
      }
      const diff = target - n.fade;
      if (Math.abs(diff) > 0.012) {
        n.fade += diff * 0.24;
        moving = true;
      } else {
        n.fade = target;
      }
    }
    return moving;
  }

  function ensureAnimLoop() {
    if (rafId !== null) return;
    const tick = () => {
      rafId = null;
      if (mode !== "agents") return;
      const physActive = netLayout === "constellation" && (simAlpha > 0.002 || !!dragSimNode);
      if (physActive) stepConstellationPhysics();
      const fadeActive = stepFocusFades();
      render();
      if (physActive || fadeActive) {
        rafId = requestAnimationFrame(tick);
      }
    };
    rafId = requestAnimationFrame(tick);
  }

  function stopAnimLoop() {
    if (rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  // Screen-space bounding-box de-confliction with radial spiral offset search + leader tick
  function placeLabelOffset(placed, cx, cy, lw, lh, allowOffset) {
    const offsets = allowOffset
      ? [[0, 0], [0, -19], [0, 19], [58, 0], [-58, 0], [46, -19], [-46, -19], [46, 19], [-46, 19], [0, -36], [0, 36]]
      : [[0, 0]];
    for (let k = 0; k < offsets.length; k++) {
      const ox = offsets[k][0], oy = offsets[k][1];
      const x = Math.max(4, Math.min(W - lw - 4, Math.floor(cx + ox - lw / 2)));
      const y = Math.max(H_TOP + 4, Math.min(H - H_BOT - lh - 4, Math.floor(cy + oy - lh / 2)));
      let hit = false;
      for (let i = 0; i < placed.length; i++) {
        const b = placed[i];
        if (x < b.x + b.w + 3 && x + lw + 3 > b.x && y < b.y + b.h + 2 && y + lh + 2 > b.y) {
          hit = true;
          break;
        }
      }
      if (!hit) {
        placed.push({ x, y, w: lw, h: lh });
        return { x, y, nudged: k > 0 };
      }
    }
    return null;
  }

  function placeLabelNoOverlap(placed, x, y, w, h) {
    for (let i = 0; i < placed.length; i++) {
      const b = placed[i];
      if (x < b.x + b.w + 3 && x + w + 3 > b.x && y < b.y + b.h + 2 && y + h + 2 > b.y) {
        return false;
      }
    }
    placed.push({ x, y, w, h });
    return true;
  }

  // --- BACKDROP RENDERERS ---
  function drawMapBackdrop() {
    rect(0, H_TOP, W, H - H_TOP - H_BOT, PAL.mapBg);
    if (!meta) {
      PF.draw(ctx, "LOADING WORLD ARCHIVE...", 24, H_TOP + 24, "#55ffff", 2);
      return;
    }
    const [x0, y0] = mapWorldToScreen(0, 0);
    const drawW = meta.width * mapCam.zoom;
    const drawH = meta.height * mapCam.zoom;
    ctx.imageSmoothingEnabled = false;

    const baseR = rasterCache.get(`primary:${currentYear}:${baseLayer}`);
    if (baseR) {
      ctx.drawImage(baseR.canvas, Math.floor(x0), Math.floor(y0), Math.ceil(drawW), Math.ceil(drawH));
    }
    if (meta.width >= 512 && mapCam.zoom >= 1.2) {
      const z = Math.min(4, Math.max(0, Math.floor(Math.log2(Math.max(1, (meta.width * mapCam.zoom) / 256)))));
      const nT = 1 << z;
      const span = meta.width / nT;
      const [wx0, wy0] = mapScreenToWorld(0, H_TOP);
      const [wx1, wy1] = mapScreenToWorld(W, H - H_BOT);
      const tx0 = Math.max(0, Math.floor(wx0 / span)), tx1 = Math.min(nT - 1, Math.floor(wx1 / span));
      const ty0 = Math.max(0, Math.floor(wy0 / span)), ty1 = Math.min(nT - 1, Math.floor(wy1 / span));
      if ((tx1 - tx0 + 1) * (ty1 - ty0 + 1) <= 36) {
        for (let ty = ty0; ty <= ty1; ty++) {
          for (let tx = tx0; tx <= tx1; tx++) {
            const tc = fetchXyzTile(currentYear, baseLayer, z, tx, ty);
            if (tc) {
              const [sxA, syA] = mapWorldToScreen(tx * span, ty * span);
              const [sxB, syB] = mapWorldToScreen((tx + 1) * span, (ty + 1) * span);
              ctx.drawImage(tc, Math.floor(sxA), Math.floor(syA), Math.ceil(sxB - sxA), Math.ceil(syB - syA));
            }
          }
        }
      }
    }

    // Multi-Color 4x4 Bayer Cultural Atlas raster (replaces yellow polygon soup!)
    if (commLayers.dialect) {
      const cultR = rasterCache.get(`primary:${currentYear}:culture`);
      if (cultR) {
        ctx.drawImage(cultR.canvas, Math.floor(x0), Math.floor(y0), Math.ceil(drawW), Math.ceil(drawH));
      }
    }

    for (const [k, on] of Object.entries(heatLayers)) {
      if (!on) continue;
      const r = rasterCache.get(`primary:${currentYear}:${k}`);
      if (r) ctx.drawImage(r.canvas, Math.floor(x0), Math.floor(y0), Math.ceil(drawW), Math.ceil(drawH));
    }

    // Crisp 1px map frame
    ctx.strokeStyle = "#486880";
    ctx.lineWidth = 1;
    ctx.strokeRect(Math.floor(x0) - 0.5, Math.floor(y0) - 0.5, Math.ceil(drawW) + 1, Math.ceil(drawH) + 1);

    if (overlay) {
      const placedLabels = [];
      const communities = overlay.communities || [];

      // 1a. Per-cluster colored Co-Habitation (Spatial DBSCAN) dashed double-stroked zones
      for (const c of communities) {
        if (c.layer !== "spatial") continue;
        if (!commLayers.spatial || !c.hull || c.hull.length < 3) continue;
        const col = c.color_hex || "#f08cff";
        ctx.save();
        ctx.beginPath();
        c.hull.forEach(([hx, hy], idx) => {
          const [sx, sy] = mapWorldToScreen(hx, hy);
          if (idx === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
        });
        ctx.closePath();
        ctx.fillStyle = getHatchPattern(col, false);
        ctx.fill();

        ctx.lineJoin = "miter";
        ctx.strokeStyle = "rgba(8, 12, 20, 0.92)";
        ctx.lineWidth = 4.5;
        ctx.setLineDash([]);
        ctx.stroke();

        ctx.strokeStyle = col;
        ctx.lineWidth = 2.0;
        ctx.setLineDash([9, 4]);
        ctx.stroke();
        ctx.setLineDash([]);
        ctx.restore();
      }

      // 1b. Social Bonds: clean macro inter-faction trust bridges, short local tethers, and scaled faction hubs
      if (commLayers.social) {
        const activeHub = hoveredMapHub || pinnedMapHub;
        const bridges = overlay.social_bridges || [];
        const links = overlay.social_links || [];

        // Subtle short intra-cluster neighborhood tethers (`dist <= 28`), bright only for focused hub
        if (links.length) {
          ctx.save();
          for (let i = 0; i < links.length; i++) {
            const lk = links[i];
            if (activeHub && lk.faction_id !== activeHub) continue;
            const [sx1, sy1] = mapWorldToScreen(lk.x1 + 0.5, lk.y1 + 0.5);
            const [sx2, sy2] = mapWorldToScreen(lk.x2 + 0.5, lk.y2 + 0.5);
            ctx.globalAlpha = activeHub ? 0.55 : 0.18;
            ctx.strokeStyle = lk.color_hex || "#44ffff";
            ctx.lineWidth = activeHub ? 1.5 : 1.0;
            ctx.beginPath();
            ctx.moveTo(sx1, sy1);
            ctx.lineTo(sx2, sy2);
            ctx.stroke();
          }
          ctx.restore();
        }

        // Weighted inter-faction trust bridges between major faction hubs (<= 24 readable arteries!)
        if (bridges.length) {
          let maxCount = 1;
          for (let i = 0; i < bridges.length; i++) {
            if (bridges[i].count > maxCount) maxCount = bridges[i].count;
          }
          ctx.save();
          const badgeList = [];
          for (let i = 0; i < bridges.length; i++) {
            const b = bridges[i];
            const touches = activeHub && (b.from_id === activeHub || b.to_id === activeHub);
            const alpha = activeHub ? (touches ? 0.94 : 0.08) : 0.68;
            const widthPx = 1.4 + 3.6 * Math.sqrt(b.count / maxCount);
            const [sx1, sy1] = mapWorldToScreen(b.x1, b.y1);
            const [sx2, sy2] = mapWorldToScreen(b.x2, b.y2);
            const dx = sx2 - sx1, dy = sy2 - sy1;
            const len = Math.hypot(dx, dy) || 1;
            const bend = Math.min(34, len * 0.16);
            const mx = (sx1 + sx2) * 0.5 - (dy / len) * bend;
            const my = (sy1 + sy2) * 0.5 + (dx / len) * bend;
            const col = b.color_hex || "#38d9f5";

            // Dark casing + crisp colored bridge ribbon
            ctx.globalAlpha = alpha * 0.85;
            ctx.strokeStyle = "rgba(6, 10, 16, 0.92)";
            ctx.lineWidth = widthPx + 2.2;
            ctx.beginPath();
            ctx.moveTo(sx1, sy1);
            ctx.quadraticCurveTo(mx, my, sx2, sy2);
            ctx.stroke();

            ctx.globalAlpha = alpha;
            ctx.strokeStyle = col;
            ctx.lineWidth = widthPx;
            ctx.beginPath();
            ctx.moveTo(sx1, sy1);
            ctx.quadraticCurveTo(mx, my, sx2, sy2);
            ctx.stroke();

            if (touches || (!activeHub && i < 6)) {
              const bx = 0.25 * sx1 + 0.5 * mx + 0.25 * sx2;
              const by = 0.25 * sy1 + 0.5 * my + 0.25 * sy2;
              badgeList.push({ x: bx, y: by, lbl: `${b.count}`, col });
            }
          }
          ctx.globalAlpha = 1.0;
          for (const bd of badgeList) {
            const lw = PF.measureSmall(bd.lbl) + 8;
            const lx = Math.round(bd.x - lw / 2);
            const ly = Math.round(bd.y - 6);
            rect(lx - 1, ly - 1, lw + 2, 13, bd.col);
            rect(lx, ly, lw, 11, "#0b111c");
            PF.drawSmall(ctx, bd.lbl, lx + 4, ly + 2, bd.col);
          }
          ctx.restore();
        }

        // Focused faction: draw geographic spoke rays & glowing rings on its actual member positions!
        if (activeHub && overlay.agents) {
          const hubC = communities.find((c) => c.id === activeHub);
          if (hubC) {
            const pt = hubC.core_point || hubC.centroid;
            const [hx, hy] = mapWorldToScreen(pt[0], pt[1]);
            const col = hubC.color_hex || "#44ffff";
            ctx.save();
            ctx.strokeStyle = col;
            ctx.globalAlpha = 0.42;
            ctx.lineWidth = 1.1;
            ctx.beginPath();
            for (let i = 0; i < overlay.agents.length; i++) {
              const ag = overlay.agents[i];
              if (ag.social_id !== activeHub) continue;
              const [ax, ay] = mapWorldToScreen(ag.x + 0.5, ag.y + 0.5);
              ctx.moveTo(hx, hy);
              ctx.lineTo(ax, ay);
            }
            ctx.stroke();
            ctx.globalAlpha = 0.95;
            for (let i = 0; i < overlay.agents.length; i++) {
              const ag = overlay.agents[i];
              if (ag.social_id !== activeHub) continue;
              const [ax, ay] = mapWorldToScreen(ag.x + 0.5, ag.y + 0.5);
              rect(Math.round(ax) - 4, Math.round(ay) - 4, 9, 9, col);
            }
            ctx.restore();
          }
        }

        // Scaled solid faction hub nodes (radius ~ sqrt(member_count)) so large factions stand out immediately!
        for (const c of communities) {
          if (c.layer !== "social") continue;
          const pt = c.core_point || c.centroid;
          const [cx, cy] = mapWorldToScreen(pt[0], pt[1]);
          const col = c.color_hex || "#44ffff";
          const isLit = activeHub === c.id;
          const isMajor = c.member_count >= 5 || isLit || mapCam.zoom >= 4.0;
          if (!isMajor && activeHub) continue;
          const hubR = isLit
            ? Math.max(7, Math.min(16, 4 + Math.sqrt(c.member_count) * 1.5))
            : Math.max(3.5, Math.min(13, 2.0 + Math.sqrt(c.member_count) * 1.35));
          ctx.save();
          ctx.globalAlpha = activeHub && !isLit ? 0.45 : 0.95;
          ctx.fillStyle = "rgba(6, 10, 16, 0.92)";
          ctx.beginPath(); ctx.arc(cx, cy, hubR + 1.5, 0, Math.PI * 2); ctx.fill();
          ctx.fillStyle = col;
          ctx.beginPath(); ctx.arc(cx, cy, hubR - 1.0, 0, Math.PI * 2); ctx.fill();
          ctx.strokeStyle = isLit ? "#ffffff" : "rgba(6, 10, 16, 0.95)";
          ctx.lineWidth = isLit ? 2.2 : 1.4;
          ctx.beginPath(); ctx.arc(cx, cy, hubR, 0, Math.PI * 2); ctx.stroke();
          ctx.restore();
        }
      }

      // 2. Pixel sprites for physical assemblies
      if (spriteLayers.assemblies) {
        for (const a of overlay.assemblies || []) {
          const [sx, sy] = mapWorldToScreen(a.x, a.y);
          const ix = Math.floor(sx);
          const iy = Math.floor(sy);
          const sz = Math.min(5, 2 + Math.floor(a.nodes / 3));
          rect(ix - sz, iy - sz, sz * 2 + 1, sz * 2 + 1, "#000000");
          rect(ix - sz + 1, iy - sz + 1, sz * 2 - 1, sz * 2 - 1, "#d98218");
          if (a.hollow) rect(ix, iy, 2, 2, "#55ffff");
        }
      }

      // 3. WebGL2 instanced sprites for large populations (falls back to 2D pixel sprites)
      if (spriteLayers.agents) {
        const useGl = agentsBin && agentsBin.year === currentYear && agentsBin.count > 0 && initGlSprites();
        if (useGl && glSprite && glSprite.canvas) {
          const g = glSprite;
          const gl = g.gl;
          if (g.canvas.width !== W || g.canvas.height !== H) {
            g.canvas.width = W; g.canvas.height = H;
          }
          gl.viewport(0, 0, W, H);
          gl.clearColor(0, 0, 0, 0);
          gl.clear(gl.COLOR_BUFFER_BIT);
          gl.useProgram(g.prog);
          gl.bindVertexArray(g.vao);
          if (g.uploadedYear !== currentYear) {
            gl.bindBuffer(gl.ARRAY_BUFFER, g.vbo);
            gl.bufferData(gl.ARRAY_BUFFER, agentsBin.vbuf, gl.STATIC_DRAW);
            g.uploadedYear = currentYear;
            g.count = agentsBin.count;
          }
          gl.uniform2f(gl.getUniformLocation(g.prog, "uRes"), W, H);
          gl.uniform2f(gl.getUniformLocation(g.prog, "uCam"), mapCam.x, mapCam.y);
          gl.uniform1f(gl.getUniformLocation(g.prog, "uZoom"), mapCam.zoom);
          gl.uniform1f(gl.getUniformLocation(g.prog, "uTopBot"), (H + H_TOP - H_BOT) / 2);
          gl.drawArrays(gl.POINTS, 0, g.count);
          ctx.drawImage(g.canvas, 0, 0);
        } else {
          for (const ag of overlay.agents || []) {
            const [sx, sy] = mapWorldToScreen(ag.x, ag.y);
            const ix = Math.floor(sx);
            const iy = Math.floor(sy);
            const col = ag.endo >= 0.6 ? "#ff5566" : ag.endo <= 0.35 ? "#44ee88" : "#ffdd44";
            if (ag.loco === 1) {
              rect(ix - 3, iy - 1, 7, 3, "#000000");
              rect(ix - 1, iy - 3, 3, 7, "#000000");
              rect(ix - 2, iy, 5, 1, col);
              rect(ix, iy - 2, 1, 5, col);
              rect(ix - 1, iy - 1, 3, 3, col);
            } else if (ag.loco === 2) {
              rect(ix - 3, iy + 1, 7, 2, "#000000");
              rect(ix - 2, iy - 1, 5, 2, "#000000");
              rect(ix - 1, iy - 3, 3, 2, "#000000");
              rect(ix - 2, iy + 1, 5, 1, col);
              rect(ix - 1, iy - 1, 3, 2, col);
              rect(ix, iy - 2, 1, 1, col);
            } else {
              rect(ix - 3, iy - 3, 7, 7, "#000000");
              rect(ix - 2, iy - 2, 5, 5, col);
              rect(ix - 1, iy - 1, 2, 2, "#ffffff");
            }
          }
        }
      }

      // 4. Bold spiral-nudged labels (show major/focused social hubs at overview zoom; all when zoomed >= 4x)
      const activeSocialHub = hoveredMapHub || pinnedMapHub;
      const labelComms = communities
        .filter((c) => commLayers[c.layer] && (c.layer !== "social" || c.member_count >= 5 || c.id === activeSocialHub || mapCam.zoom >= 4.0))
        .slice()
        .sort((a, b) => {
          const pr = (c) => (c.layer === "dialect" ? 2 : c.layer === "spatial" ? 1 : 0);
          return pr(b) - pr(a) || b.member_count - a.member_count;
        });
      for (const c of labelComms) {
        const pt = c.core_point || c.centroid;
        const [cx, cy] = mapWorldToScreen(pt[0], pt[1]);
        const lbl = `${c.id}(${c.member_count})`;
        const isDialect = c.layer === "dialect";
        const col = c.color_hex || (c.layer === "spatial" ? "#f08cff" : "#44ffff");
        const sw = isDialect ? 10 : 0;
        const lw = PF.measureSmall(lbl) + 10 + sw;
        const lh = 13;
        const pos = placeLabelOffset(placedLabels, cx, cy, lw, lh, isDialect || c.member_count >= 12);
        if (!pos) continue;
        if (pos.nudged) {
          ctx.save();
          ctx.strokeStyle = col;
          ctx.lineWidth = 1;
          ctx.beginPath();
          ctx.moveTo(cx, cy);
          ctx.lineTo(pos.x + lw / 2, pos.y + lh / 2);
          ctx.stroke();
          rect(cx - 2, cy - 2, 4, 4, col);
          ctx.restore();
        }
        rect(pos.x - 1, pos.y - 1, lw + 2, lh + 2, col);
        rect(pos.x, pos.y, lw, lh, "rgba(8, 14, 22, 0.94)");
        if (isDialect) {
          rect(pos.x + 3, pos.y + 3, 7, 7, col);
        }
        PF.drawSmall(ctx, lbl, pos.x + 4 + sw, pos.y + 3, col);
      }
    }

    // Selected entity cross-year migration/life breadcrumb path
    if (selectedPath && selectedPath.length >= 2) {
      ctx.save();
      ctx.strokeStyle = "#000000";
      ctx.lineWidth = 4;
      ctx.beginPath();
      selectedPath.forEach((pt, idx) => {
        const [sx, sy] = mapWorldToScreen(pt[1], pt[2]);
        if (idx === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
      });
      ctx.stroke();
      ctx.strokeStyle = "#ffff55";
      ctx.lineWidth = 2;
      ctx.stroke();
      selectedPath.forEach((pt) => {
        const [sx, sy] = mapWorldToScreen(pt[1], pt[2]);
        rect(sx - 4, sy - 4, 8, 8, "#000000");
        rect(sx - 3, sy - 3, 6, 6, "#ffff55");
      });
      ctx.restore();
    }
  }

  function drawAgentsBackdrop() {
    rect(0, H_TOP, W, H - H_TOP - H_BOT, PAL.graphBg);

    // Upscaled 1990s mode toolbar strip
    bevelRaised(0, H_TOP, W, H_SUB, PAL.face);
    let bx = 8;
    const by = H_TOP + 4;
    drawBtn(bx, by, 126, 26, "CONSTELLATION", netLayout === "constellation", () => {
      netLayout = "constellation"; initAgentLayout(true); render();
    }); bx += 130;
    drawBtn(bx, by, 104, 26, "GENERATION", netLayout === "generation", () => {
      netLayout = "generation"; initAgentLayout(true); render();
    }); bx += 108;
    drawBtn(bx, by, 84, 26, "MAP POS", netLayout === "map", () => {
      netLayout = "map"; initAgentLayout(true); render();
    }); bx += 92;

    const edgeToggles = [
      ["tom_positive", "TRUST", "#44ee88"],
      ["tom_fear", "FEAR", "#ff5566"],
      [netData && netData.lineage_mode === "exact_provenance" ? "lineage" : "genetic_similarity", "LINEAGE", "#55ffff"],
      ["dialect", "DIALECT", "#ffbf30"],
    ];
    for (const [k, lbl, col] of edgeToggles) {
      const cw = PF.measure(lbl, 1) + 42;
      drawCheckbox(bx, H_TOP + 7, cw, lbl, !!netEdgesOn[k], col, () => {
        netEdgesOn[k] = !netEdgesOn[k];
        rebuildActiveAdj();
        if (netLayout === "constellation") { simAlpha = Math.max(simAlpha, 0.35); ensureAnimLoop(); }
        render();
      });
      bx += cw + 4;
    }

    drawBtn(bx, by, 46, 26, "FIT", false, () => {
      if (netLayout === "constellation") fitConstellationCamera();
      else { netCam.ox = 0; netCam.oy = 0; netCam.zoom = 1.0; }
      render();
    }); bx += 52;

    if (pinnedNetNode) {
      drawBtn(bx, by, 118, 26, `UNPIN ${pinnedNetNode.label}`, true, () => {
        pinnedNetNode = null;
        ensureAnimLoop();
        render();
      }, PAL.warn);
      bx += 124;
    }

    if (netData) {
      const badge = `${simNodeList.length} NODES · ${netData.lineage_mode === "exact_provenance" ? "SQLITE LINEAGE" : "GENOME64 SIM"}`;
      const bw = PF.measure(badge, 1);
      if (W - bw - 12 > bx) {
        PF.draw(ctx, badge, W - bw - 12, H_TOP + 12, PAL.titleOn, 1);
      }
    }

    if (!netData || !simNodeList.length) {
      PF.draw(ctx, "NO LIVING ORGANISMS IN THIS YEAR.", 30, Y_SUB + 30, "#ffbf30", 2);
      return;
    }

    const toS = (p) => [p.x * netCam.zoom + netCam.ox, p.y * netCam.zoom + netCam.oy];
    const graphH = Math.max(0, H - Y_SUB - H_BOT - H_FSTRIP);

    // Clip constellation strictly inside [0, Y_SUB, W, graphH]
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, Y_SUB, W, graphH);
    ctx.clip();

    // Subtle 1990s tactical grid dots in deep background
    ctx.fillStyle = "#122130";
    const gStep = 48;
    const gx0 = ((netCam.ox % gStep) + gStep) % gStep;
    const gy0 = ((netCam.oy % gStep) + gStep) % gStep;
    for (let gx = gx0; gx < W; gx += gStep) {
      for (let gy = Y_SUB + (gy0 % gStep); gy < Y_SUB + graphH; gy += gStep) {
        ctx.fillRect(Math.floor(gx), Math.floor(gy), 1, 1);
      }
    }

    // Static boxes for GENERATION / MAP POS layouts
    for (const box of simStaticBoxes) {
      const [x1, y1] = toS({ x: box.x, y: box.y });
      const bw = box.w * netCam.zoom;
      const bh = box.h * netCam.zoom;
      rect(x1, y1, bw, bh, "rgba(18, 30, 42, 0.72)");
      ctx.strokeStyle = "#2d4b63";
      ctx.lineWidth = 1;
      ctx.strokeRect(Math.floor(x1) + 0.5, Math.floor(y1) + 0.5, Math.floor(bw), Math.floor(bh));
      rect(x1, y1, bw, 20, "#1a2f42");
      PF.draw(ctx, box.label, x1 + 6, y1 + 5, "#9fd8ff", 1);
    }

    const activeNode = hoveredNetNode || pinnedNetNode;
    const activePeers = activeNode ? simAdj.get(activeNode.id) : null;
    const hasFocus = !!activeNode || !!hoveredFactionId;

    const EDGE_COL = {
      tom_positive: "#44ee88",
      tom_fear: "#ff5566",
      lineage: "#55ffff",
      genetic_similarity: "#66aaff",
      co_parent: "#ff88cc",
      dialect: "#ffbf30",
    };

    const hoveredReasons = [];
    if (hoveredNetNode) {
      for (let i = 0; i < simEdges.length; i++) {
        const e = simEdges[i].raw;
        if (e.source === hoveredNetNode.id) {
          hoveredReasons.push({ peer: e.target, kind: e.kind, reason: e.reason });
        } else if (e.target === hoveredNetNode.id) {
          hoveredReasons.push({ peer: e.source, kind: e.kind, reason: e.reason });
        }
      }
    }

    // 1. Batched & Offscreen-Cached Gossamer Edge Rendering (60 FPS for 2,000-5,000+ nodes!)
    const drawBatchedIdleWeb = (targetCtx, yOff) => {
      const byCol = new Map();
      const bridges = [];
      for (let i = 0; i < simEdges.length; i++) {
        const se = simEdges[i];
        const a = simNodeList[se.srcIdx];
        const b = simNodeList[se.dstIdx];
        const x1 = a.x * netCam.zoom + netCam.ox;
        const y1 = a.y * netCam.zoom + netCam.oy - yOff;
        const x2 = b.x * netCam.zoom + netCam.ox;
        const y2 = b.y * netCam.zoom + netCam.oy - yOff;
        if ((x1 < -40 && x2 < -40) || (x1 > W + 40 && x2 > W + 40) ||
            (y1 < (Y_SUB - yOff) - 40 && y2 < (Y_SUB - yOff) - 40) ||
            (y1 > (Y_SUB - yOff) + graphH + 40 && y2 > (Y_SUB - yOff) + graphH + 40)) {
          continue;
        }
        if (a.group !== b.group) {
          bridges.push(x1, y1, x2, y2);
        } else {
          let arr = byCol.get(a.color);
          if (!arr) { arr = []; byCol.set(a.color, arr); }
          arr.push(x1, y1, x2, y2);
        }
      }
      targetCtx.lineWidth = 1;
      targetCtx.globalAlpha = simNodeList.length > 1000 ? 0.065 : 0.10;
      for (const [col, coords] of byCol.entries()) {
        targetCtx.strokeStyle = col;
        targetCtx.beginPath();
        for (let i = 0; i < coords.length; i += 4) {
          targetCtx.moveTo(coords[i], coords[i + 1]);
          targetCtx.lineTo(coords[i + 2], coords[i + 3]);
        }
        targetCtx.stroke();
      }
      if (bridges.length) {
        targetCtx.globalAlpha = simNodeList.length > 1000 ? 0.14 : 0.21;
        targetCtx.strokeStyle = "#6898b8";
        targetCtx.beginPath();
        for (let i = 0; i < bridges.length; i += 4) {
          targetCtx.moveTo(bridges[i], bridges[i + 1]);
          targetCtx.lineTo(bridges[i + 2], bridges[i + 3]);
        }
        targetCtx.stroke();
      }
      targetCtx.globalAlpha = 1.0;
    };

    const curKey = `${W}x${graphH}|${netCam.ox.toFixed(1)},${netCam.oy.toFixed(1)},${netCam.zoom.toFixed(3)}|${simEdges.length}`;
    if (simAlpha === 0 && !dragSimNode) {
      if (webCacheDirty || webCacheKey !== curKey || webCacheCanvas.width !== W || webCacheCanvas.height !== graphH) {
        webCacheCanvas.width = Math.max(1, W);
        webCacheCanvas.height = Math.max(1, graphH);
        const wc = webCacheCanvas.getContext("2d");
        wc.clearRect(0, 0, webCacheCanvas.width, webCacheCanvas.height);
        drawBatchedIdleWeb(wc, Y_SUB);
        webCacheKey = curKey;
        webCacheDirty = false;
      }
      ctx.globalAlpha = hasFocus ? 0.20 : 1.0;
      ctx.drawImage(webCacheCanvas, 0, Y_SUB);
      ctx.globalAlpha = 1.0;
    } else if (!hasFocus) {
      drawBatchedIdleWeb(ctx, 0);
    }

    if (hasFocus) {
      // Stroke ONLY the focused node's or faction's connections batched by edge kind (~6 stroke calls!)
      const focByKind = new Map();
      for (let i = 0; i < simEdges.length; i++) {
        const se = simEdges[i];
        const a = simNodeList[se.srcIdx];
        const b = simNodeList[se.dstIdx];
        const isFoc = activeNode
          ? (a.id === activeNode.id || b.id === activeNode.id)
          : (a.group === hoveredFactionId || b.group === hoveredFactionId);
        if (!isFoc) continue;
        const [x1, y1] = toS(a);
        const [x2, y2] = toS(b);
        let arr = focByKind.get(se.kind);
        if (!arr) { arr = []; focByKind.set(se.kind, arr); }
        arr.push(x1, y1, x2, y2);
      }
      ctx.globalAlpha = 0.88;
      ctx.lineWidth = activeNode ? 1.8 : 1.25;
      for (const [kind, coords] of focByKind.entries()) {
        ctx.strokeStyle = EDGE_COL[kind] || "#cccccc";
        ctx.beginPath();
        for (let i = 0; i < coords.length; i += 4) {
          ctx.moveTo(coords[i], coords[i + 1]);
          ctx.lineTo(coords[i + 2], coords[i + 3]);
        }
        ctx.stroke();
      }
      ctx.globalAlpha = 1.0;
    }

    // 2. Draw crisp 1990s constellation nodes (colored by social faction, sized by degree!)
    const factionCom = new Map(); // group -> { sx, sy, cnt, color }
    for (let i = 0; i < simNodeList.length; i++) {
      const n = simNodeList[i];
      const [sx, sy] = toS(n);
      if (n.group !== "solitary") {
        let fc = factionCom.get(n.group);
        if (!fc) { fc = { sx: 0, sy: 0, cnt: 0, color: n.color }; factionCom.set(n.group, fc); }
        fc.sx += sx; fc.sy += sy; fc.cnt += 1;
      }
      if (sx < -20 || sx > W + 20 || sy < Y_SUB - 20 || sy > Y_SUB + graphH + 20) continue;

      const isHov = (hoveredNetNode && hoveredNetNode.id === n.id) || (pinnedNetNode && pinnedNetNode.id === n.id);
      const r = Math.max(2.5, n.r * Math.min(1.4, Math.max(0.75, Math.sqrt(netCam.zoom)))) + (isHov ? 2 : 0);
      const ir = Math.round(r);

      ctx.globalAlpha = n.fade;
      if (isHov) {
        rect(sx - ir - 2, sy - ir - 2, (ir + 2) * 2, (ir + 2) * 2, "#ffff55");
      }
      rect(sx - ir - 1, sy - ir - 1, (ir + 1) * 2, (ir + 1) * 2, "#050a0f");
      rect(sx - ir, sy - ir, ir * 2, ir * 2, n.color);
      // Crisp 1990s specular pixel highlight on hubs & hovered stars
      if (ir >= 4 || isHov) {
        rect(sx - ir + 1, sy - ir + 1, 2, 2, "#ffffff");
      }
    }
    ctx.globalAlpha = 1.0;

    // 3. Adaptive de-conflicted organism labels (always shown for focused ego-web, or when zoomed in!)
    const placedNodeLabels = [];
    if (activeNode || netCam.zoom >= 1.32 || simNodeList.length <= 45) {
      const candidates = activeNode
        ? simNodeList.filter((n) => n.id === activeNode.id || (activePeers && activePeers.has(n.id)))
        : simNodeList.slice().sort((a, b) => b.deg - a.deg);
      for (let i = 0; i < candidates.length; i++) {
        const n = candidates[i];
        const [sx, sy] = toS(n);
        if (sx < 0 || sx > W || sy < Y_SUB || sy > Y_SUB + graphH) continue;
        const lbl = n.nd.label;
        const lw = PF.measureSmall(lbl) + 6;
        const lx = Math.floor(sx + n.r + 4);
        const ly = Math.floor(sy - 5);
        const isMain = activeNode && n.id === activeNode.id;
        if (!isMain && !placeLabelNoOverlap(placedNodeLabels, lx, ly, lw, 11)) continue;
        rect(lx - 1, ly - 1, lw, 11, "rgba(7, 13, 20, 0.86)");
        PF.drawSmall(ctx, lbl, lx + 2, ly + 1, isMain ? "#ffff55" : "#eaf4fc");
      }
    }

    // 4. Floating Constellation Faction Labels (hoverable to illuminate entire faction!)
    simFactionLabels = [];
    if (netLayout === "constellation") {
      const fEntries = Array.from(factionCom.entries()).sort((a, b) => b[1].cnt - a[1].cnt);
      const placedF = [];
      for (const [fid, fc] of fEntries) {
        const cx = fc.sx / fc.cnt;
        const cy = fc.sy / fc.cnt;
        const lbl = `${fid} (${fc.cnt})`;
        const lw = PF.measure(lbl, 1) + 22;
        const lh = 19;
        const lx = Math.floor(cx - lw / 2);
        const ly = Math.floor(cy - lh / 2);
        if (lx + lw < 0 || lx > W || ly + lh < Y_SUB || ly > Y_SUB + graphH) continue;
        if (!placeLabelNoOverlap(placedF, lx, ly, lw, lh)) continue;
        const isLit = hoveredFactionId === fid;
        const dim = hasFocus && !isLit && (!activeNode || activeNode.group !== fid);
        ctx.globalAlpha = dim ? 0.25 : 0.94;
        rect(lx - 1, ly - 1, lw + 2, lh + 2, isLit ? "#ffff55" : fc.color);
        rect(lx, ly, lw, lh, isLit ? "#16293d" : "rgba(9, 17, 25, 0.88)");
        rect(lx + 4, ly + 5, 9, 9, fc.color);
        PF.draw(ctx, lbl, lx + 17, ly + 4, isLit ? "#ffff55" : "#ffffff", 1);
        simFactionLabels.push({ id: fid, x: lx, y: ly, w: lw, h: lh, color: fc.color, count: fc.cnt });
      }
      ctx.globalAlpha = 1.0;
    }

    ctx.restore(); // end constellation clip

    // 5. Bottom Hoverable Faction Strip (sweep mouse across factions to light up the whole web!)
    const stripY = H - H_BOT - H_FSTRIP;
    bevelRaised(0, stripY, W, H_FSTRIP, PAL.face);
    let fx = 8;
    PF.draw(ctx, "FACTIONS:", fx, stripY + 9, PAL.titleOn, 1);
    fx += PF.measure("FACTIONS:", 1) + 10;
    const factions = (netData.factions || []).slice(0, 14);
    for (const f of factions) {
      const lbl = f.id === "solitary" ? `SOLO(${f.member_count})` : `${f.id}(${f.member_count})`;
      const cw = PF.measure(lbl, 1) + 26;
      if (fx + cw > W - 10) break;
      const isLit = hoveredFactionId === f.id;
      if (isLit) {
        bevelSunken(fx, stripY + 3, cw, 24, "#16293d");
        rect(fx + 5, stripY + 9, 10, 10, f.color_hex || "#38d9f5");
        PF.draw(ctx, lbl, fx + 19, stripY + 9, "#ffff55", 1);
      } else {
        bevelRaised(fx, stripY + 3, cw, 24, PAL.face);
        rect(fx + 5, stripY + 9, 10, 10, PAL.dark);
        rect(fx + 6, stripY + 10, 8, 8, f.color_hex || "#38d9f5");
        PF.draw(ctx, lbl, fx + 19, stripY + 9, PAL.dark, 1);
      }
      simFactionLabels.push({ id: f.id, x: fx, y: stripY + 3, w: cw, h: 24, color: f.color_hex, count: f.member_count, isChip: true });
      if (f.id !== "solitary") {
        addHit(fx, stripY + 3, cw, 24, () => {
          inspectEntity(`/api/community/${encodeURIComponent(f.id)}?year=${currentYear}`);
        });
      }
      fx += cw + 4;
    }

    // 6. Hover tooltip explaining WHY the organism is connected
    if (hoveredNetNode) {
      const idToLabel = new Map(netData.nodes.map((n) => [n.id, n.label]));
      const rawLines = [
        `${hoveredNetNode.label} [${hoveredNetNode.group}] (${hoveredNetNode.kind})`,
        hoveredNetNode.detail,
      ];
      if (hoveredReasons.length) {
        rawLines.push("--- CONNECTIONS ---");
        for (const hr of hoveredReasons.slice(0, 6)) {
          rawLines.push(`${idToLabel.get(hr.peer) || hr.peer}: ${hr.reason}`);
        }
        if (hoveredReasons.length > 6) rawLines.push(`+ ${hoveredReasons.length - 6} more...`);
      } else {
        rawLines.push("No active edges for selected filters.");
      }
      const lines = [];
      for (const rl of rawLines) {
        for (const wl of PF.wrap(rl, 380, 1)) lines.push(wl);
      }
      const tw = Math.min(404, Math.max(...lines.map((l) => PF.measure(l, 1))) + 18);
      const th = lines.length * 14 + 14;
      const tx = Math.max(8, Math.min(W - tw - 12, mouse.x + 16));
      const ty = Math.min(stripY - th - 6, Math.max(Y_SUB + 6, mouse.y + 12));
      bevelRaised(tx, ty, tw, th, PAL.tooltip);
      lines.forEach((l, i) => PF.draw(ctx, l, tx + 8, ty + 7 + i * 14, i === 0 ? PAL.titleOn : PAL.dark, 1));
    }
  }

  function drawCultureBackdrop() {
    rect(0, H_TOP, W, H - H_TOP - H_BOT, PAL.graphBg);
    bevelRaised(0, H_TOP, W, H_SUB, PAL.face);
    let bx = 8;
    const cyChk = H_TOP + 7;
    drawCheckbox(bx, cyChk, 174, "MULTI-STEP ONLY", cultMultiOnly, "#44ee88", () => { cultMultiOnly = !cultMultiOnly; render(); }); bx += 178;
    drawCheckbox(bx, cyChk, 110, "SYMBOLS", cultShowSymbols, "#ffbf30", () => { cultShowSymbols = !cultShowSymbols; render(); }); bx += 114;
    drawCheckbox(bx, cyChk, 102, "HABITS", cultShowHabits, "#55ffff", () => { cultShowHabits = !cultShowHabits; render(); }); bx += 110;

    // Search box (click to type via hidden kbdBridge)
    const sbW = 248;
    bevelSunken(bx, H_TOP + 4, sbW, 26, cultSearchActive ? "#ffffcc" : PAL.well);
    const sLbl = cultSearch ? `FIND: ${cultSearch}_` : "CLICK TO FILTER GLYPHS...";
    PF.draw(ctx, sLbl.slice(0, 29), bx + 6, H_TOP + 11, cultSearch ? PAL.dark : PAL.sh, 1);
    addHit(bx, H_TOP + 4, sbW, 26, () => {
      cultSearchActive = true;
      kbdBridge.value = cultSearch;
      kbdBridge.focus();
      render();
    }, "text");
    if (cultSearch) {
      drawBtn(bx + sbW + 6, H_TOP + 4, 28, 26, "X", false, () => { cultSearch = ""; kbdBridge.value = ""; render(); });
    }

    if (!cultData) {
      PF.draw(ctx, "LOADING CULTURE & MIND DATA...", 30, Y_SUB + 30, "#55ffff", 2);
      return;
    }

    const q = cultSearch.trim().toLowerCase();
    const comms = cultData.nodes.filter((n) => n.kind === "community");
    const syms = cultShowSymbols
      ? cultData.nodes.filter((n) => n.kind === "symbol" && (!q || n.label.toLowerCase().includes(q) || n.detail.toLowerCase().includes(q)))
      : [];
    const habs = cultShowHabits
      ? cultData.nodes.filter((n) => n.kind === "habit" && (!cultMultiOnly || n.is_multi_step) && (!q || n.label.toLowerCase().includes(q)))
      : [];

    const padX = 24;
    const colGap = 64;
    const availW = Math.max(580, W - padX * 2 - 16);
    const colW = Math.floor((availW - colGap * 2) / 3);
    const c1X = padX;
    const c2X = c1X + colW + colGap;
    const c3X = c2X + colW + colGap;
    const headerY = Y_SUB + 10;
    const rowTop = headerY + 28;
    const rowH = 30;
    const barH = 46;
    const barY = H - H_BOT - barH - 6;

    const headers = [
      [c1X, `COMMUNITIES (${comms.length})`, "#55ffff"],
      [c2X, `SHARED GLYPHS (${syms.length})`, "#ffbf30"],
      [c3X, `RECURRING HABITS (${habs.length})`, "#44ee88"],
    ];
    for (const [cx, title, col] of headers) {
      rect(cx, headerY, colW, 22, "#162636");
      ctx.strokeStyle = "#355570";
      ctx.strokeRect(cx + 0.5, headerY + 0.5, colW, 22);
      PF.draw(ctx, title, cx + 8, headerY + 6, col, 1);
    }

    const listH = Math.max(60, barY - rowTop - 8);
    const maxRows = Math.max(comms.length, syms.length, habs.length, 1);
    const maxScroll = Math.max(0, maxRows * rowH - listH);
    cultScrollY = Math.max(0, Math.min(maxScroll, cultScrollY));

    cultRowBoxes = [];
    const posById = new Map();
    const layCol = (list, cx) => {
      list.forEach((nd, i) => {
        const ry = rowTop + i * rowH - cultScrollY;
        const box = { nd, x: cx, y: ry, w: colW, h: rowH - 4 };
        posById.set(nd.id, box);
        if (ry + rowH > rowTop && ry < barY - 4) {
          cultRowBoxes.push(box);
        }
      });
    };
    layCol(comms, c1X);
    layCol(syms, c2X);
    layCol(habs, c3X);

    const focusSet = new Set();
    if (hoveredCultNode) {
      focusSet.add(hoveredCultNode.id);
      for (const e of cultData.edges) {
        if (e.source === hoveredCultNode.id) focusSet.add(e.target);
        if (e.target === hoveredCultNode.id) focusSet.add(e.source);
      }
    }

    ctx.save();
    ctx.beginPath();
    ctx.rect(0, rowTop - 2, W, listH + 4);
    ctx.clip();

    for (const e of cultData.edges) {
      const a = posById.get(e.source);
      const b = posById.get(e.target);
      if (!a || !b) continue;
      const isFoc = !hoveredCultNode || (focusSet.has(e.source) && focusSet.has(e.target));
      const x1 = a.x + a.w;
      const y1 = a.y + a.h / 2;
      const x2 = b.x;
      const y2 = b.y + b.h / 2;
      const mx = (x1 + x2) / 2;
      ctx.save();
      ctx.globalAlpha = isFoc ? (hoveredCultNode ? 0.92 : 0.28) : 0.05;
      ctx.strokeStyle = e.kind === "uses_symbol" ? "#ffbf30" : "#44ee88";
      ctx.lineWidth = isFoc && hoveredCultNode ? 2 : 1;
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.bezierCurveTo(mx, y1, mx, y2, x2, y2);
      ctx.stroke();
      ctx.restore();
    }

    for (const box of cultRowBoxes) {
      const nd = box.nd;
      const isHov = hoveredCultNode && hoveredCultNode.id === nd.id;
      const dim = hoveredCultNode && !focusSet.has(nd.id);
      ctx.save();
      ctx.globalAlpha = dim ? 0.22 : 1.0;
      const bg = isHov ? "#223e58" : "#12202d";
      const border = isHov ? "#ffff55" : nd.kind === "community" ? (nd.color_hex || "#3b7699") : nd.kind === "symbol" ? "#997222" : "#2b8055";
      rect(box.x, box.y, box.w, box.h, bg);
      ctx.strokeStyle = border;
      ctx.lineWidth = 1;
      ctx.strokeRect(box.x + 0.5, box.y + 0.5, box.w - 1, box.h - 1);

      let tx = box.x + 8;
      if (nd.kind === "symbol" && (nd.symbol_bits_hex || nd.symbol_bits != null)) {
        drawPixelGlyph(nd.symbol_bits_hex || nd.symbol_bits, box.x + 4, box.y + 4, 2, "#ffbf30", "#0b141c");
        tx = box.x + 26;
      } else if (nd.kind === "community" && nd.color_hex) {
        rect(box.x + 6, box.y + 8, 10, 10, nd.color_hex);
        tx = box.x + 22;
      }
      const maxChars = Math.max(8, Math.floor((box.w - (tx - box.x) - 8) / PF.CELL_W));
      const text = nd.label.length > maxChars ? nd.label.slice(0, maxChars - 2) + ".." : nd.label;
      PF.draw(ctx, text, tx, box.y + 8, isHov ? "#ffff55" : "#eaf4fc", 1);
      ctx.restore();
    }
    ctx.restore();

    bevelSunken(12, barY, W - 24, barH, PAL.parchment);
    if (hoveredCultNode) {
      PF.draw(ctx, `${hoveredCultNode.kind.toUpperCase()}: ${hoveredCultNode.label}`, 20, barY + 7, PAL.titleOn, 1);
      const detLines = PF.wrap(hoveredCultNode.detail, W - 44, 1);
      PF.draw(ctx, detLines[0] || "", 20, barY + 24, PAL.dark, 1);
    } else {
      PF.draw(ctx, "HOVER ANY COMMUNITY, GLYPH, OR HABIT TO TRACE ITS CONNECTIONS AND DECODED MEANING. WHEEL TO SCROLL.", 20, barY + 17, PAL.sh, 1);
    }
  }

  function drawLabBackdrop() {
    rect(0, H_TOP, W, H - H_TOP - H_BOT, PAL.mapBg);
    bevelRaised(0, H_TOP, W, H_SUB, PAL.face);
    let bx = 8;
    for (const [k, lbl] of [["terrain","TERRAIN"],["culture","CULTURE"],["flora","FLORA"],["temperature","TEMP"],["scent","SCENT"],["pathogens","PATHOGEN"],["structures","STRUCT"]]) {
      const bw = PF.measure(lbl, 1) + 18;
      drawBtn(bx, H_TOP + 4, bw, 26, lbl, labLayer === k, () => { labLayer = k; loadYearData(currentYear); });
      bx += bw + 4;
    }
    const halfW = Math.floor(W / 2);
    const viewY = Y_SUB;
    const viewH = H - Y_SUB - H_BOT;

    const drawHalf = (x0, w0, raster, label) => {
      ctx.save();
      ctx.beginPath();
      ctx.rect(x0, viewY, Math.max(0, w0), Math.max(0, viewH));
      ctx.clip();
      rect(x0, viewY, w0, viewH, "#08141e");
      if (!raster) {
        const msg = meta && !meta.has_compare && label === "COMPARE"
          ? "NO --COMPARE ARCHIVE LOADED"
          : `YEAR Y${String(currentYear).padStart(3,"0")} NOT IN ${label} ARCHIVE`;
        PF.draw(ctx, msg, x0 + Math.floor((w0 - PF.measure(msg, 1)) / 2), viewY + Math.floor(viewH / 2), "#ffbf30", 1);
      } else {
        const baseScale = Math.min(w0 / raster.width, viewH / raster.height) * 0.90 * labCam.zoom;
        const dw = raster.width * baseScale;
        const dh = raster.height * baseScale;
        const dx = x0 + (w0 - dw) / 2 + labCam.ox;
        const dy = viewY + (viewH - dh) / 2 + labCam.oy;
        ctx.imageSmoothingEnabled = false;
        ctx.drawImage(raster.canvas, Math.floor(dx), Math.floor(dy), Math.ceil(dw), Math.ceil(dh));
      }
      bevelRaised(x0 + 10, viewY + 10, PF.measure(label, 1) + 20, 22, PAL.face);
      PF.draw(ctx, label, x0 + 20, viewY + 16, PAL.titleOn, 1);
      ctx.restore();
    };

    drawHalf(0, halfW - 2, labRasterA, "PRIMARY");
    rect(halfW - 2, viewY, 4, viewH, PAL.face);
    drawHalf(halfW + 2, W - halfW - 2, labRasterB, "COMPARE");
  }

  // --- FLOATING 1990s WINDOWS (Draggable, Minimizable & Win95-Style Resizable) ---
  function detectResizeEdge(win, mx, my) {
    if (!win || !win.open || win.min) return null;
    const grab = 6;
    const onL = Math.abs(mx - win.x) <= grab && my >= win.y + H_TITLE && my <= win.y + win.h;
    const onR = Math.abs(mx - (win.x + win.w)) <= grab && my >= win.y + H_TITLE && my <= win.y + win.h;
    const onB = Math.abs(my - (win.y + win.h)) <= grab && mx >= win.x && mx <= win.x + win.w;
    const inCornerSE = mx >= win.x + win.w - 15 && mx <= win.x + win.w + 4 && my >= win.y + win.h - 15 && my <= win.y + win.h + 4;
    if (inCornerSE || (onR && onB)) return "se";
    if (onL && onB) return "sw";
    if (onR) return "e";
    if (onL) return "w";
    if (onB) return "s";
    return null;
  }

  function resizeCursor(edge) {
    if (edge === "se") return "nwse-resize";
    if (edge === "sw") return "nesw-resize";
    if (edge === "e" || edge === "w") return "ew-resize";
    if (edge === "s") return "ns-resize";
    return "default";
  }

  function drawWindowFrame(win, isTop, drawBody) {
    if (!win.open) return;
    currentHitLayer = "win:" + win.id;
    const drawH = win.min ? (H_TITLE + 6) : win.h;
    bevelRaised(win.x, win.y, win.w, drawH, PAL.face);
    rect(win.x + 3, win.y + 3, win.w - 6, H_TITLE, isTop ? PAL.titleOn : PAL.titleOff);
    const maxTitleW = win.w - 62;
    const tChars = Math.max(4, Math.floor(maxTitleW / PF.CELL_W));
    PF.draw(ctx, win.title.slice(0, tChars), win.x + 9, win.y + 10, PAL.hi, 1);
    drawBtn(win.x + win.w - 48, win.y + 6, 20, 18, win.min ? "+" : "_", false, () => {
      win.min = !win.min;
      bringToFront(win);
      render();
    });
    drawBtn(win.x + win.w - 25, win.y + 6, 20, 18, "X", false, () => {
      win.open = false;
      render();
    });
    if (!win.min) {
      if (drawBody) drawBody(win);
      // Classic 1993 bottom-right 3-tick diagonal resize grip
      const gx = Math.floor(win.x + win.w - 4);
      const gy = Math.floor(win.y + win.h - 4);
      for (let k = 0; k < 3; k++) {
        const d = 3 + k * 4;
        ctx.fillStyle = PAL.hi;
        ctx.fillRect(gx - d, gy - 1, 1, 1);
        for (let s = 0; s <= d; s++) {
          ctx.fillStyle = PAL.hi;
          ctx.fillRect(gx - d + s - 1, gy - s - 1, 1, 1);
          ctx.fillStyle = PAL.sh;
          ctx.fillRect(gx - d + s, gy - s, 1, 1);
        }
      }
    }
  }

  function drawLayersWindow(win) {
    const bodyX = win.x + 6;
    const bodyY = win.y + H_TITLE + 6;
    const bodyW = win.w - 12;
    const bodyH = win.h - H_TITLE - 14;
    ctx.save();
    ctx.beginPath();
    ctx.rect(bodyX, bodyY, bodyW, bodyH);
    ctx.clip();

    const x = win.x + 10;
    const w = win.w - 22;
    let y = bodyY + 6 - win.scroll;
    const inView = (rowY, rowH) => rowY >= bodyY - 2 && rowY + rowH <= bodyY + bodyH + 2;

    if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, "GEO BASE", x, y, PAL.titleOn, 1);
    y += 16;
    for (const [k, lbl] of [["terrain","TOPO & RIVERS"],["biomes","ECOZONES"],["flora","FLORA BIOMASS"],["temperature","TEMP & FIRES"]]) {
      drawRadio(x, y, w, lbl, baseLayer === k, inView(y, 18) ? () => { baseLayer = k; loadYearData(currentYear); } : null);
      y += 22;
    }
    y += 6;
    if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, "COMMUNAL ATLAS", x, y, PAL.titleOn, 1);
    y += 16;
    drawCheckbox(x, y, w, "SOCIAL BONDS", commLayers.social, "#38d9f5", inView(y, 18) ? () => { commLayers.social = !commLayers.social; render(); } : null); y += 22;
    drawCheckbox(x, y, w, "CULTURAL MAP", commLayers.dialect, "#ffbe3b", inView(y, 18) ? () => { commLayers.dialect = !commLayers.dialect; loadYearData(currentYear); } : null); y += 22;
    drawCheckbox(x, y, w, "CO-HABITATION", commLayers.spatial, "#ce82ff", inView(y, 18) ? () => { commLayers.spatial = !commLayers.spatial; render(); } : null); y += 24;

    if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, "FIELD HEATMAPS", x, y, PAL.titleOn, 1);
    y += 16;
    for (const [k, lbl, sw] of [
      ["scent","SCENT PLUMES","#60d090"],
      ["pathogens","PATHOGENS","#ff4488"],
      ["structures","WALLS / DIGS","#d98218"],
      ["compaction","TRAILS","#b09060"],
      ["marks","MARKS","#f5d05c"],
      ["em_pulses","EM PULSES","#60d7ff"],
    ]) {
      drawCheckbox(x, y, w, lbl, !!heatLayers[k], sw, inView(y, 18) ? () => { heatLayers[k] = !heatLayers[k]; loadYearData(currentYear); } : null);
      y += 22;
    }
    y += 6;
    if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, "SPRITES", x, y, PAL.titleOn, 1);
    y += 16;
    drawCheckbox(x, y, w, "ORGANISMS", spriteLayers.agents, "#44ee88", inView(y, 18) ? () => { spriteLayers.agents = !spriteLayers.agents; render(); } : null); y += 22;
    drawCheckbox(x, y, w, "ASSEMBLIES", spriteLayers.assemblies, "#d98218", inView(y, 18) ? () => { spriteLayers.assemblies = !spriteLayers.assemblies; render(); } : null); y += 26;

    const bw = Math.floor((w - 8) / 3);
    const visBtn = inView(y, 26);
    drawBtn(x, y, bw, 26, "ZOOM+", false, visBtn ? () => { mapCam.zoom = Math.min(20, mapCam.zoom * 1.3); render(); } : null);
    drawBtn(x + bw + 4, y, bw, 26, "ZOOM-", false, visBtn ? () => { mapCam.zoom = Math.max(0.4, mapCam.zoom * 0.75); render(); } : null);
    drawBtn(x + (bw + 4) * 2, y, bw, 26, "FIT", false, visBtn ? () => { fitMapCamera(); render(); } : null);
    y += 30;

    win.maxScroll = Math.max(0, (y + win.scroll) - bodyY - bodyH + 6);
    win.scroll = Math.min(win.scroll, win.maxScroll);
    ctx.restore();
  }

  function drawTimeWindow(win) {
    if (!meta || !meta.years.length) return;
    const x = win.x + 10;
    const y = win.y + H_TITLE + 10;
    const w = win.w - 20;
    const yrs = meta.years;
    const idx = Math.max(0, yrs.indexOf(currentYear));
    const sum = meta.series.find((s) => s.year === currentYear);
    const popStr = sum ? `Y${String(currentYear).padStart(3,"0")} · POP ${sum.population} · ASM ${sum.live_assemblies}` : `Y${String(currentYear).padStart(3,"0")}`;
    bevelSunken(x, y, w, 24, PAL.crt);
    PF.draw(ctx, popStr.slice(0, Math.floor((w - 14) / PF.CELL_W)), x + 8, y + 7, "#33ff99", 1);

    const by = y + 30;
    const gap = 4;
    const playW = Math.max(76, Math.floor(w * 0.30));
    const smW = Math.floor((w - playW - gap * 4) / 4);
    let tx = x;
    drawBtn(tx, by, smW, 26, "|<", false, () => setYear(yrs[0])); tx += smW + gap;
    drawBtn(tx, by, smW, 26, "<", false, () => setYear(yrs[Math.max(0, idx - 1)])); tx += smW + gap;
    drawBtn(tx, by, playW, 26, playTimer ? "STOP" : "PLAY", !!playTimer, () => {
      if (playTimer) {
        clearInterval(playTimer);
        playTimer = null;
      } else {
        playTimer = setInterval(() => {
          const i = yrs.indexOf(currentYear);
          setYear(yrs[(i + 1) % yrs.length]);
        }, 700);
      }
      render();
    }); tx += playW + gap;
    drawBtn(tx, by, smW, 26, ">", false, () => setYear(yrs[Math.min(yrs.length - 1, idx + 1)])); tx += smW + gap;
    drawBtn(tx, by, Math.max(24, x + w - tx), 26, ">|", false, () => setYear(yrs[yrs.length - 1]));

    const sy = by + 32;
    bevelSunken(x, sy, w, 16, "#a0a0a0");
    const frac = yrs.length > 1 ? idx / (yrs.length - 1) : 0;
    const thumbX = x + 2 + Math.floor(frac * (w - 18));
    bevelRaised(thumbX, sy + 1, 14, 14, PAL.face);
    addHit(x, sy - 2, w, 20, (mx) => {
      const f = Math.max(0, Math.min(1, (mx - x) / Math.max(1, w)));
      setYear(yrs[Math.round(f * (yrs.length - 1))]);
    });
  }

  function drawInspectorWindow(win) {
    const x = win.x + 8;
    const y = win.y + H_TITLE + 8;
    const w = win.w - 16;
    drawBtn(x, y, 82, 24, "STORY", proseMode === "narrative", () => { proseMode = "narrative"; render(); });
    drawBtn(x + 86, y, 82, 24, "FIELD", proseMode === "field_journal", () => { proseMode = "field_journal"; render(); });
    drawBtn(x + 172, y, 68, 24, "RAW", proseMode === "raw_evidence", () => { proseMode = "raw_evidence"; render(); });

    const bodyY = y + 30;
    const bodyH = win.h - (bodyY - win.y) - 8;
    bevelSunken(x, bodyY, w, bodyH, PAL.parchment);

    if (!inspectData) {
      const lines = PF.wrap("Click any tile, organism, community, or physical assembly on the map or graph to inspect it here.", w - 20, 1);
      lines.forEach((l, i) => PF.draw(ctx, l, x + 10, bodyY + 12 + i * 15, PAL.sh, 1));
      win.maxScroll = 0;
      return;
    }

    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, bodyY + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = bodyY + 10 - win.scroll;
    const innerW = w - 22;
    PF.draw(ctx, inspectData.title, x + 10, cy, PAL.titleOn, 1); cy += 15;
    PF.draw(ctx, inspectData.subtitle, x + 10, cy, PAL.sh, 1); cy += 18;

    const prose = inspectData.text[proseMode] || inspectData.text.narrative || "";
    const wrapped = PF.wrap(prose, innerW, 1);
    for (const ln of wrapped) {
      if (cy > bodyY - 16 && cy < bodyY + bodyH + 16) {
        PF.draw(ctx, ln, x + 10, cy, PAL.dark, 1);
      }
      cy += 15;
    }
    cy += 8;

    if (inspectData.blueprint_nodes && inspectData.blueprint_nodes.length) {
      const bpH = 104;
      if (cy + bpH > bodyY && cy < bodyY + bodyH) {
        bevelSunken(x + 10, cy, innerW, bpH, PAL.crt);
        const nodes = inspectData.blueprint_nodes;
        const cx0 = x + 10 + innerW / 2;
        const cy0 = cy + bpH / 2;
        const rad = Math.min(innerW, bpH) * 0.34;
        const pts = nodes.map((_, i) => {
          const ang = (i / Math.max(1, nodes.length)) * Math.PI * 2 - Math.PI / 2;
          return [cx0 + (nodes.length === 1 ? 0 : Math.cos(ang) * rad), cy0 + (nodes.length === 1 ? 0 : Math.sin(ang) * rad)];
        });
        for (const j of inspectData.blueprint_joints || []) {
          const pa = pts[j.a], pb = pts[j.b];
          if (!pa || !pb) continue;
          ctx.strokeStyle = j.snapped ? "#ff4444" : j.kind === "wire" ? "#55ffff" : j.kind === "axle" ? "#ffbf30" : "#80c0a0";
          ctx.lineWidth = 2;
          ctx.beginPath(); ctx.moveTo(pa[0], pa[1]); ctx.lineTo(pb[0], pb[1]); ctx.stroke();
        }
        const BOND_COL = { metal: "#88c8ff", stone: "#c8b89a", organic: "#66dd77", brine: "#55ffff", gas: "#eeeeee" };
        nodes.forEach((n, i) => {
          const [px, py] = pts[i];
          rect(px - 7, py - 7, 14, 14, "#000000");
          rect(px - 6, py - 6, 12, 12, BOND_COL[n.bond] || "#cccccc");
          if (n.hollow) rect(px - 2, py - 2, 4, 4, n.has_fluid ? "#3399ff" : "#101c24");
          if (n.temp_c > 70) rect(px - 6, py - 8, 12, 2, "#ff5522");
        });
        PF.draw(ctx, "BLUEPRINT", x + 16, cy + 6, "#33ff99", 1);
      }
      cy += bpH + 10;
    }

    if (inspectData.stats && inspectData.stats.length) {
      const colW = Math.floor(innerW / 2);
      for (let i = 0; i < inspectData.stats.length; i += 2) {
        if (cy > bodyY - 16 && cy < bodyY + bodyH + 16) {
          const [k1, v1] = inspectData.stats[i];
          PF.draw(ctx, `${k1}:`, x + 10, cy, PAL.sh, 1);
          PF.draw(ctx, v1, x + 10 + PF.measure(k1 + ": ", 1), cy, PAL.dark, 1);
          if (inspectData.stats[i + 1]) {
            const [k2, v2] = inspectData.stats[i + 1];
            PF.draw(ctx, `${k2}:`, x + 10 + colW, cy, PAL.sh, 1);
            PF.draw(ctx, v2, x + 10 + colW + PF.measure(k2 + ": ", 1), cy, PAL.dark, 1);
          }
        }
        cy += 15;
      }
      cy += 8;
    }

    if (inspectData.links && inspectData.links.length) {
      PF.draw(ctx, "LINKS:", x + 10, cy, PAL.titleOn, 1); cy += 16;
      let lx = x + 10;
      for (const lk of inspectData.links) {
        const bw = PF.measure(lk.label, 1) + 14;
        if (lx + bw > x + innerW + 10) { lx = x + 10; cy += 25; }
        if (cy >= bodyY + 2 && cy + 22 <= bodyY + bodyH - 2) {
          drawBtn(lx, cy, bw, 21, lk.label, false, () => {
            if (lk.kind === "community") inspectEntity(`/api/community/${encodeURIComponent(lk.target)}?year=${currentYear}`);
            else if (lk.kind === "agent") inspectEntity(`/api/agent/${lk.target}?year=${currentYear}`);
          }, PAL.link);
        }
        lx += bw + 5;
      }
      cy += 28;
    }

    if (inspectData.items && inspectData.items.length) {
      PF.draw(ctx, inspectData.kind === "tile" ? "CRUSTAL STRATA:" : "ROUTINES & MEMORIES:", x + 10, cy, PAL.titleOn, 1);
      cy += 16;
      for (const it of inspectData.items) {
        for (const ln of PF.wrap(it, innerW, 1)) {
          if (cy > bodyY - 16 && cy < bodyY + bodyH + 16) PF.draw(ctx, ln, x + 10, cy, PAL.dark, 1);
          cy += 14;
        }
      }
      cy += 8;
    }

    if (inspectData.glyphs && inspectData.glyphs.length) {
      PF.draw(ctx, "LEARNED SIGNALS:", x + 10, cy, PAL.titleOn, 1); cy += 16;
      for (const gl of inspectData.glyphs) {
        const rls = PF.wrap(gl.rule, innerW - 28, 1);
        const rowH = Math.max(26, 15 + rls.length * 14);
        if (cy + rowH > bodyY && cy < bodyY + bodyH) {
          drawPixelGlyph(gl.bits_hex || gl.bits, x + 10, cy, 2, "#ffbf30", "#101c24");
          PF.draw(ctx, gl.hex, x + 34, cy + 1, PAL.titleOn, 1);
          rls.forEach((l, ri) => PF.draw(ctx, l, x + 34, cy + 14 + ri * 14, PAL.dark, 1));
        }
        cy += rowH + 4;
      }
    }

    const totalH = (cy + win.scroll) - bodyY + 14;
    win.maxScroll = Math.max(0, totalH - bodyH);
    ctx.restore();
  }

  function drawChronicleWindow(win) {
    const x = win.x + 8;
    const y = win.y + H_TITLE + 8;
    const w = win.w - 16;
    const cats = [
      ["ALL", "ALL"],
      ["Demographic", "DEMO"],
      ["Ecological/Epidemic", "ECO"],
      ["Thermal/Material", "THERM"],
      ["Communal", "COMM"],
      ["Evolution", "EVO"],
    ];
    let bx = x;
    for (const [key, lbl] of cats) {
      const bw = PF.measure(lbl, 1) + 14;
      drawBtn(bx, y, bw, 24, lbl, chronCat === key, () => { chronCat = key; win.scroll = 0; render(); });
      bx += bw + 4;
    }
    drawBtn(x + w - 68, y, 68, 24, proseMode === "narrative" ? "STORY" : proseMode === "field_journal" ? "FIELD" : "RAW", false, () => {
      proseMode = proseMode === "narrative" ? "field_journal" : proseMode === "field_journal" ? "raw_evidence" : "narrative";
      render();
    });

    const bodyY = y + 30;
    const bodyH = win.h - (bodyY - win.y) - 8;
    bevelSunken(x, bodyY, w, bodyH, PAL.parchment);

    const list = chronicle.filter((e) => chronCat === "ALL" || e.category === chronCat).slice().reverse();
    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, bodyY + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = bodyY + 10 - win.scroll;
    for (const e of list) {
      const txt = e.text[proseMode] || e.text.narrative;
      const lines = PF.wrap(txt, w - 24, 1);
      const cardH = 26 + lines.length * 15 + 10;
      if (cy + cardH > bodyY && cy < bodyY + bodyH) {
        rect(x + 8, cy, w - 16, 22, "#e2dcc8");
        PF.draw(ctx, `Y${String(e.year).padStart(3,"0")} · ${e.category.toUpperCase()}`, x + 12, cy + 6, PAL.titleOn, 1);
        let rx = x + w - 12;
        const btnVisible = cy >= bodyY + 2 && cy + 20 <= bodyY + bodyH - 2;
        if (e.location) {
          const glbl = `GO (${e.location[0]},${e.location[1]})`;
          const gw = PF.measure(glbl, 1) + 12;
          rx -= gw;
          drawBtn(rx, cy + 1, gw, 20, glbl, false, btnVisible ? () => {
            currentYear = e.year;
            switchMode("map");
            mapCam.x = e.location[0];
            mapCam.y = e.location[1];
            mapCam.zoom = Math.max(mapCam.zoom, 3.5);
            inspectEntity(`/api/tile?year=${e.year}&x=${e.location[0]}&y=${e.location[1]}`);
          } : null, PAL.ok);
          rx -= 5;
        }
        if (e.entity_ref) {
          const primaryRef = e.entity_ref.split(",")[0].trim();
          const elbl = `VIEW ${primaryRef}`;
          const ew = PF.measure(elbl, 1) + 12;
          rx -= ew;
          drawBtn(rx, cy + 1, ew, 20, elbl, false, btnVisible ? () => {
            setYear(e.year);
            inspectEntity(`/api/community/${encodeURIComponent(primaryRef)}?year=${e.year}`);
          } : null, PAL.link);
        }
        lines.forEach((l, li) => PF.draw(ctx, l, x + 12, cy + 26 + li * 15, PAL.dark, 1));
      }
      cy += cardH;
    }
    win.maxScroll = Math.max(0, (cy + win.scroll) - bodyY + 12 - bodyH);
    ctx.restore();
  }

  function drawStoryWindow(win) {
    const x = win.x + 8;
    const y = win.y + H_TITLE + 8;
    const w = win.w - 16;
    if (!synopsisData || !synopsisData.chapters || !synopsisData.chapters.length) {
      PF.draw(ctx, "LOADING WORLD STORY...", x + 10, y + 12, PAL.sh, 1);
      return;
    }
    let bx = x;
    synopsisData.chapters.forEach((ch, ci) => {
      const lbl = `${ch.numeral}`;
      const bw = Math.max(36, PF.measure(lbl, 1) + 18);
      drawBtn(bx, y, bw, 24, lbl, storyChapterIdx === ci, () => {
        storyChapterIdx = ci;
        win.scroll = 0;
        render();
      });
      bx += bw + 4;
    });
    const bodyY = y + 30;
    const bodyH = win.h - (bodyY - win.y) - 8;
    bevelSunken(x, bodyY, w, bodyH, PAL.parchment);

    const ch = synopsisData.chapters[storyChapterIdx] || synopsisData.chapters[0];
    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, bodyY + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = bodyY + 10 - win.scroll;
    PF.draw(ctx, `${ch.numeral}. ${ch.title.toUpperCase()}`, x + 10, cy, PAL.titleOn, 1);
    cy += 16;
    for (const ln of PF.wrap(ch.lead, w - 22, 1)) {
      PF.draw(ctx, ln, x + 10, cy, PAL.sh, 1);
      cy += 15;
    }
    cy += 6;

    for (const sub of ch.subchapters || []) {
      const bodyLines = PF.wrap(sub.body, w - 28, 1);
      const hasMetrics = sub.metrics && sub.metrics.length > 0;
      const hasSpots = sub.spots && sub.spots.length > 0;
      const cardH = 26 + bodyLines.length * 15 + (hasMetrics ? 20 : 0) + (hasSpots ? 26 : 0) + 8;
      if (cy + cardH > bodyY && cy < bodyY + bodyH) {
        rect(x + 8, cy, w - 16, 22, "#e2dcc8");
        PF.draw(ctx, sub.title.toUpperCase(), x + 12, cy + 6, PAL.titleOn, 1);
        let ly = cy + 28;
        for (const ln of bodyLines) {
          PF.draw(ctx, ln, x + 12, ly, PAL.dark, 1);
          ly += 15;
        }
        if (hasMetrics) {
          const ms = sub.metrics.map(([k, v]) => `${k}: ${v}`).join("  |  ");
          PF.drawSmall(ctx, ms.slice(0, 90), x + 12, ly + 2, PAL.ok);
          ly += 18;
        }
        if (hasSpots) {
          let sx = x + 12;
          const btnVis = ly >= bodyY + 2 && ly + 20 <= bodyY + bodyH - 2;
          for (const sp of sub.spots) {
            const lbl = `GO Y${sp.year} (${sp.x},${sp.y})`;
            const gw = PF.measure(lbl, 1) + 12;
            if (sx + gw < x + w - 12) {
              drawBtn(sx, ly, gw, 20, lbl, false, btnVis ? () => {
                currentYear = sp.year;
                switchMode("map");
                mapCam.x = sp.x;
                mapCam.y = sp.y;
                mapCam.zoom = Math.max(mapCam.zoom, 3.5);
                inspectEntity(`/api/tile?year=${sp.year}&x=${sp.x}&y=${sp.y}`);
              } : null, PAL.ok);
              sx += gw + 6;
            }
          }
        }
      }
      cy += cardH + 6;
    }
    win.maxScroll = Math.max(0, (cy + win.scroll) - bodyY + 12 - bodyH);
    ctx.restore();
  }

  function drawOscilloscopeChart(x, y, w, h, title, ptsA, ptsB, colorA, colorB, yMin, yMax) {
    bevelSunken(x, y, w, h, PAL.crt);
    ctx.fillStyle = PAL.crtGrid;
    for (let gx = x + 44; gx < x + w - 8; gx += 28) {
      for (let gy = y + 20; gy < y + h - 8; gy += 6) ctx.fillRect(gx, gy, 1, 1);
    }
    for (let gy = y + 20; gy < y + h - 8; gy += 18) {
      for (let gx = x + 44; gx < x + w - 8; gx += 6) ctx.fillRect(gx, gy, 1, 1);
    }
    PF.draw(ctx, title, x + 7, y + 5, "#9fd8b8", 1);
    const span = Math.max(1e-4, yMax - yMin);
    PF.drawSmall(ctx, yMax >= 10 ? yMax.toFixed(0) : yMax.toFixed(2), x + 5, y + 20, "#66aa88");
    PF.drawSmall(ctx, yMin >= 10 ? yMin.toFixed(0) : yMin.toFixed(2), x + 5, y + h - 14, "#66aa88");

    const px0 = x + 44, px1 = x + w - 10;
    const py0 = y + 20, py1 = y + h - 8;
    const plotSeries = (pts, col) => {
      if (!pts || !pts.length) return;
      ctx.strokeStyle = col;
      ctx.lineWidth = 2;
      ctx.beginPath();
      pts.forEach((p, i) => {
        const fx = pts.length > 1 ? i / (pts.length - 1) : 0.5;
        const sx = px0 + fx * (px1 - px0);
        const sy = py1 - Math.max(0, Math.min(1, (p[1] - yMin) / span)) * (py1 - py0);
        if (i === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
      });
      if (pts.length >= 2) ctx.stroke();
      else {
        const sy0 = py1 - Math.max(0, Math.min(1, (pts[0][1] - yMin) / span)) * (py1 - py0);
        rect(px0 + (px1 - px0) / 2 - 2, sy0 - 2, 5, 5, col);
      }
    };
    plotSeries(ptsA, colorA);
    if (ptsB) plotSeries(ptsB, colorB);

    if (ptsA && ptsA.length) {
      const ci = ptsA.findIndex((p) => p[0] === currentYear);
      if (ci >= 0) {
        const fx = ptsA.length > 1 ? ci / (ptsA.length - 1) : 0.5;
        const cx = Math.floor(px0 + fx * (px1 - px0));
        rect(cx, py0, 1, py1 - py0, "rgba(255,255,255,0.65)");
        const val = ptsA[ci][1];
        const vStr = val >= 10 ? val.toFixed(0) : val.toFixed(2);
        const tag = `Y${currentYear}:${vStr}`;
        PF.draw(ctx, tag, x + w - PF.measure(tag, 1) - 7, y + 5, colorA, 1);
      }
    }
  }

  function drawChartsWindow(win) {
    if (!meta || !meta.series.length) return;
    const bodyY = win.y + H_TITLE + 6;
    const bodyH = win.h - H_TITLE - 14;
    ctx.save();
    ctx.beginPath();
    ctx.rect(win.x + 6, bodyY, win.w - 12, bodyH);
    ctx.clip();

    const x = win.x + 10;
    let y = bodyY + 4 - win.scroll;
    const w = win.w - 22;
    const ch = 80;
    const s = meta.series;
    const aliveS = s.filter((p) => p.population > 0);
    const popMax = Math.max(10, ...s.map((p) => p.population));
    const dialMax = Math.max(0.5, ...aliveS.map((p) => p.dialect_divergence * 1.15));
    drawOscilloscopeChart(x, y, w, ch, "POPULATION", s.map((p) => [p.year, p.population]), null, "#55ffff", null, 0, popMax); y += ch + 7;
    drawOscilloscopeChart(x, y, w, ch, "BODY MASS (KG)", aliveS.map((p) => [p.year, p.mean_mass_kg]), null, "#44ee88", null, 15, 110); y += ch + 7;
    drawOscilloscopeChart(x, y, w, ch, "HOMEOTHERMY (0-1)", aliveS.map((p) => [p.year, p.mean_homeothermy]), null, "#ff6677", null, 0, 1); y += ch + 7;
    drawOscilloscopeChart(x, y, w, ch, "DIALECT DIVERGENCE", aliveS.map((p) => [p.year, p.dialect_divergence]), null, "#ffbf30", null, 0, dialMax); y += ch + 8;

    win.maxScroll = Math.max(0, (y + win.scroll) - bodyY - bodyH);
    win.scroll = Math.min(win.scroll, win.maxScroll);
    ctx.restore();
  }

  function drawLegendWindow(win) {
    const bodyY = win.y + H_TITLE + 6;
    const bodyH = win.h - H_TITLE - 14;
    ctx.save();
    ctx.beginPath();
    ctx.rect(win.x + 6, bodyY, win.w - 12, bodyH);
    ctx.clip();

    const x = win.x + 10;
    let y = bodyY + 6 - win.scroll;
    const row = (col, lbl) => {
      if (y > bodyY - 18 && y < bodyY + bodyH + 18) {
        rect(x, y + 1, 12, 12, PAL.dark);
        rect(x + 1, y + 2, 10, 10, col);
        PF.draw(ctx, lbl, x + 18, y + 2, PAL.dark, 1);
      }
      y += 18;
    };
    if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, "MAP SPRITES:", x, y, PAL.titleOn, 1); y += 16;
    row("#ff5566", "WARM-BLOODED ORGANISM");
    row("#44ee88", "COLD-BLOODED ORGANISM");
    row("#ffdd44", "MESOTHERM ORGANISM");
    row("#d98218", "PHYSICAL ASSEMBLY");
    y += 6;
    if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, "GRAPH EDGES:", x, y, PAL.titleOn, 1); y += 16;
    row("#44ee88", "TRUST / ATTACHMENT");
    row("#ff5566", "FEAR / AVOIDANCE");
    row("#55ffff", "LINEAGE / GENETIC");
    row("#ffbf30", "SHARED DIALECT / GLYPH");
    if (overlay && overlay.communities) {
      const dialects = overlay.communities.filter((c) => c.layer === "dialect");
      if (dialects.length) {
        y += 6;
        if (y > bodyY - 16 && y < bodyY + bodyH) PF.draw(ctx, `CULTURES Y${String(currentYear).padStart(3,"0")}:`, x, y, PAL.titleOn, 1);
        y += 16;
        for (const c of dialects) {
          row(c.color_hex || "#ffbe3b", `${c.id} (${c.member_count} MEMBERS)`);
        }
      }
    }
    win.maxScroll = Math.max(0, (y + win.scroll) - bodyY - bodyH + 6);
    win.scroll = Math.min(win.scroll, win.maxScroll);
    ctx.restore();
  }

  function drawLabWindow(win) {
    const x = win.x + 8;
    const y = win.y + H_TITLE + 8;
    const w = win.w - 16;
    const bodyH = win.h - (y - win.y) - 8;
    bevelSunken(x, y, w, bodyH, PAL.parchment);
    if (!labData) return;

    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, y + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = y + 10 - win.scroll;
    if (!labData.has_compare || !labData.compare) {
      PF.draw(ctx, "SINGLE ARCHIVE MODE", x + 10, cy, PAL.titleOn, 1); cy += 18;
      const lines = PF.wrap("Launch with --compare <file.sqlite> to unlock counterfactual diff charts and split-screen maps.", w - 22, 1);
      lines.forEach((l) => { PF.draw(ctx, l, x + 10, cy, PAL.dark, 1); cy += 15; });
      cy += 10;
      if (cy >= y + 2 && cy + 24 <= y + bodyH - 2) {
        drawBtn(x + 10, cy, 168, 24, "COPY REPRO CLI", false, () => {
          navigator.clipboard?.writeText(labData.repro_cmd_primary);
          showToast("COPIED REPRO CLI TO CLIPBOARD");
        });
      }
      win.maxScroll = 0;
      ctx.restore();
      return;
    }

    const cmp = labData.compare;
    PF.draw(ctx, "ABLATION DIFF (PRIMARY=CYAN, COMPARE=AMBER):", x + 10, cy, PAL.titleOn, 1); cy += 18;
    if (!cmp.ablation_diffs.length) {
      PF.draw(ctx, "Identical flags (seed / parameter comparison)", x + 10, cy, PAL.sh, 1); cy += 16;
    } else {
      for (const [flag, a, b] of cmp.ablation_diffs) {
        PF.draw(ctx, `${flag}: P=${a} vs C=${b}`, x + 10, cy, PAL.warn, 1); cy += 15;
      }
    }
    cy += 6;
    const labBtnsVis = cy >= y + 2 && cy + 24 <= y + bodyH - 2;
    drawBtn(x + 10, cy, 164, 24, "COPY PRIMARY CLI", false, labBtnsVis ? () => {
      navigator.clipboard?.writeText(cmp.repro_cmd_primary);
      showToast("COPIED PRIMARY CLI");
    } : null);
    drawBtn(x + 180, cy, 164, 24, "COPY COMPARE CLI", false, labBtnsVis ? () => {
      navigator.clipboard?.writeText(cmp.repro_cmd_compare);
      showToast("COPIED COMPARE CLI");
    } : null);
    cy += 32;

    const popP = cmp.series.map((p) => [p.year, p.primary_pop]);
    const popC = cmp.series.map((p) => [p.year, p.compare_pop]);
    const popMax = Math.max(10, ...popP.map((p) => p[1]), ...popC.map((p) => p[1]));
    drawOscilloscopeChart(x + 10, cy, w - 22, 82, "POPULATION (P vs C)", popP, popC, "#55ffff", "#ffbf30", 0, popMax); cy += 90;

    const optP = cmp.series.map((p) => [p.year, p.primary_options]);
    const optC = cmp.series.map((p) => [p.year, p.compare_options]);
    const optMax = Math.max(10, ...optP.map((p) => p[1]), ...optC.map((p) => p[1]));
    drawOscilloscopeChart(x + 10, cy, w - 22, 82, "ACTIVE OPTIONS (P vs C)", optP, optC, "#55ffff", "#ffbf30", 0, optMax); cy += 92;

    PF.draw(ctx, "YR   POP(P/C)   ASM(P/C)   DIAL(P/C)", x + 10, cy, PAL.titleOn, 1); cy += 16;
    for (const pt of cmp.series) {
      const row = `Y${String(pt.year).padStart(2,"0")}  ${String(pt.primary_pop).padStart(4)}/${String(pt.compare_pop).padEnd(4)}  ${String(pt.primary_assemblies).padStart(4)}/${String(pt.compare_assemblies).padEnd(4)}  ${pt.primary_dialect_div.toFixed(2)}/${pt.compare_dialect_div.toFixed(2)}`;
      PF.draw(ctx, row, x + 10, cy, PAL.dark, 1);
      cy += 15;
    }
    win.maxScroll = Math.max(0, (cy + win.scroll) - y + 14 - bodyH);
    ctx.restore();
  }

  // --- TOP MENU BAR & BOTTOM STATUS/TASKBAR ---
  function drawTopMenuBar() {
    bevelRaised(0, 0, W, H_TOP, PAL.face);
    let x = 6;
    const modes = [
      ["map", "MAP"],
      ["agents", "AGENTS"],
      ["culture", "CULTURE"],
      ["lab", "LAB"],
    ];
    for (const [k, lbl] of modes) {
      const bw = PF.measure(lbl, 1) + 20;
      drawBtn(x, 4, bw, 28, lbl, mode === k, () => switchMode(k));
      x += bw + 4;
    }
    rect(x + 3, 6, 1, 24, PAL.sh);
    rect(x + 4, 6, 1, 24, PAL.hi);
    x += 12;

    const winBtns = [
      ["layers", "LAYERS"],
      ["time", "TIME"],
      ["inspect", "INSPECT"],
      ["chronicle", "CHRON"],
      ["story", "STORY"],
      ["charts", "CHARTS"],
      ["legend", "KEY"],
    ];
    for (const [id, lbl] of winBtns) {
      const w = getWin(id);
      const bw = PF.measure(lbl, 1) + 16;
      drawBtn(x, 4, bw, 28, lbl, w.open && !w.min, () => {
        if (!w.open) { w.open = true; w.min = false; bringToFront(w); }
        else if (w.min) { w.min = false; bringToFront(w); }
        else { w.min = true; }
        render();
      });
      x += bw + 3;
    }

    if (meta) {
      const tag = `AUTON · ${meta.width}x${meta.height} · SEED ${meta.world_seed} · Y${String(currentYear).padStart(3,"0")}`;
      const tw = PF.measure(tag, 1);
      if (W - tw - 12 > x) {
        PF.draw(ctx, tag, W - tw - 12, 13, PAL.titleOn, 1);
      }
    }
  }

  function drawBottomStatusBar() {
    const y = H - H_BOT;
    bevelRaised(0, y, W, H_BOT, PAL.face);
    const msg = performance.now() < toastUntil ? toastText : hoverStatus;
    const statusW = Math.min(W - 260, Math.max(300, W * 0.58));
    bevelSunken(5, y + 4, statusW, 22, PAL.face);
    const maxCh = Math.max(10, Math.floor((statusW - 14) / PF.CELL_W));
    PF.draw(ctx, msg.slice(0, maxCh), 11, y + 10, performance.now() < toastUntil ? PAL.ok : PAL.dark, 1);

    let tx = statusW + 12;
    for (const w of windows) {
      if (w.open && w.min) {
        const bw = PF.measure(w.title, 1) + 16;
        if (tx + bw < W - 6) {
          drawBtn(tx, y + 4, bw, 22, w.title, false, () => { w.min = false; bringToFront(w); render(); });
          tx += bw + 4;
        }
      }
    }
  }

  // --- MASTER RENDER LOOP ---
  function render() {
    hitboxes = [];
    currentHitLayer = "backdrop";
    if (mode === "map") drawMapBackdrop();
    else if (mode === "agents") drawAgentsBackdrop();
    else if (mode === "culture") drawCultureBackdrop();
    else if (mode === "lab") drawLabBackdrop();

    const topWin = windows.filter((w) => w.open).slice(-1)[0];
    for (const win of windows) {
      const isTop = win === topWin;
      if (win.id === "layers") drawWindowFrame(win, isTop, drawLayersWindow);
      else if (win.id === "time") drawWindowFrame(win, isTop, drawTimeWindow);
      else if (win.id === "inspect") drawWindowFrame(win, isTop, drawInspectorWindow);
      else if (win.id === "chronicle") drawWindowFrame(win, isTop, drawChronicleWindow);
      else if (win.id === "story") drawWindowFrame(win, isTop, drawStoryWindow);
      else if (win.id === "charts") drawWindowFrame(win, isTop, drawChartsWindow);
      else if (win.id === "legend") drawWindowFrame(win, isTop, drawLegendWindow);
      else if (win.id === "labwin") drawWindowFrame(win, isTop, drawLabWindow);
    }

    currentHitLayer = "chrome";
    drawTopMenuBar();
    drawBottomStatusBar();
  }

  // --- INPUT & WINDOW MANAGER HIT-TESTING ---
  function hitWindowAt(mx, my) {
    if (my < H_TOP || my >= H - H_BOT) return null;
    for (let i = windows.length - 1; i >= 0; i--) {
      const w = windows[i];
      if (!w.open) continue;
      const wh = w.min ? (H_TITLE + 6) : w.h;
      if (mx >= w.x && mx <= w.x + w.w && my >= w.y && my <= w.y + wh) {
        return w;
      }
    }
    return null;
  }

  function hitButtonAt(mx, my) {
    for (let i = hitboxes.length - 1; i >= 0; i--) {
      const h = hitboxes[i];
      if (h.layer === "chrome" && mx >= h.x && mx <= h.x + h.w && my >= h.y && my <= h.y + h.h) {
        return h;
      }
    }
    const topWin = hitWindowAt(mx, my);
    if (topWin) {
      const want = "win:" + topWin.id;
      for (let i = hitboxes.length - 1; i >= 0; i--) {
        const h = hitboxes[i];
        if (h.layer === want && mx >= h.x && mx <= h.x + h.w && my >= h.y && my <= h.y + h.h) {
          return h;
        }
      }
      return null;
    }
    for (let i = hitboxes.length - 1; i >= 0; i--) {
      const h = hitboxes[i];
      if (h.layer === "backdrop" && mx >= h.x && mx <= h.x + h.w && my >= h.y && my <= h.y + h.h) {
        return h;
      }
    }
    return null;
  }

  function findSimNodeAt(mx, my) {
    let best = null, bestD = 13;
    for (let i = 0; i < simNodeList.length; i++) {
      const n = simNodeList[i];
      const sx = n.x * netCam.zoom + netCam.ox;
      const sy = n.y * netCam.zoom + netCam.oy;
      const d = Math.hypot(sx - mx, sy - my);
      if (d <= Math.max(bestD, n.r * netCam.zoom + 4)) {
        if (!best || d < bestD) { best = n; bestD = d; }
      }
    }
    return best;
  }

  function findFactionLabelAt(mx, my) {
    for (let i = simFactionLabels.length - 1; i >= 0; i--) {
      const fl = simFactionLabels[i];
      if (mx >= fl.x && mx <= fl.x + fl.w && my >= fl.y && my <= fl.y + fl.h) {
        return fl;
      }
    }
    return null;
  }

  canvas.addEventListener("mousedown", (e) => {
    const mx = e.clientX, my = e.clientY;
    mouse = { x: mx, y: my, down: true };
    dragMoved = 0;
    clickedUiOnDown = false;
    const wasSearch = cultSearchActive;
    cultSearchActive = false;

    const btn = hitButtonAt(mx, my);
    if (btn) {
      clickedUiOnDown = true;
      const win = hitWindowAt(mx, my);
      if (win) bringToFront(win);
      btn.onClick(mx, my);
      if (wasSearch && !cultSearchActive) kbdBridge.blur();
      return;
    }
    if (wasSearch) kbdBridge.blur();

    const win = hitWindowAt(mx, my);
    if (win) {
      clickedUiOnDown = true;
      bringToFront(win);
      const rEdge = detectResizeEdge(win, mx, my);
      if (rEdge) {
        resizeWin = { win, edge: rEdge, mx0: mx, my0: my, x0: win.x, y0: win.y, w0: win.w, h0: win.h };
        render();
        return;
      }
      if (my >= win.y && my <= win.y + H_TITLE + 4) {
        dragWin = { win, dx: mx - win.x, dy: my - win.y };
      }
      render();
      return;
    }

    if (my > H_TOP && my < H - H_BOT) {
      if (mode === "map") {
        dragBackdrop = { kind: "map", x: mx, y: my, cx: mapCam.x, cy: mapCam.y };
      } else if (mode === "agents" && my > Y_SUB && my < H - H_BOT - H_FSTRIP) {
        // Grab-and-drag an individual organism node (Obsidian elastic web!)
        const hitN = findSimNodeAt(mx, my);
        if (hitN && netLayout === "constellation") {
          dragSimNode = hitN;
          simAlpha = Math.max(simAlpha, 0.30);
          ensureAnimLoop();
          return;
        }
        // Or click a floating faction label
        const fl = findFactionLabelAt(mx, my);
        if (fl && !fl.isChip && fl.id !== "solitary") {
          clickedUiOnDown = true;
          inspectEntity(`/api/community/${encodeURIComponent(fl.id)}?year=${currentYear}`);
          return;
        }
        dragBackdrop = { kind: "agents", x: mx, y: my, ox: netCam.ox, oy: netCam.oy };
      } else if (mode === "lab" && my > Y_SUB) {
        dragBackdrop = { kind: "lab", x: mx, y: my, ox: labCam.ox, oy: labCam.oy };
      }
    }
  });

  window.addEventListener("mousemove", (e) => {
    const mx = e.clientX, my = e.clientY;
    mouse.x = mx; mouse.y = my;

    if (resizeWin) {
      const rw = resizeWin.win;
      const minW = rw.minW || 220;
      const minH = rw.minH || 140;
      const dx = mx - resizeWin.mx0;
      const dy = my - resizeWin.my0;
      if (resizeWin.edge.includes("e")) {
        rw.w = Math.max(minW, Math.min(W - rw.x - 4, resizeWin.w0 + dx));
      }
      if (resizeWin.edge.includes("w")) {
        const rightEdge = resizeWin.x0 + resizeWin.w0;
        const nextW = Math.max(minW, Math.min(rightEdge - 4, resizeWin.w0 - dx));
        rw.x = rightEdge - nextW;
        rw.w = nextW;
      }
      if (resizeWin.edge.includes("s")) {
        rw.h = Math.max(minH, Math.min(H - H_BOT - rw.y - 4, resizeWin.h0 + dy));
      }
      render();
      return;
    }
    if (dragWin) {
      dragWin.win.x = Math.max(0, Math.min(W - 80, mx - dragWin.dx));
      dragWin.win.y = Math.max(H_TOP, Math.min(H - H_BOT - H_TITLE - 6, my - dragWin.dy));
      render();
      return;
    }
    if (dragSimNode) {
      dragMoved += 2;
      dragSimNode.x = (mx - netCam.ox) / netCam.zoom;
      dragSimNode.y = (my - netCam.oy) / netCam.zoom;
      dragSimNode.vx = 0;
      dragSimNode.vy = 0;
      simAlpha = Math.max(simAlpha, 0.28);
      ensureAnimLoop();
      return;
    }
    if (dragBackdrop) {
      const dx = mx - dragBackdrop.x;
      const dy = my - dragBackdrop.y;
      dragMoved += Math.abs(dx) + Math.abs(dy);
      if (dragBackdrop.kind === "map") {
        mapCam.x = dragBackdrop.cx - dx / mapCam.zoom;
        mapCam.y = dragBackdrop.cy - dy / mapCam.zoom;
      } else if (dragBackdrop.kind === "agents") {
        netCam.ox = dragBackdrop.ox + dx;
        netCam.oy = dragBackdrop.oy + dy;
      } else if (dragBackdrop.kind === "lab") {
        labCam.ox = dragBackdrop.ox + dx;
        labCam.oy = dragBackdrop.oy + dy;
      }
      render();
      return;
    }

    const overWin = hitWindowAt(mx, my);
    const overBtn = hitButtonAt(mx, my);
    const rEdge = overWin ? detectResizeEdge(overWin, mx, my) : null;
    canvas.style.cursor = rEdge
      ? resizeCursor(rEdge)
      : overBtn
      ? overBtn.cursor
      : overWin && my <= overWin.y + H_TITLE + 4
      ? "move"
      : "default";

    if (!overWin && my > H_TOP && my < H - H_BOT) {
      if (mode === "map" && meta) {
        const [wx, wy] = mapScreenToWorld(mx, my);
        const tx = Math.max(0, Math.min(meta.width - 1, Math.floor(wx)));
        const ty = Math.max(0, Math.min(meta.height - 1, Math.floor(wy)));
        let nextHub = null;
        if (commLayers.social && overlay && overlay.communities) {
          let bestDist = Math.max(4.5, 16.0 / mapCam.zoom);
          for (const c of overlay.communities) {
            if (c.layer !== "social") continue;
            const pt = c.core_point || c.centroid;
            const d = Math.hypot(pt[0] - wx, pt[1] - wy);
            if (d <= bestDist) { bestDist = d; nextHub = c; }
          }
        }
        hoveredMapHub = nextHub ? nextHub.id : null;
        canvas.style.cursor = nextHub ? "pointer" : "default";

        let cultInfo = "";
        if (nextHub && overlay && overlay.social_bridges) {
          const conn = overlay.social_bridges.filter((b) => b.from_id === nextHub.id || b.to_id === nextHub.id);
          const topB = conn[0];
          const topStr = topB ? ` (TOP: ${topB.from_id === nextHub.id ? topB.to_id : topB.from_id} x${topB.count})` : "";
          cultInfo = ` · SOCIAL HUB ${nextHub.id}(${nextHub.member_count}) · ${conn.length} BRIDGES${topStr}`;
        } else if (commLayers.dialect && overlay && overlay.agents) {
          const counts = new Map();
          for (let i = 0; i < overlay.agents.length; i++) {
            const ag = overlay.agents[i];
            if (!ag.dialect_id) continue;
            const dx = ag.x - wx, dy = ag.y - wy;
            if (dx * dx + dy * dy <= 196) {
              counts.set(ag.dialect_id, (counts.get(ag.dialect_id) || 0) + 1);
            }
          }
          if (counts.size === 0) {
            cultInfo = " · WILDERNESS";
          } else {
            const top = Array.from(counts.entries()).sort((a, b) => b[1] - a[1]).slice(0, 2).map((e) => e[0]);
            cultInfo = top.length > 1 ? ` · OVERLAP: ${top.join(" + ")}` : ` · CULTURE: ${top[0]}`;
          }
        }
        hoverStatus = `Y${String(currentYear).padStart(3,"0")} · TILE (${tx}, ${ty})${cultInfo} · ZOOM ${mapCam.zoom.toFixed(1)}X${pinnedMapHub ? " · PINNED: " + pinnedMapHub : ""}${selectedPathLabel ? " · PATH: " + selectedPathLabel : ""}`;
        render();
      } else if (mode === "agents" && netData && my > Y_SUB) {
        const fl = findFactionLabelAt(mx, my);
        let hitNode = null;
        if (!fl && my < H - H_BOT - H_FSTRIP) {
          const sn = findSimNodeAt(mx, my);
          if (sn) hitNode = sn.nd;
        }
        const nextFid = fl ? fl.id : null;
        if (hitNode !== hoveredNetNode || nextFid !== hoveredFactionId) {
          hoveredNetNode = hitNode;
          hoveredFactionId = nextFid;
          if (hitNode) {
            hoverStatus = `ORGANISM ${hitNode.label} [${hitNode.group}] · ${hitNode.detail} · CLICK TO PIN & INSPECT · DRAG TO PULL`;
            canvas.style.cursor = "grab";
          } else if (nextFid) {
            hoverStatus = `FACTION ${nextFid} (${fl.count} MEMBERS) · HIGHLIGHTED ACROSS WEB · CLICK TO INSPECT`;
            canvas.style.cursor = "pointer";
          } else {
            hoverStatus = "HOVER NODE OR FACTION TO ILLUMINATE · DRAG NODE TO PULL WEB · WHEEL TO ZOOM";
          }
          ensureAnimLoop();
          render();
        } else if (hoveredNetNode) {
          render();
        }
      } else if (mode === "culture" && my >= Y_SUB + 38 && my < H - H_BOT - 52) {
        let hit = null;
        for (const box of cultRowBoxes) {
          if (mx >= box.x && mx <= box.x + box.w && my >= box.y && my <= box.y + box.h) {
            hit = box.nd;
            break;
          }
        }
        if (hit !== hoveredCultNode) {
          hoveredCultNode = hit;
          hoverStatus = hit ? `${hit.kind.toUpperCase()} ${hit.label} · ${hit.detail}` : "CULTURE & MIND 3-COLUMN WEB · HOVER ANY ROW · WHEEL TO SCROLL";
          render();
        }
      } else if ((mode === "agents" && (hoveredNetNode || hoveredFactionId)) || (mode === "culture" && hoveredCultNode)) {
        hoveredNetNode = null;
        hoveredFactionId = null;
        hoveredCultNode = null;
        if (mode === "agents") ensureAnimLoop();
        render();
      }
    } else if (hoveredNetNode || hoveredFactionId || hoveredCultNode) {
      hoveredNetNode = null;
      hoveredFactionId = null;
      hoveredCultNode = null;
      if (mode === "agents") ensureAnimLoop();
      render();
    }
  });

  window.addEventListener("mouseup", (e) => {
    const mx = e.clientX, my = e.clientY;
    const wasBackdrop = dragBackdrop;
    const wasSimDrag = dragSimNode;
    const wasUi = clickedUiOnDown;
    dragWin = null;
    resizeWin = null;
    dragBackdrop = null;
    dragSimNode = null;
    clickedUiOnDown = false;
    mouse.down = false;

    if (wasSimDrag) {
      if (dragMoved <= 6) {
        // Click without dragging -> pin ego-network & open Inspector!
        pinnedNetNode = (pinnedNetNode && pinnedNetNode.id === wasSimDrag.nd.id) ? null : wasSimDrag.nd;
        if (wasSimDrag.nd.entity_url) inspectEntity(wasSimDrag.nd.entity_url);
        ensureAnimLoop();
        render();
      }
      return;
    }

    if (wasUi || dragMoved > 6) return;
    if (hitWindowAt(mx, my) || my <= H_TOP || my >= H - H_BOT) return;

    if (mode === "map" && meta && wasBackdrop) {
      const [wx, wy] = mapScreenToWorld(mx, my);
      const hitR = Math.max(0.8, 9.0 / mapCam.zoom);
      if (overlay) {
        if (spriteLayers.agents) {
          let bestAgId = null, bestD = hitR;
          if (agentsBin && agentsBin.year === currentYear && agentsBin.count > 0) {
            const b0x = Math.max(0, Math.floor(wx - hitR) >> 4), b1x = Math.floor(wx + hitR) >> 4;
            const b0y = Math.max(0, Math.floor(wy - hitR) >> 4), b1y = Math.floor(wy + hitR) >> 4;
            for (let by = b0y; by <= b1y; by++) {
              for (let bx = b0x; bx <= b1x; bx++) {
                const list = mapSpatialBuckets.get((by << 12) | bx);
                if (!list) continue;
                for (let k = 0; k < list.length; k++) {
                  const idx = list[k];
                  const d = Math.hypot(agentsBin.xs[idx] - wx, agentsBin.ys[idx] - wy);
                  if (d <= bestD) { bestD = d; bestAgId = Math.round(agentsBin.ids[idx]); }
                }
              }
            }
          } else {
            for (const ag of overlay.agents || []) {
              const d = Math.hypot(ag.x - wx, ag.y - wy);
              if (d <= bestD) { bestD = d; bestAgId = ag.id; }
            }
          }
          if (bestAgId !== null) {
            inspectEntity(`/api/agent/${bestAgId}?year=${currentYear}`);
            return;
          }
        }
        if (spriteLayers.assemblies) {
          let bestA = null, bestD = hitR;
          for (const a of overlay.assemblies || []) {
            const d = Math.hypot(a.x - wx, a.y - wy);
            if (d <= bestD) { bestD = d; bestA = a; }
          }
          if (bestA) {
            inspectEntity(`/api/assembly/${bestA.id}?year=${currentYear}`);
            return;
          }
        }
        let bestC = null, bestCD = Math.max(hitR * 1.6, 4.0);
        for (const c of overlay.communities || []) {
          if (!commLayers[c.layer]) continue;
          const pt = c.core_point || c.centroid;
          const d = Math.hypot(pt[0] - wx, pt[1] - wy);
          if (d <= bestCD) { bestCD = d; bestC = c; }
        }
        if (bestC) {
          if (bestC.layer === "social") {
            pinnedMapHub = pinnedMapHub === bestC.id ? null : bestC.id;
            render();
          }
          inspectEntity(`/api/community/${encodeURIComponent(bestC.id)}?year=${currentYear}`);
          return;
        }
        if (pinnedMapHub) {
          pinnedMapHub = null;
          render();
        }
      }
      const tx = Math.max(0, Math.min(meta.width - 1, Math.floor(wx)));
      const ty = Math.max(0, Math.min(meta.height - 1, Math.floor(wy)));
      inspectEntity(`/api/tile?year=${currentYear}&x=${tx}&y=${ty}`);
    } else if (mode === "agents" && my > Y_SUB && my < H - H_BOT - H_FSTRIP) {
      const sn = findSimNodeAt(mx, my);
      if (sn) {
        pinnedNetNode = (pinnedNetNode && pinnedNetNode.id === sn.nd.id) ? null : sn.nd;
        if (sn.nd.entity_url) inspectEntity(sn.nd.entity_url);
        ensureAnimLoop();
        render();
      } else if (pinnedNetNode) {
        pinnedNetNode = null;
        ensureAnimLoop();
        render();
      }
    } else if (mode === "culture" && my >= Y_SUB + 38 && my < H - H_BOT - 52 && hoveredCultNode && hoveredCultNode.entity_url) {
      inspectEntity(hoveredCultNode.entity_url);
    }
  });

  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    const mx = e.clientX, my = e.clientY;
    const win = hitWindowAt(mx, my);
    if (win && !win.min) {
      win.scroll = Math.max(0, Math.min(win.maxScroll, win.scroll + Math.sign(e.deltaY) * 32));
      render();
      return;
    }
    if (mode === "map") {
      const [wx, wy] = mapScreenToWorld(mx, my);
      const f = e.deltaY < 0 ? 1.18 : 0.85;
      mapCam.zoom = Math.max(0.4, Math.min(24.0, mapCam.zoom * f));
      const [sxAfter, syAfter] = mapWorldToScreen(wx, wy);
      mapCam.x += (sxAfter - mx) / mapCam.zoom;
      mapCam.y += (syAfter - my) / mapCam.zoom;
      render();
    } else if (mode === "agents") {
      // Zoom smoothly centered on cursor!
      const wx = (mx - netCam.ox) / netCam.zoom;
      const wy = (my - netCam.oy) / netCam.zoom;
      const f = e.deltaY < 0 ? 1.16 : 0.86;
      netCam.zoom = Math.max(0.22, Math.min(4.5, netCam.zoom * f));
      netCam.ox = mx - wx * netCam.zoom;
      netCam.oy = my - wy * netCam.zoom;
      render();
    } else if (mode === "culture") {
      cultScrollY += Math.sign(e.deltaY) * 36;
      render();
    } else if (mode === "lab") {
      const f = e.deltaY < 0 ? 1.15 : 0.87;
      labCam.zoom = Math.max(0.4, Math.min(12.0, labCam.zoom * f));
      render();
    }
  }, { passive: false });

  kbdBridge.addEventListener("input", () => {
    cultSearch = kbdBridge.value;
    cultScrollY = 0;
    render();
  });

  function clampWindowsToViewport() {
    const insp = getWin("inspect");
    if (!didDockInspector) {
      insp.x = Math.max(10, W - insp.w - 10);
      didDockInspector = true;
    }
    const timeWin = getWin("time");
    if (timeWin.y + timeWin.h > H - H_BOT - 6) {
      timeWin.y = Math.max(H_TOP + 6, H - H_BOT - timeWin.h - 10);
    }
    for (const w of windows) {
      w.w = Math.min(w.w, Math.max(200, W - 20));
      w.h = Math.min(w.h, Math.max(104, H - H_TOP - H_BOT - 12));
      w.x = Math.max(0, Math.min(Math.max(0, W - w.w), w.x));
      w.y = Math.max(H_TOP, Math.min(Math.max(H_TOP, H - H_BOT - H_TITLE - 10), w.y));
    }
  }

  function resize() {
    W = window.innerWidth;
    H = window.innerHeight;
    DPR = Math.max(1, Math.round(window.devicePixelRatio || 1));
    canvas.width = W * DPR;
    canvas.height = H * DPR;
    ctx.setTransform(DPR, 0, 0, DPR, 0, 0);
    clampWindowsToViewport();
    if (meta) {
      if (!didInitialFit) {
        fitMapCamera();
        didInitialFit = true;
      }
      if (netLayout !== "constellation") {
        initAgentLayout(false);
      }
    }
    render();
  }
  window.addEventListener("resize", resize);

  async function pollLiveEvents() {
    try {
      const r = await fetch("/api/events");
      if (!r.ok) return;
      const ev = await r.json();
      if (ev.refreshed && ev.years && ev.years.length) {
        const wasLatest = meta && currentYear === meta.years[meta.years.length - 1];
        const [mRes, cRes, sRes] = await Promise.all([fetch("/api/meta"), fetch("/api/chronicle"), fetch("/api/synopsis")]);
        if (mRes.ok) meta = await mRes.json();
        if (cRes.ok) chronicle = await cRes.json();
        if (sRes.ok) synopsisData = await sRes.json();
        if (wasLatest && meta.years.length) currentYear = meta.years[meta.years.length - 1];
        await loadYearData(currentYear);
      }
    } catch (_e) {}
  }

  // --- BOOT ---
  async function boot() {
    resize();
    try {
      const [mRes, cRes, lRes, sRes] = await Promise.all([
        fetch("/api/meta"),
        fetch("/api/chronicle"),
        fetch("/api/lab"),
        fetch("/api/synopsis"),
      ]);
      if (!mRes.ok) throw new Error(`HTTP ${mRes.status}`);
      meta = await mRes.json();
      chronicle = cRes.ok ? await cRes.json() : [];
      labData = lRes.ok ? await lRes.json() : null;
      synopsisData = sRes.ok ? await sRes.json() : null;
      currentYear = meta.years.length ? meta.years[meta.years.length - 1] : 0;
      fitMapCamera();
      didInitialFit = true;
      await loadYearData(currentYear);
      render();
      setInterval(pollLiveEvents, 4000);
    } catch (_err) {
      hoverStatus = "FAILED TO LOAD ARCHIVE METADATA · VERIFY LOCAL AUTON SERVER";
      render();
    }
  }
  boot();
})();
