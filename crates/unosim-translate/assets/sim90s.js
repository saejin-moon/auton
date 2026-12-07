// UNOSIM // 1993 Sim-Workstation Pure-Canvas Desktop UI (Option A: Classic Beveled Gray)
// Strictly local, zero external CDNs, zero rounded corners, 100% pixel-crisp <canvas>.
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
    graphBg: "#0c141c",
    tooltip: "#ffffcc",
    link: "#000080",
    warn: "#8b3a00",
    ok: "#005a28",
  };

  // --- GLOBAL STATE ---
  let W = window.innerWidth;
  let H = window.innerHeight;
  let DPR = 1;
  let meta = null;
  let chronicle = [];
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
  let rasterCache = new Map();
  let selectedPath = null; // [[yr, x, y], ...]
  let selectedPathLabel = "";

  // Agent network state
  let netData = null;
  let netLayout = "clustered"; // "clustered" | "generation" | "map"
  let netEdgesOn = { tom_positive: true, tom_fear: true, lineage: true, genetic_similarity: true, co_parent: true, dialect: false };
  let netCam = { ox: 0, oy: 0, zoom: 1.0 };
  let netPositions = new Map();
  let netGroupBoxes = [];
  let hoveredNetNode = null;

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

  // Chronicle filter
  let chronCat = "ALL";
  // Inspector payload
  let inspectData = null;
  // Status bar text & transient toast
  let hoverStatus = "CLICK MAP OR NODE TO INSPECT · DRAG TO PAN · WHEEL TO ZOOM";
  let toastText = "";
  let toastUntil = 0;

  // Floating 1990s windows (draggable, minimizable/shadeable, closeable, z-ordered)
  const windows = [
    { id: "layers",    title: "LAYERS",           x: 10,  y: 34,  w: 174, h: 356, open: true,  min: false, scroll: 0, maxScroll: 0 },
    { id: "time",      title: "TIME DECK",        x: 10,  y: 400, w: 232, h: 86,  open: true,  min: false, scroll: 0, maxScroll: 0 },
    { id: "inspect",   title: "INSPECTOR",        x: 0,   y: 34,  w: 316, h: 420, open: true,  min: false, scroll: 0, maxScroll: 0 },
    { id: "chronicle", title: "WORLD CHRONICLE",  x: 200, y: 56,  w: 440, h: 380, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "charts",    title: "EVOLUTION CHARTS", x: 10,  y: 496, w: 320, h: 310, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "legend",    title: "KEY / LEGEND",     x: 194, y: 34,  w: 210, h: 178, open: false, min: false, scroll: 0, maxScroll: 0 },
    { id: "labwin",    title: "ABLATION LAB",     x: 20,  y: 56,  w: 420, h: 360, open: false, min: false, scroll: 0, maxScroll: 0 },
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
  let hitboxes = []; // { x, y, w, h, layer, onClick, cursor }
  let currentHitLayer = "backdrop";
  function addHit(x, y, w, h, onClick, cursor) {
    hitboxes.push({ x, y, w, h, layer: currentHitLayer, onClick, cursor: cursor || "pointer" });
  }

  // Interaction drag state
  let mouse = { x: 0, y: 0, down: false };
  let dragWin = null;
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
    // outer white top/left, black bottom/right
    rect(x, y, w - 1, 1, PAL.hi);
    rect(x, y, 1, h - 1, PAL.hi);
    rect(x, y + h - 1, w, 1, PAL.dark);
    rect(x + w - 1, y, 1, h, PAL.dark);
    // inner highlight/shadow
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
    if (active) {
      bevelSunken(x, y, w, h, "#d8d8d8");
      const tw = PF.measure(label, 1);
      PF.draw(ctx, label, x + Math.floor((w - tw) / 2) + 1, y + Math.floor((h - 7) / 2) + 1, textColor || PAL.titleOn, 1);
    } else {
      bevelRaised(x, y, w, h, PAL.face);
      const tw = PF.measure(label, 1);
      PF.draw(ctx, label, x + Math.floor((w - tw) / 2), y + Math.floor((h - 7) / 2), textColor || PAL.dark, 1);
    }
    if (onClick) addHit(x, y, w, h, onClick);
  }
  function drawCheckbox(x, y, w, label, checked, swatch, onClick) {
    bevelSunken(x, y + 1, 11, 11, PAL.well);
    if (checked) {
      rect(x + 3, y + 4, 5, 5, PAL.dark);
      rect(x + 4, y + 5, 3, 3, PAL.titleOn);
    }
    let tx = x + 15;
    if (swatch) {
      rect(tx, y + 2, 8, 9, PAL.dark);
      rect(tx + 1, y + 3, 6, 7, swatch);
      tx += 12;
    }
    PF.draw(ctx, label, tx, y + 3, PAL.dark, 1);
    addHit(x, y, w, 14, onClick);
  }
  function drawRadio(x, y, w, label, selected, onClick) {
    bevelSunken(x, y + 1, 11, 11, PAL.well);
    if (selected) {
      rect(x + 4, y + 4, 3, 5, PAL.titleOn);
      rect(x + 3, y + 5, 5, 3, PAL.titleOn);
    }
    PF.draw(ctx, label, x + 15, y + 3, selected ? PAL.titleOn : PAL.dark, 1);
    addHit(x, y, w, 14, onClick);
  }

  // Deterministic procedural 7x7 symmetric pixel glyph from 64-bit symbol_bits
  function drawPixelGlyph(bitsNum, x, y, cellPx, fg, bg) {
    const s = cellPx || 2;
    const total = s * 7 + 2;
    rect(x, y, total, total, PAL.dark);
    rect(x + 1, y + 1, total - 2, total - 2, bg || "#101c24");
    // Mix JS number safely using 32-bit halves via string/BigInt fallback
    let h1 = 0x9e3779b9;
    let h2 = 0x85ebca6b;
    const str = String(bitsNum);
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

  // --- NETWORK / DATA FETCHING ---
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
      while (rasterCache.size >= 32) {
        const oldestKey = rasterCache.keys().next().value;
        rasterCache.delete(oldestKey);
      }
      rasterCache.set(key, obj);
      return obj;
    } catch (_err) {
      return null;
    }
  }

  async function loadYearData(yr) {
    const reqYr = yr;
    try {
      if (mode === "map") {
        const ps = [fetchRaster(yr, baseLayer, "primary")];
        for (const [k, on] of Object.entries(heatLayers)) {
          if (on) ps.push(fetchRaster(yr, k, "primary"));
        }
        const ovP = fetch(`/api/year/${yr}/overlay?run=primary`).then((r) => (r.ok ? r.json() : null));
        await Promise.all(ps);
        const nextOv = await ovP;
        if (reqYr !== currentYear) return;
        overlay = nextOv;
        render();
      } else if (mode === "agents") {
        const res = await fetch(`/api/network/${yr}?run=primary`);
        if (reqYr !== currentYear) return;
        netData = res.ok ? await res.json() : null;
        computeAgentLayout();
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
    if (nextMode === "map") {
      getWin("layers").open = true;
      getWin("labwin").open = false;
    } else if (nextMode === "agents") {
      getWin("layers").open = false;
      getWin("labwin").open = false;
      getWin("charts").open = true;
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
    const availH = H - 56;
    mapCam.zoom = Math.max(0.5, Math.min(availW / meta.width, availH / meta.height) * 0.94);
    mapCam.x = meta.width / 2;
    mapCam.y = meta.height / 2;
  }
  function mapWorldToScreen(wx, wy) {
    return [(wx - mapCam.x) * mapCam.zoom + W / 2, (wy - mapCam.y) * mapCam.zoom + (H + 24 - 22) / 2];
  }
  function mapScreenToWorld(sx, sy) {
    return [(sx - W / 2) / mapCam.zoom + mapCam.x, (sy - (H + 24 - 22) / 2) / mapCam.zoom + mapCam.y];
  }

  // --- STRUCTURED AGENT NETWORK LAYOUTS (ZERO HAIRBALL!) ---
  function computeAgentLayout() {
    netPositions.clear();
    netGroupBoxes = [];
    if (!netData || !netData.nodes.length) return;
    const nodes = netData.nodes;
    const areaX = 40;
    const areaY = 72;
    const areaW = Math.max(320, W - 380);
    const areaH = Math.max(260, H - 120);

    if (netLayout === "map") {
      const mw = meta ? meta.width : 256;
      const mh = meta ? meta.height : 256;
      const sc = Math.min(areaW / mw, areaH / mh) * 0.9;
      const ox = areaX + (areaW - mw * sc) / 2;
      const oy = areaY + (areaH - mh * sc) / 2;
      for (const nd of nodes) {
        netPositions.set(nd.id, { x: ox + nd.x * sc, y: oy + nd.y * sc });
      }
      netGroupBoxes.push({ x: ox, y: oy, w: mw * sc, h: mh * sc, label: "WORLD COORDINATES" });
    } else if (netLayout === "generation") {
      const byGen = new Map();
      for (const nd of nodes) {
        const g = nd.generation || 0;
        if (!byGen.has(g)) byGen.set(g, []);
        byGen.get(g).push(nd);
      }
      const gens = Array.from(byGen.keys()).sort((a, b) => a - b);
      const colW = Math.max(110, areaW / Math.max(1, gens.length));
      gens.forEach((g, gi) => {
        const list = byGen.get(g);
        const cx = areaX + gi * colW + colW * 0.5;
        netGroupBoxes.push({ x: areaX + gi * colW + 4, y: areaY, w: colW - 8, h: areaH, label: `GEN ${g} (${list.length})` });
        const stepY = Math.max(20, (areaH - 36) / Math.max(1, list.length));
        list.forEach((nd, i) => {
          netPositions.set(nd.id, { x: cx + ((i % 2) ? -14 : 14), y: areaY + 26 + i * stepY });
        });
      });
    } else {
      // CLUSTERED: neat non-overlapping community rings inside labeled boxes + solitary grid
      const byGroup = new Map();
      for (const nd of nodes) {
        const g = nd.group || "solitary";
        if (!byGroup.has(g)) byGroup.set(g, []);
        byGroup.get(g).push(nd);
      }
      const groups = Array.from(byGroup.entries()).sort((a, b) => {
        if (a[0] === "solitary") return 1;
        if (b[0] === "solitary") return -1;
        return b[1].length - a[1].length;
      });
      const cols = Math.max(1, Math.ceil(Math.sqrt(groups.length * (areaW / areaH))));
      const rows = Math.max(1, Math.ceil(groups.length / cols));
      const cellW = Math.max(140, areaW / cols);
      const cellH = Math.max(120, areaH / rows);
      groups.forEach(([gname, list], gi) => {
        const gx = areaX + (gi % cols) * cellW + 6;
        const gy = areaY + Math.floor(gi / cols) * cellH + 6;
        const gw = cellW - 12;
        const gh = cellH - 12;
        netGroupBoxes.push({ x: gx, y: gy, w: gw, h: gh, label: `${gname.toUpperCase()} (${list.length})` });
        if (gname === "solitary" && list.length > 6) {
          const gc = Math.max(2, Math.ceil(Math.sqrt(list.length)));
          const gr = Math.max(1, Math.ceil(list.length / gc));
          list.forEach((nd, i) => {
            const px = gx + 18 + ((i % gc) + 0.5) * ((gw - 36) / gc);
            const py = gy + 24 + (Math.floor(i / gc) + 0.5) * ((gh - 34) / gr);
            netPositions.set(nd.id, { x: px, y: py });
          });
        } else {
          const cx = gx + gw / 2;
          const cy = gy + 14 + (gh - 18) / 2;
          const rad = Math.max(18, Math.min(gw, gh - 24) * 0.36);
          list.forEach((nd, i) => {
            const ang = (i / Math.max(1, list.length)) * Math.PI * 2 - Math.PI / 2;
            const r = list.length === 1 ? 0 : rad;
            netPositions.set(nd.id, { x: cx + Math.cos(ang) * r, y: cy + Math.sin(ang) * r });
          });
        }
      });
    }
  }

  // --- BACKDROP RENDERERS ---
  function drawMapBackdrop() {
    rect(0, 24, W, H - 46, PAL.mapBg);
    if (!meta) {
      PF.draw(ctx, "LOADING WORLD ARCHIVE...", 20, 40, "#55ffff", 2);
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
      const COMM_STYLE = {
        social:  { fill: "rgba(56, 189, 248, 0.16)", stroke: "#55ffff", dash: [] },
        dialect: { fill: "rgba(255, 190, 50, 0.15)", stroke: "#ffbf30", dash: [5, 3] },
        spatial: { fill: "rgba(190, 140, 255, 0.14)", stroke: "#d098ff", dash: [2, 2] },
      };
      for (const c of overlay.communities || []) {
        if (!commLayers[c.layer] || !c.hull || c.hull.length < 3) continue;
        const st = COMM_STYLE[c.layer] || COMM_STYLE.social;
        ctx.save();
        ctx.beginPath();
        c.hull.forEach(([hx, hy], idx) => {
          const [sx, sy] = mapWorldToScreen(hx, hy);
          if (idx === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
        });
        ctx.closePath();
        ctx.fillStyle = st.fill;
        ctx.fill();
        ctx.strokeStyle = st.stroke;
        ctx.lineWidth = 1.5;
        ctx.setLineDash(st.dash);
        ctx.stroke();
        ctx.setLineDash([]);
        const [cx, cy] = mapWorldToScreen(c.centroid[0], c.centroid[1]);
        const yOff = c.layer === "dialect" ? 11 : c.layer === "spatial" ? 22 : -10;
        const lbl = `${c.id}(${c.member_count})`;
        const lw = PF.measure(lbl, 1) + 4;
        rect(cx + 3, cy + yOff - 1, lw, 10, "rgba(8,16,24,0.82)");
        PF.draw(ctx, lbl, cx + 5, cy + yOff + 1, st.stroke, 1);
        ctx.restore();
      }

      // Pixel sprites for physical assemblies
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

      // Crisp 1990s pixel sprites for organisms (shape by locomotion, color by thermoregulation)
      if (spriteLayers.agents) {
        for (const ag of overlay.agents || []) {
          const [sx, sy] = mapWorldToScreen(ag.x, ag.y);
          const ix = Math.floor(sx);
          const iy = Math.floor(sy);
          const col = ag.endo >= 0.6 ? "#ff5566" : ag.endo <= 0.35 ? "#44ee88" : "#ffdd44";
          if (ag.loco === 1) {
            // Amphibious: crisp pixel diamond
            rect(ix - 3, iy - 1, 7, 3, "#000000");
            rect(ix - 1, iy - 3, 3, 7, "#000000");
            rect(ix - 2, iy, 5, 1, col);
            rect(ix, iy - 2, 1, 5, col);
            rect(ix - 1, iy - 1, 3, 3, col);
          } else if (ag.loco === 2) {
            // Climbing: crisp pixel upward triangle
            rect(ix - 3, iy + 1, 7, 2, "#000000");
            rect(ix - 2, iy - 1, 5, 2, "#000000");
            rect(ix - 1, iy - 3, 3, 2, "#000000");
            rect(ix - 2, iy + 1, 5, 1, col);
            rect(ix - 1, iy - 1, 3, 2, col);
            rect(ix, iy - 2, 1, 1, col);
          } else {
            // Terrestrial: crisp pixel square badge
            rect(ix - 3, iy - 3, 7, 7, "#000000");
            rect(ix - 2, iy - 2, 5, 5, col);
            rect(ix - 1, iy - 1, 2, 2, "#ffffff");
          }
        }
      }
    }

    // Selected entity cross-year migration/life breadcrumb path
    if (selectedPath && selectedPath.length >= 2) {
      ctx.save();
      ctx.strokeStyle = "#ffff55";
      ctx.lineWidth = 2;
      ctx.beginPath();
      selectedPath.forEach((pt, idx) => {
        const [sx, sy] = mapWorldToScreen(pt[1], pt[2]);
        if (idx === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
      });
      ctx.stroke();
      selectedPath.forEach((pt) => {
        const [sx, sy] = mapWorldToScreen(pt[1], pt[2]);
        rect(sx - 3, sy - 3, 6, 6, "#000000");
        rect(sx - 2, sy - 2, 4, 4, "#ffff55");
      });
      ctx.restore();
    }
  }

  function drawAgentsBackdrop() {
    rect(0, 24, W, H - 46, PAL.graphBg);
    // Crisp 90s toolbar strip
    bevelRaised(0, 24, W, 24, PAL.face);
    let bx = 6;
    drawBtn(bx, 27, 76, 18, "CLUSTERED", netLayout === "clustered", () => { netLayout = "clustered"; computeAgentLayout(); render(); }); bx += 80;
    drawBtn(bx, 27, 82, 18, "GENERATION", netLayout === "generation", () => { netLayout = "generation"; computeAgentLayout(); render(); }); bx += 86;
    drawBtn(bx, 27, 66, 18, "MAP POS", netLayout === "map", () => { netLayout = "map"; computeAgentLayout(); render(); }); bx += 76;

    const edgeToggles = [
      ["tom_positive", "TRUST", "#44ee88"],
      ["tom_fear", "FEAR", "#ff5566"],
      [netData && netData.lineage_mode === "exact_provenance" ? "lineage" : "genetic_similarity", "LINEAGE", "#55ffff"],
      ["dialect", "DIALECT", "#ffbf30"],
    ];
    for (const [k, lbl, col] of edgeToggles) {
      drawCheckbox(bx, 29, 76, lbl, !!netEdgesOn[k], col, () => { netEdgesOn[k] = !netEdgesOn[k]; render(); });
      bx += 78;
    }
    if (netData) {
      const badge = netData.lineage_mode === "exact_provenance" ? "LINEAGE: EXACT SQLITE" : "LINEAGE: GENOME64 SIM";
      PF.draw(ctx, badge, W - PF.measure(badge, 1) - 10, 32, PAL.titleOn, 1);
    }

    if (!netData || !netData.nodes.length) {
      PF.draw(ctx, "NO LIVING ORGANISMS IN THIS YEAR.", 30, 80, "#ffbf30", 2);
      return;
    }

    const toS = (p) => [p.x * netCam.zoom + netCam.ox, p.y * netCam.zoom + netCam.oy];

    // Clip graph content strictly below toolbar and above bottom status bar
    ctx.save();
    ctx.beginPath();
    ctx.rect(0, 48, W, Math.max(0, H - 70));
    ctx.clip();

    // Group containers
    for (const box of netGroupBoxes) {
      const [x1, y1] = toS({ x: box.x, y: box.y });
      const bw = box.w * netCam.zoom;
      const bh = box.h * netCam.zoom;
      rect(x1, y1, bw, bh, "rgba(18, 30, 42, 0.72)");
      ctx.strokeStyle = "#2d4b63";
      ctx.lineWidth = 1;
      ctx.strokeRect(Math.floor(x1) + 0.5, Math.floor(y1) + 0.5, Math.floor(bw), Math.floor(bh));
      rect(x1, y1, bw, 14, "#1a2f42");
      PF.draw(ctx, box.label, x1 + 5, y1 + 3, "#9fd8ff", 1);
    }

    // Hover-focus set
    const focused = new Set();
    const hoveredReasons = [];
    if (hoveredNetNode) {
      focused.add(hoveredNetNode.id);
      for (const e of netData.edges) {
        if (!netEdgesOn[e.kind] && !(e.kind === "co_parent" && netEdgesOn.genetic_similarity)) continue;
        if (e.source === hoveredNetNode.id) {
          focused.add(e.target);
          hoveredReasons.push({ peer: e.target, kind: e.kind, reason: e.reason });
        } else if (e.target === hoveredNetNode.id) {
          focused.add(e.source);
          hoveredReasons.push({ peer: e.source, kind: e.kind, reason: e.reason });
        }
      }
    }

    const EDGE_COL = {
      tom_positive: "#44ee88",
      tom_fear: "#ff5566",
      lineage: "#55ffff",
      genetic_similarity: "#66aaff",
      co_parent: "#ff88cc",
      dialect: "#ffbf30",
    };

    for (const e of netData.edges) {
      if (!netEdgesOn[e.kind] && !(e.kind === "co_parent" && netEdgesOn.genetic_similarity)) continue;
      const p1 = netPositions.get(e.source);
      const p2 = netPositions.get(e.target);
      if (!p1 || !p2) continue;
      const isFocusEdge = !hoveredNetNode || e.source === hoveredNetNode.id || e.target === hoveredNetNode.id;
      const [x1, y1] = toS(p1);
      const [x2, y2] = toS(p2);
      ctx.save();
      ctx.globalAlpha = isFocusEdge ? (hoveredNetNode ? 0.95 : 0.45) : 0.08;
      ctx.strokeStyle = EDGE_COL[e.kind] || "#aaaaaa";
      ctx.lineWidth = isFocusEdge && hoveredNetNode ? 2 : 1;
      ctx.beginPath();
      ctx.moveTo(x1, y1);
      ctx.lineTo(x2, y2);
      ctx.stroke();
      ctx.restore();
    }

    const REPRO_COL = {
      "asexual-fission": "#44ee88",
      "hermaphroditic": "#ffbf30",
      "multi-mating-type": "#cc88ff",
      "binary-sexual": "#55ffff",
    };

    for (const nd of netData.nodes) {
      const p = netPositions.get(nd.id);
      if (!p) continue;
      const [sx, sy] = toS(p);
      const dim = hoveredNetNode && !focused.has(nd.id);
      const isHov = hoveredNetNode && hoveredNetNode.id === nd.id;
      ctx.save();
      ctx.globalAlpha = dim ? 0.16 : 1.0;
      const r = isHov ? 5 : 4;
      rect(sx - r - 1, sy - r - 1, r * 2 + 2, r * 2 + 2, isHov ? "#ffff55" : "#000000");
      rect(sx - r, sy - r, r * 2, r * 2, REPRO_COL[nd.kind] || "#55ffff");
      if (netData.nodes.length <= 90 || isHov || (hoveredNetNode && focused.has(nd.id))) {
        PF.draw(ctx, nd.label, sx + r + 3, sy - 3, isHov ? "#ffff55" : "#e6f0f8", 1);
      }
      ctx.restore();
    }
    ctx.restore();

    // Hover tooltip explaining WHY the organism is connected (lines wrapped cleanly inside box)
    if (hoveredNetNode) {
      const idToLabel = new Map(netData.nodes.map((n) => [n.id, n.label]));
      const rawLines = [
        `${hoveredNetNode.label} (${hoveredNetNode.kind})`,
        hoveredNetNode.detail,
      ];
      if (hoveredReasons.length) {
        rawLines.push("--- CONNECTIONS ---");
        for (const hr of hoveredReasons.slice(0, 7)) {
          rawLines.push(`${idToLabel.get(hr.peer) || hr.peer}: ${hr.reason}`);
        }
        if (hoveredReasons.length > 7) rawLines.push(`+ ${hoveredReasons.length - 7} more...`);
      } else {
        rawLines.push("No active edges for selected filters.");
      }
      const lines = [];
      for (const rl of rawLines) {
        for (const wl of PF.wrap(rl, 320, 1)) lines.push(wl);
      }
      const tw = Math.min(340, Math.max(...lines.map((l) => PF.measure(l, 1))) + 14);
      const th = lines.length * 11 + 10;
      const tx = Math.max(8, Math.min(W - tw - 12, mouse.x + 14));
      const ty = Math.min(H - th - 28, Math.max(54, mouse.y + 10));
      bevelRaised(tx, ty, tw, th, PAL.tooltip);
      lines.forEach((l, i) => PF.draw(ctx, l, tx + 6, ty + 5 + i * 11, i === 0 ? PAL.titleOn : PAL.dark, 1));
    }
  }

  function drawCultureBackdrop() {
    rect(0, 24, W, H - 46, PAL.graphBg);
    bevelRaised(0, 24, W, 24, PAL.face);
    let bx = 6;
    drawCheckbox(bx, 29, 134, "MULTI-STEP ONLY", cultMultiOnly, "#44ee88", () => { cultMultiOnly = !cultMultiOnly; render(); }); bx += 138;
    drawCheckbox(bx, 29, 86, "SYMBOLS", cultShowSymbols, "#ffbf30", () => { cultShowSymbols = !cultShowSymbols; render(); }); bx += 90;
    drawCheckbox(bx, 29, 80, "HABITS", cultShowHabits, "#55ffff", () => { cultShowHabits = !cultShowHabits; render(); }); bx += 88;

    // Search box (click to type via hidden kbdBridge)
    const sbW = 200;
    bevelSunken(bx, 27, sbW, 18, cultSearchActive ? "#ffffcc" : PAL.well);
    const sLbl = cultSearch ? `FIND: ${cultSearch}_` : "CLICK TO FILTER GLYPHS/HABITS...";
    PF.draw(ctx, sLbl.slice(0, 31), bx + 4, 32, cultSearch ? PAL.dark : PAL.sh, 1);
    addHit(bx, 27, sbW, 18, () => {
      cultSearchActive = true;
      kbdBridge.value = cultSearch;
      kbdBridge.focus();
      render();
    }, "text");
    if (cultSearch) {
      drawBtn(bx + sbW + 4, 27, 22, 18, "X", false, () => { cultSearch = ""; kbdBridge.value = ""; render(); });
    }

    if (!cultData) {
      PF.draw(ctx, "LOADING CULTURE & MIND DATA...", 30, 80, "#55ffff", 2);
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

    // 3-Column Tiered Bipartite Geometry (zero overlap!)
    const padX = 24;
    const colGap = 64;
    const availW = Math.max(540, W - padX * 2 - 20);
    const colW = Math.floor((availW - colGap * 2) / 3);
    const c1X = padX;
    const c2X = c1X + colW + colGap;
    const c3X = c2X + colW + colGap;
    const headerY = 56;
    const rowTop = 76;
    const rowH = 24;

    // Column headers
    const headers = [
      [c1X, `COMMUNITIES (${comms.length})`, "#55ffff"],
      [c2X, `SHARED GLYPHS (${syms.length})`, "#ffbf30"],
      [c3X, `RECURRING HABITS (${habs.length})`, "#44ee88"],
    ];
    for (const [cx, title, col] of headers) {
      rect(cx, headerY, colW, 16, "#162636");
      ctx.strokeStyle = "#355570";
      ctx.strokeRect(cx + 0.5, headerY + 0.5, colW, 16);
      PF.draw(ctx, title, cx + 6, headerY + 4, col, 1);
    }

    const maxRows = Math.max(comms.length, syms.length, habs.length, 1);
    const maxScroll = Math.max(0, maxRows * rowH - (H - rowTop - 74));
    cultScrollY = Math.max(0, Math.min(maxScroll, cultScrollY));

    // Map node IDs to their rendered boxes
    cultRowBoxes = [];
    const posById = new Map();
    const layCol = (list, cx) => {
      list.forEach((nd, i) => {
        const ry = rowTop + i * rowH - cultScrollY;
        const box = { nd, x: cx, y: ry, w: colW, h: rowH - 3 };
        posById.set(nd.id, box);
        if (ry + rowH > rowTop && ry < H - 64) {
          cultRowBoxes.push(box);
        }
      });
    };
    layCol(comms, c1X);
    layCol(syms, c2X);
    layCol(habs, c3X);

    // Determine hover-focus set across all 3 columns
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
    ctx.rect(0, rowTop - 2, W, H - rowTop - 62);
    ctx.clip();

    // Draw clean stepped/smooth connectors between columns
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

    // Draw column row plates
    for (const box of cultRowBoxes) {
      const nd = box.nd;
      const isHov = hoveredCultNode && hoveredCultNode.id === nd.id;
      const dim = hoveredCultNode && !focusSet.has(nd.id);
      ctx.save();
      ctx.globalAlpha = dim ? 0.22 : 1.0;
      const bg = isHov ? "#223e58" : "#12202d";
      const border = isHov ? "#ffff55" : nd.kind === "community" ? "#3b7699" : nd.kind === "symbol" ? "#997222" : "#2b8055";
      rect(box.x, box.y, box.w, box.h, bg);
      ctx.strokeStyle = border;
      ctx.lineWidth = 1;
      ctx.strokeRect(box.x + 0.5, box.y + 0.5, box.w - 1, box.h - 1);

      let tx = box.x + 5;
      if (nd.kind === "symbol" && (nd.symbol_bits_hex || nd.symbol_bits != null)) {
        drawPixelGlyph(nd.symbol_bits_hex || nd.symbol_bits, box.x + 3, box.y + 2, 2, "#ffbf30", "#0b141c");
        tx = box.x + 24;
      }
      const maxChars = Math.max(8, Math.floor((box.w - (tx - box.x) - 6) / 6));
      const text = nd.label.length > maxChars ? nd.label.slice(0, maxChars - 2) + ".." : nd.label;
      PF.draw(ctx, text, tx, box.y + 7, isHov ? "#ffff55" : "#e6f0f8", 1);
      ctx.restore();
    }
    ctx.restore();

    // Bottom decoded detail bar (always readable, zero clipping!)
    const barY = H - 62;
    bevelSunken(12, barY, W - 24, 36, PAL.parchment);
    if (hoveredCultNode) {
      PF.draw(ctx, `${hoveredCultNode.kind.toUpperCase()}: ${hoveredCultNode.label}`, 18, barY + 5, PAL.titleOn, 1);
      const detLines = PF.wrap(hoveredCultNode.detail, W - 40, 1);
      PF.draw(ctx, detLines[0] || "", 18, barY + 18, PAL.dark, 1);
    } else {
      PF.draw(ctx, "HOVER ANY COMMUNITY, GLYPH, OR HABIT TO TRACE ITS CONNECTIONS AND DECODED MEANING. WHEEL TO SCROLL.", 18, barY + 13, PAL.sh, 1);
    }
  }

  function drawLabBackdrop() {
    rect(0, 24, W, H - 46, PAL.mapBg);
    bevelRaised(0, 24, W, 24, PAL.face);
    let bx = 6;
    for (const [k, lbl] of [["terrain","TERRAIN"],["flora","FLORA"],["temperature","TEMP"],["scent","SCENT"],["pathogens","PATHOGEN"],["structures","STRUCT"]]) {
      drawBtn(bx, 27, 66, 18, lbl, labLayer === k, () => { labLayer = k; loadYearData(currentYear); });
      bx += 70;
    }
    const halfW = Math.floor(W / 2);
    const viewY = 48;
    const viewH = H - 70;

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
      bevelRaised(x0 + 8, viewY + 8, PF.measure(label, 1) + 14, 16, PAL.face);
      PF.draw(ctx, label, x0 + 15, viewY + 12, PAL.titleOn, 1);
      ctx.restore();
    };

    drawHalf(0, halfW - 2, labRasterA, "PRIMARY");
    rect(halfW - 2, viewY, 4, viewH, PAL.face);
    drawHalf(halfW + 2, W - halfW - 2, labRasterB, "COMPARE");
  }

  // --- FLOATING 1990s WINDOWS ---
  function drawWindowFrame(win, isTop, drawBody) {
    if (!win.open) return;
    currentHitLayer = "win:" + win.id;
    const drawH = win.min ? 20 : win.h;
    bevelRaised(win.x, win.y, win.w, drawH, PAL.face);
    // Titlebar
    rect(win.x + 3, win.y + 3, win.w - 6, 14, isTop ? PAL.titleOn : PAL.titleOff);
    PF.draw(ctx, win.title, win.x + 7, win.y + 6, PAL.hi, 1);
    // Minimize/Shade [_] and Close [X] buttons
    drawBtn(win.x + win.w - 33, win.y + 4, 14, 12, win.min ? "+" : "_", false, () => {
      win.min = !win.min;
      bringToFront(win);
      render();
    });
    drawBtn(win.x + win.w - 18, win.y + 4, 14, 12, "X", false, () => {
      win.open = false;
      render();
    });
    if (!win.min && drawBody) {
      drawBody(win);
    }
  }

  function drawLayersWindow(win) {
    let y = win.y + 24;
    const x = win.x + 8;
    const w = win.w - 16;
    PF.draw(ctx, "GEO BASE", x, y, PAL.titleOn, 1); y += 12;
    for (const [k, lbl] of [["terrain","TOPO & RIVERS"],["biomes","ECOZONES"],["flora","FLORA BIOMASS"],["temperature","TEMP & FIRES"]]) {
      drawRadio(x, y, w, lbl, baseLayer === k, () => { baseLayer = k; loadYearData(currentYear); });
      y += 15;
    }
    y += 4; PF.draw(ctx, "COMMUNAL (OVERLAP)", x, y, PAL.titleOn, 1); y += 12;
    drawCheckbox(x, y, w, "SOCIAL BONDS", commLayers.social, "#55ffff", () => { commLayers.social = !commLayers.social; render(); }); y += 15;
    drawCheckbox(x, y, w, "DIALECT / CULT", commLayers.dialect, "#ffbf30", () => { commLayers.dialect = !commLayers.dialect; render(); }); y += 15;
    drawCheckbox(x, y, w, "CO-HABITATION", commLayers.spatial, "#d098ff", () => { commLayers.spatial = !commLayers.spatial; render(); }); y += 18;

    PF.draw(ctx, "FIELD HEATMAPS", x, y, PAL.titleOn, 1); y += 12;
    for (const [k, lbl, sw] of [
      ["scent","SCENT PLUMES","#60d090"],
      ["pathogens","PATHOGENS","#ff4488"],
      ["structures","WALLS / DIGS","#d98218"],
      ["compaction","TRAILS","#b09060"],
      ["marks","MARKS","#f5d05c"],
      ["em_pulses","EM PULSES","#60d7ff"],
    ]) {
      drawCheckbox(x, y, w, lbl, !!heatLayers[k], sw, () => { heatLayers[k] = !heatLayers[k]; loadYearData(currentYear); });
      y += 15;
    }
    y += 4; PF.draw(ctx, "SPRITES", x, y, PAL.titleOn, 1); y += 12;
    drawCheckbox(x, y, w, "ORGANISMS", spriteLayers.agents, "#44ee88", () => { spriteLayers.agents = !spriteLayers.agents; render(); }); y += 15;
    drawCheckbox(x, y, w, "ASSEMBLIES", spriteLayers.assemblies, "#d98218", () => { spriteLayers.assemblies = !spriteLayers.assemblies; render(); }); y += 18;

    drawBtn(x, y, 48, 18, "ZOOM+", false, () => { mapCam.zoom = Math.min(20, mapCam.zoom * 1.3); render(); });
    drawBtn(x + 52, y, 48, 18, "ZOOM-", false, () => { mapCam.zoom = Math.max(0.4, mapCam.zoom * 0.75); render(); });
    drawBtn(x + 104, y, 52, 18, "FIT", false, () => { fitMapCamera(); render(); });
  }

  function drawTimeWindow(win) {
    if (!meta || !meta.years.length) return;
    const x = win.x + 8;
    const y = win.y + 24;
    const yrs = meta.years;
    const idx = Math.max(0, yrs.indexOf(currentYear));
    const sum = meta.series.find((s) => s.year === currentYear);
    const popStr = sum ? `Y${String(currentYear).padStart(3,"0")} · POP ${sum.population} · ASM ${sum.live_assemblies}` : `Y${String(currentYear).padStart(3,"0")}`;
    bevelSunken(x, y, win.w - 16, 16, PAL.crt);
    PF.draw(ctx, popStr, x + 5, y + 4, "#33ff99", 1);

    const by = y + 20;
    drawBtn(x, by, 26, 18, "|<", false, () => setYear(yrs[0]));
    drawBtn(x + 28, by, 24, 18, "<", false, () => setYear(yrs[Math.max(0, idx - 1)]));
    drawBtn(x + 54, by, 54, 18, playTimer ? "STOP" : "PLAY", !!playTimer, () => {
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
    });
    drawBtn(x + 110, by, 24, 18, ">", false, () => setYear(yrs[Math.min(yrs.length - 1, idx + 1)]));
    drawBtn(x + 136, by, 26, 18, ">|", false, () => setYear(yrs[yrs.length - 1]));

    // Scrubber track
    const sy = by + 23;
    const sw = win.w - 16;
    bevelSunken(x, sy, sw, 12, "#a0a0a0");
    const frac = yrs.length > 1 ? idx / (yrs.length - 1) : 0;
    const thumbX = x + 2 + Math.floor(frac * (sw - 14));
    bevelRaised(thumbX, sy + 1, 10, 10, PAL.face);
    addHit(x, sy - 2, sw, 16, (mx) => {
      const f = Math.max(0, Math.min(1, (mx - x) / Math.max(1, sw)));
      setYear(yrs[Math.round(f * (yrs.length - 1))]);
    });
  }

  function drawInspectorWindow(win) {
    const x = win.x + 6;
    const y = win.y + 22;
    const w = win.w - 12;
    // Prose mode tabs
    drawBtn(x, y, 64, 16, "STORY", proseMode === "narrative", () => { proseMode = "narrative"; render(); });
    drawBtn(x + 66, y, 64, 16, "FIELD", proseMode === "field_journal", () => { proseMode = "field_journal"; render(); });
    drawBtn(x + 132, y, 52, 16, "RAW", proseMode === "raw_evidence", () => { proseMode = "raw_evidence"; render(); });

    const bodyY = y + 20;
    const bodyH = win.h - 48;
    bevelSunken(x, bodyY, w, bodyH, PAL.parchment);

    if (!inspectData) {
      const lines = PF.wrap("Click any tile, organism, community, or physical assembly on the map or graph to inspect it here.", w - 16, 1);
      lines.forEach((l, i) => PF.draw(ctx, l, x + 8, bodyY + 10 + i * 11, PAL.sh, 1));
      win.maxScroll = 0;
      return;
    }

    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, bodyY + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = bodyY + 8 - win.scroll;
    const innerW = w - 18;
    PF.draw(ctx, inspectData.title, x + 8, cy, PAL.titleOn, 1); cy += 11;
    PF.draw(ctx, inspectData.subtitle, x + 8, cy, PAL.sh, 1); cy += 14;

    const prose = inspectData.text[proseMode] || inspectData.text.narrative || "";
    const wrapped = PF.wrap(prose, innerW, 1);
    for (const ln of wrapped) {
      if (cy > bodyY - 12 && cy < bodyY + bodyH + 12) {
        PF.draw(ctx, ln, x + 8, cy, PAL.dark, 1);
      }
      cy += 11;
    }
    cy += 6;

    // Assembly pixel blueprint diagram!
    if (inspectData.blueprint_nodes && inspectData.blueprint_nodes.length) {
      const bpH = 88;
      if (cy + bpH > bodyY && cy < bodyY + bodyH) {
        bevelSunken(x + 8, cy, innerW, bpH, PAL.crt);
        const nodes = inspectData.blueprint_nodes;
        const cx0 = x + 8 + innerW / 2;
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
          rect(px - 6, py - 6, 12, 12, "#000000");
          rect(px - 5, py - 5, 10, 10, BOND_COL[n.bond] || "#cccccc");
          if (n.hollow) rect(px - 2, py - 2, 4, 4, n.has_fluid ? "#3399ff" : "#101c24");
          if (n.temp_c > 70) rect(px - 5, py - 7, 10, 2, "#ff5522");
        });
        PF.draw(ctx, "BLUEPRINT", x + 12, cy + 4, "#33ff99", 1);
      }
      cy += bpH + 8;
    }

    // 2-column stats grid
    if (inspectData.stats && inspectData.stats.length) {
      const colW = Math.floor(innerW / 2);
      for (let i = 0; i < inspectData.stats.length; i += 2) {
        if (cy > bodyY - 12 && cy < bodyY + bodyH + 12) {
          const [k1, v1] = inspectData.stats[i];
          PF.draw(ctx, `${k1}:`, x + 8, cy, PAL.sh, 1);
          PF.draw(ctx, v1, x + 8 + PF.measure(k1 + ": ", 1), cy, PAL.dark, 1);
          if (inspectData.stats[i + 1]) {
            const [k2, v2] = inspectData.stats[i + 1];
            PF.draw(ctx, `${k2}:`, x + 8 + colW, cy, PAL.sh, 1);
            PF.draw(ctx, v2, x + 8 + colW + PF.measure(k2 + ": ", 1), cy, PAL.dark, 1);
          }
        }
        cy += 11;
      }
      cy += 6;
    }

    // Clickable entity links
    if (inspectData.links && inspectData.links.length) {
      PF.draw(ctx, "LINKS:", x + 8, cy, PAL.titleOn, 1); cy += 12;
      let lx = x + 8;
      for (const lk of inspectData.links) {
        const bw = PF.measure(lk.label, 1) + 10;
        if (lx + bw > x + innerW + 8) { lx = x + 8; cy += 18; }
        if (cy >= bodyY + 2 && cy + 15 <= bodyY + bodyH - 2) {
          drawBtn(lx, cy, bw, 15, lk.label, false, () => {
            if (lk.kind === "community") inspectEntity(`/api/community/${encodeURIComponent(lk.target)}?year=${currentYear}`);
            else if (lk.kind === "agent") inspectEntity(`/api/agent/${lk.target}?year=${currentYear}`);
          }, PAL.link);
        }
        lx += bw + 4;
      }
      cy += 22;
    }

    // Strata or Top Routines list
    if (inspectData.items && inspectData.items.length) {
      PF.draw(ctx, inspectData.kind === "tile" ? "CRUSTAL STRATA:" : "LEARNED ROUTINES:", x + 8, cy, PAL.titleOn, 1);
      cy += 12;
      for (const it of inspectData.items) {
        for (const ln of PF.wrap(it, innerW, 1)) {
          if (cy > bodyY - 12 && cy < bodyY + bodyH + 12) PF.draw(ctx, ln, x + 8, cy, PAL.dark, 1);
          cy += 10;
        }
      }
      cy += 6;
    }

    // Organism Lexicon glyphs
    if (inspectData.glyphs && inspectData.glyphs.length) {
      PF.draw(ctx, "LEARNED SIGNALS:", x + 8, cy, PAL.titleOn, 1); cy += 12;
      for (const gl of inspectData.glyphs) {
        if (cy + 16 > bodyY && cy < bodyY + bodyH) {
          drawPixelGlyph(gl.bits_hex || gl.bits, x + 8, cy, 2, "#ffbf30", "#101c24");
          PF.draw(ctx, gl.hex, x + 28, cy + 1, PAL.titleOn, 1);
          const rls = PF.wrap(gl.rule, innerW - 22, 1);
          rls.forEach((l, ri) => PF.draw(ctx, l, x + 28, cy + 10 + ri * 10, PAL.dark, 1));
          cy += Math.max(20, 12 + rls.length * 10);
        } else {
          cy += 28;
        }
      }
    }

    const totalH = (cy + win.scroll) - bodyY + 12;
    win.maxScroll = Math.max(0, totalH - bodyH);
    ctx.restore();
  }

  function drawChronicleWindow(win) {
    const x = win.x + 6;
    const y = win.y + 22;
    const w = win.w - 12;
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
      const bw = PF.measure(lbl, 1) + 10;
      drawBtn(bx, y, bw, 16, lbl, chronCat === key, () => { chronCat = key; win.scroll = 0; render(); });
      bx += bw + 3;
    }
    drawBtn(x + w - 48, y, 48, 16, proseMode === "narrative" ? "STORY" : proseMode === "field_journal" ? "FIELD" : "RAW", false, () => {
      proseMode = proseMode === "narrative" ? "field_journal" : proseMode === "field_journal" ? "raw_evidence" : "narrative";
      render();
    });

    const bodyY = y + 20;
    const bodyH = win.h - 48;
    bevelSunken(x, bodyY, w, bodyH, PAL.parchment);

    const list = chronicle.filter((e) => chronCat === "ALL" || e.category === chronCat).slice().reverse();
    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, bodyY + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = bodyY + 8 - win.scroll;
    for (const e of list) {
      const txt = e.text[proseMode] || e.text.narrative;
      const lines = PF.wrap(txt, w - 20, 1);
      const cardH = 18 + lines.length * 11 + 8;
      if (cy + cardH > bodyY && cy < bodyY + bodyH) {
        rect(x + 6, cy, w - 14, 14, "#e2dcc8");
        PF.draw(ctx, `Y${String(e.year).padStart(3,"0")} · ${e.category.toUpperCase()}`, x + 10, cy + 3, PAL.titleOn, 1);
        let rx = x + w - 12;
        const btnVisible = cy >= bodyY + 2 && cy + 14 <= bodyY + bodyH - 2;
        if (e.location) {
          const glbl = `GO (${e.location[0]},${e.location[1]})`;
          const gw = PF.measure(glbl, 1) + 8;
          rx -= gw;
          drawBtn(rx, cy, gw, 14, glbl, false, btnVisible ? () => {
            currentYear = e.year;
            switchMode("map");
            mapCam.x = e.location[0];
            mapCam.y = e.location[1];
            mapCam.zoom = Math.max(mapCam.zoom, 3.5);
            inspectEntity(`/api/tile?year=${e.year}&x=${e.location[0]}&y=${e.location[1]}`);
          } : null, PAL.ok);
          rx -= 4;
        }
        if (e.entity_ref) {
          const primaryRef = e.entity_ref.split(",")[0].trim();
          const elbl = `VIEW ${primaryRef}`;
          const ew = PF.measure(elbl, 1) + 8;
          rx -= ew;
          drawBtn(rx, cy, ew, 14, elbl, false, btnVisible ? () => {
            setYear(e.year);
            inspectEntity(`/api/community/${encodeURIComponent(primaryRef)}?year=${e.year}`);
          } : null, PAL.link);
        }
        lines.forEach((l, li) => PF.draw(ctx, l, x + 10, cy + 17 + li * 11, PAL.dark, 1));
      }
      cy += cardH;
    }
    win.maxScroll = Math.max(0, (cy + win.scroll) - bodyY + 10 - bodyH);
    ctx.restore();
  }

  function drawOscilloscopeChart(x, y, w, h, title, ptsA, ptsB, colorA, colorB, yMin, yMax) {
    bevelSunken(x, y, w, h, PAL.crt);
    // Dotted CRT grid
    ctx.fillStyle = PAL.crtGrid;
    for (let gx = x + 36; gx < x + w - 6; gx += 24) {
      for (let gy = y + 16; gy < y + h - 8; gy += 6) ctx.fillRect(gx, gy, 1, 1);
    }
    for (let gy = y + 16; gy < y + h - 8; gy += 16) {
      for (let gx = x + 36; gx < x + w - 6; gx += 6) ctx.fillRect(gx, gy, 1, 1);
    }
    PF.draw(ctx, title, x + 5, y + 4, "#9fd8b8", 1);
    const span = Math.max(1e-4, yMax - yMin);
    PF.draw(ctx, yMax >= 10 ? yMax.toFixed(0) : yMax.toFixed(2), x + 4, y + 16, "#558870", 1);
    PF.draw(ctx, yMin >= 10 ? yMin.toFixed(0) : yMin.toFixed(2), x + 4, y + h - 14, "#558870", 1);

    const px0 = x + 34, px1 = x + w - 8;
    const py0 = y + 16, py1 = y + h - 8;
    const plotSeries = (pts, col) => {
      if (!pts || !pts.length) return;
      ctx.strokeStyle = col;
      ctx.lineWidth = 1.5;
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
        rect(px0 + (px1 - px0) / 2 - 2, sy0 - 2, 4, 4, col);
      }
    };
    plotSeries(ptsA, colorA);
    if (ptsB) plotSeries(ptsB, colorB);

    // Current-year vertical cursor
    if (ptsA && ptsA.length) {
      const ci = ptsA.findIndex((p) => p[0] === currentYear);
      if (ci >= 0) {
        const fx = ptsA.length > 1 ? ci / (ptsA.length - 1) : 0.5;
        const cx = Math.floor(px0 + fx * (px1 - px0));
        rect(cx, py0, 1, py1 - py0, "rgba(255,255,255,0.65)");
        const val = ptsA[ci][1];
        const vStr = val >= 10 ? val.toFixed(0) : val.toFixed(2);
        PF.draw(ctx, `Y${currentYear}:${vStr}`, x + w - PF.measure(`Y${currentYear}:${vStr}`, 1) - 5, y + 4, colorA, 1);
      }
    }
  }

  function drawChartsWindow(win) {
    if (!meta || !meta.series.length) return;
    const x = win.x + 8;
    let y = win.y + 24;
    const w = win.w - 16;
    const ch = 64;
    const s = meta.series;
    const aliveS = s.filter((p) => p.population > 0);
    const popMax = Math.max(10, ...s.map((p) => p.population));
    const dialMax = Math.max(0.5, ...aliveS.map((p) => p.dialect_divergence * 1.15));
    drawOscilloscopeChart(x, y, w, ch, "POPULATION", s.map((p) => [p.year, p.population]), null, "#55ffff", null, 0, popMax); y += ch + 6;
    drawOscilloscopeChart(x, y, w, ch, "BODY MASS (KG)", aliveS.map((p) => [p.year, p.mean_mass_kg]), null, "#44ee88", null, 15, 110); y += ch + 6;
    drawOscilloscopeChart(x, y, w, ch, "HOMEOTHERMY (0-1)", aliveS.map((p) => [p.year, p.mean_homeothermy]), null, "#ff6677", null, 0, 1); y += ch + 6;
    drawOscilloscopeChart(x, y, w, ch, "DIALECT DIVERGENCE", aliveS.map((p) => [p.year, p.dialect_divergence]), null, "#ffbf30", null, 0, dialMax);
  }

  function drawLegendWindow(win) {
    const x = win.x + 8;
    let y = win.y + 24;
    const row = (col, lbl) => {
      rect(x, y + 1, 8, 8, PAL.dark);
      rect(x + 1, y + 2, 6, 6, col);
      PF.draw(ctx, lbl, x + 13, y + 1, PAL.dark, 1);
      y += 12;
    };
    PF.draw(ctx, "MAP SPRITES:", x, y, PAL.titleOn, 1); y += 11;
    row("#ff5566", "WARM-BLOODED ORGANISM");
    row("#44ee88", "COLD-BLOODED ORGANISM");
    row("#ffdd44", "MESOTHERM ORGANISM");
    row("#d98218", "PHYSICAL ASSEMBLY");
    y += 4; PF.draw(ctx, "GRAPH EDGES:", x, y, PAL.titleOn, 1); y += 11;
    row("#44ee88", "TRUST / ATTACHMENT");
    row("#ff5566", "FEAR / AVOIDANCE");
    row("#55ffff", "LINEAGE / GENETIC");
    row("#ffbf30", "SHARED DIALECT / GLYPH");
  }

  function drawLabWindow(win) {
    const x = win.x + 6;
    const y = win.y + 22;
    const w = win.w - 12;
    const bodyH = win.h - 28;
    bevelSunken(x, y, w, bodyH, PAL.parchment);
    if (!labData) return;

    ctx.save();
    ctx.beginPath();
    ctx.rect(x + 2, y + 2, w - 4, bodyH - 4);
    ctx.clip();

    let cy = y + 8 - win.scroll;
    if (!labData.has_compare || !labData.compare) {
      PF.draw(ctx, "SINGLE ARCHIVE MODE", x + 8, cy, PAL.titleOn, 1); cy += 13;
      const lines = PF.wrap("Launch with --compare <file.sqlite> to unlock counterfactual diff charts and split-screen maps.", w - 18, 1);
      lines.forEach((l) => { PF.draw(ctx, l, x + 8, cy, PAL.dark, 1); cy += 11; });
      cy += 8;
      if (cy >= y + 2 && cy + 18 <= y + bodyH - 2) {
        drawBtn(x + 8, cy, 130, 18, "COPY REPRO CLI", false, () => {
          navigator.clipboard?.writeText(labData.repro_cmd_primary);
          showToast("COPIED REPRO CLI TO CLIPBOARD");
        });
      }
      win.maxScroll = 0;
      ctx.restore();
      return;
    }

    const cmp = labData.compare;
    PF.draw(ctx, "ABLATION DIFF (PRIMARY=CYAN, COMPARE=AMBER):", x + 8, cy, PAL.titleOn, 1); cy += 13;
    if (!cmp.ablation_diffs.length) {
      PF.draw(ctx, "Identical flags (seed / parameter comparison)", x + 8, cy, PAL.sh, 1); cy += 12;
    } else {
      for (const [flag, a, b] of cmp.ablation_diffs) {
        PF.draw(ctx, `${flag}: P=${a} vs C=${b}`, x + 8, cy, PAL.warn, 1); cy += 11;
      }
    }
    cy += 4;
    const labBtnsVis = cy >= y + 2 && cy + 16 <= y + bodyH - 2;
    drawBtn(x + 8, cy, 128, 16, "COPY PRIMARY CLI", false, labBtnsVis ? () => {
      navigator.clipboard?.writeText(cmp.repro_cmd_primary);
      showToast("COPIED PRIMARY CLI");
    } : null);
    drawBtn(x + 142, cy, 128, 16, "COPY COMPARE CLI", false, labBtnsVis ? () => {
      navigator.clipboard?.writeText(cmp.repro_cmd_compare);
      showToast("COPIED COMPARE CLI");
    } : null);
    cy += 22;

    const popP = cmp.series.map((p) => [p.year, p.primary_pop]);
    const popC = cmp.series.map((p) => [p.year, p.compare_pop]);
    const popMax = Math.max(10, ...popP.map((p) => p[1]), ...popC.map((p) => p[1]));
    drawOscilloscopeChart(x + 8, cy, w - 18, 66, "POPULATION (P vs C)", popP, popC, "#55ffff", "#ffbf30", 0, popMax); cy += 72;

    const optP = cmp.series.map((p) => [p.year, p.primary_options]);
    const optC = cmp.series.map((p) => [p.year, p.compare_options]);
    const optMax = Math.max(10, ...optP.map((p) => p[1]), ...optC.map((p) => p[1]));
    drawOscilloscopeChart(x + 8, cy, w - 18, 66, "ACTIVE OPTIONS (P vs C)", optP, optC, "#55ffff", "#ffbf30", 0, optMax); cy += 74;

    PF.draw(ctx, "YR   POP(P/C)   ASM(P/C)   DIAL(P/C)", x + 8, cy, PAL.titleOn, 1); cy += 12;
    for (const pt of cmp.series) {
      const row = `Y${String(pt.year).padStart(2,"0")}  ${String(pt.primary_pop).padStart(4)}/${String(pt.compare_pop).padEnd(4)}  ${String(pt.primary_assemblies).padStart(4)}/${String(pt.compare_assemblies).padEnd(4)}  ${pt.primary_dialect_div.toFixed(2)}/${pt.compare_dialect_div.toFixed(2)}`;
      PF.draw(ctx, row, x + 8, cy, PAL.dark, 1);
      cy += 11;
    }
    win.maxScroll = Math.max(0, (cy + win.scroll) - y + 12 - bodyH);
    ctx.restore();
  }

  // --- TOP MENU BAR & BOTTOM STATUS/TASKBAR ---
  function drawTopMenuBar() {
    bevelRaised(0, 0, W, 24, PAL.face);
    let x = 4;
    const modes = [
      ["map", "MAP"],
      ["agents", "AGENTS"],
      ["culture", "CULTURE"],
      ["lab", "LAB"],
    ];
    for (const [k, lbl] of modes) {
      const bw = PF.measure(lbl, 1) + 14;
      drawBtn(x, 3, bw, 18, lbl, mode === k, () => switchMode(k));
      x += bw + 3;
    }
    rect(x + 2, 4, 1, 16, PAL.sh);
    rect(x + 3, 4, 1, 16, PAL.hi);
    x += 8;

    const winBtns = [
      ["layers", "LAYERS"],
      ["time", "TIME"],
      ["inspect", "INSPECT"],
      ["chronicle", "CHRON"],
      ["charts", "CHARTS"],
      ["legend", "KEY"],
    ];
    for (const [id, lbl] of winBtns) {
      const w = getWin(id);
      const bw = PF.measure(lbl, 1) + 10;
      drawBtn(x, 3, bw, 18, lbl, w.open && !w.min, () => {
        if (!w.open) { w.open = true; w.min = false; bringToFront(w); }
        else if (w.min) { w.min = false; bringToFront(w); }
        else { w.min = true; }
        render();
      });
      x += bw + 2;
    }

    if (meta) {
      const tag = `UNOSIM 5.0 · ${meta.width}x${meta.height} · SEED ${meta.world_seed} · Y${String(currentYear).padStart(3,"0")}`;
      PF.draw(ctx, tag, W - PF.measure(tag, 1) - 8, 8, PAL.titleOn, 1);
    }
  }

  function drawBottomStatusBar() {
    const y = H - 22;
    bevelRaised(0, y, W, 22, PAL.face);
    const msg = performance.now() < toastUntil ? toastText : hoverStatus;
    const statusW = Math.min(W - 220, Math.max(260, W * 0.56));
    bevelSunken(4, y + 3, statusW, 16, PAL.face);
    PF.draw(ctx, msg.slice(0, Math.floor((statusW - 10) / 6)), 8, y + 7, performance.now() < toastUntil ? PAL.ok : PAL.dark, 1);

    // Quick-restore tabs for minimized windows
    let tx = statusW + 10;
    for (const w of windows) {
      if (w.open && w.min) {
        const bw = PF.measure(w.title, 1) + 12;
        if (tx + bw < W - 4) {
          drawBtn(tx, y + 3, bw, 16, w.title, false, () => { w.min = false; bringToFront(w); render(); });
          tx += bw + 3;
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

    // Draw open floating windows in z-order
    const topWin = windows.filter((w) => w.open).slice(-1)[0];
    for (const win of windows) {
      const isTop = win === topWin;
      if (win.id === "layers") drawWindowFrame(win, isTop, drawLayersWindow);
      else if (win.id === "time") drawWindowFrame(win, isTop, drawTimeWindow);
      else if (win.id === "inspect") drawWindowFrame(win, isTop, drawInspectorWindow);
      else if (win.id === "chronicle") drawWindowFrame(win, isTop, drawChronicleWindow);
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
    if (my < 24 || my >= H - 22) return null;
    for (let i = windows.length - 1; i >= 0; i--) {
      const w = windows[i];
      if (!w.open) continue;
      const wh = w.min ? 20 : w.h;
      if (mx >= w.x && mx <= w.x + w.w && my >= w.y && my <= w.y + wh) {
        return w;
      }
    }
    return null;
  }

  function hitButtonAt(mx, my) {
    // 1. Top menu bar & bottom statusbar always take precedence
    for (let i = hitboxes.length - 1; i >= 0; i--) {
      const h = hitboxes[i];
      if (h.layer === "chrome" && mx >= h.x && mx <= h.x + h.w && my >= h.y && my <= h.y + h.h) {
        return h;
      }
    }
    // 2. If pointer is inside a floating window, ONLY hit controls belonging to that topmost window (zero click-through!)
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
    // 3. Otherwise check backdrop controls
    for (let i = hitboxes.length - 1; i >= 0; i--) {
      const h = hitboxes[i];
      if (h.layer === "backdrop" && mx >= h.x && mx <= h.x + h.w && my >= h.y && my <= h.y + h.h) {
        return h;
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

    // 1. Check z-order-safe buttons (chrome -> topmost window -> backdrop toolbar)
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

    // 2. Check floating window hit (focus + titlebar drag)
    const win = hitWindowAt(mx, my);
    if (win) {
      clickedUiOnDown = true;
      bringToFront(win);
      if (my >= win.y && my <= win.y + 19) {
        dragWin = { win, dx: mx - win.x, dy: my - win.y };
      }
      render();
      return;
    }

    // 3. Backdrop drag (map / agents / lab)
    if (my > 24 && my < H - 22) {
      if (mode === "map") {
        dragBackdrop = { kind: "map", x: mx, y: my, cx: mapCam.x, cy: mapCam.y };
      } else if (mode === "agents" && my > 48) {
        dragBackdrop = { kind: "agents", x: mx, y: my, ox: netCam.ox, oy: netCam.oy };
      } else if (mode === "lab" && my > 48) {
        dragBackdrop = { kind: "lab", x: mx, y: my, ox: labCam.ox, oy: labCam.oy };
      }
    }
  });

  window.addEventListener("mousemove", (e) => {
    const mx = e.clientX, my = e.clientY;
    mouse.x = mx; mouse.y = my;

    if (dragWin) {
      dragWin.win.x = Math.max(0, Math.min(W - 60, mx - dragWin.dx));
      dragWin.win.y = Math.max(24, Math.min(H - 42, my - dragWin.dy));
      render();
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
    canvas.style.cursor = overBtn ? overBtn.cursor : (overWin && my <= overWin.y + 19 ? "move" : "default");

    if (!overWin && my > 24 && my < H - 22) {
      if (mode === "map" && meta) {
        const [wx, wy] = mapScreenToWorld(mx, my);
        const tx = Math.max(0, Math.min(meta.width - 1, Math.floor(wx)));
        const ty = Math.max(0, Math.min(meta.height - 1, Math.floor(wy)));
        hoverStatus = `Y${String(currentYear).padStart(3,"0")} · TILE (${tx}, ${ty}) · ZOOM ${mapCam.zoom.toFixed(1)}X${selectedPathLabel ? " · PATH: " + selectedPathLabel : ""}`;
        render();
      } else if (mode === "agents" && netData && my > 48) {
        let hit = null;
        for (const nd of netData.nodes) {
          const p = netPositions.get(nd.id);
          if (!p) continue;
          const sx = p.x * netCam.zoom + netCam.ox;
          const sy = p.y * netCam.zoom + netCam.oy;
          if (Math.hypot(sx - mx, sy - my) <= 9) { hit = nd; break; }
        }
        if (hit !== hoveredNetNode) {
          hoveredNetNode = hit;
          hoverStatus = hit ? `ORGANISM ${hit.label} · ${hit.detail} · CLICK TO INSPECT` : "HOVER ANY ORGANISM TO ISOLATE CONNECTIONS · CLICK TO INSPECT";
          render();
        } else if (hoveredNetNode) {
          render();
        }
      } else if (mode === "culture" && my >= 76 && my < H - 62) {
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
      } else if ((mode === "agents" && hoveredNetNode) || (mode === "culture" && hoveredCultNode)) {
        hoveredNetNode = null;
        hoveredCultNode = null;
        render();
      }
    } else if (hoveredNetNode || hoveredCultNode) {
      hoveredNetNode = null;
      hoveredCultNode = null;
      render();
    }
  });

  window.addEventListener("mouseup", (e) => {
    const mx = e.clientX, my = e.clientY;
    const wasBackdrop = dragBackdrop;
    const wasUi = clickedUiOnDown;
    dragWin = null;
    dragBackdrop = null;
    clickedUiOnDown = false;
    mouse.down = false;

    if (wasUi || dragMoved > 6) return;
    if (hitWindowAt(mx, my) || my <= 24 || my >= H - 22) return;

    if (mode === "map" && meta && wasBackdrop) {
      const [wx, wy] = mapScreenToWorld(mx, my);
      const hitR = Math.max(0.8, 9.0 / mapCam.zoom);
      if (overlay) {
        if (spriteLayers.agents) {
          let bestAg = null, bestD = hitR;
          for (const ag of overlay.agents || []) {
            const d = Math.hypot(ag.x - wx, ag.y - wy);
            if (d <= bestD) { bestD = d; bestAg = ag; }
          }
          if (bestAg) {
            inspectEntity(`/api/agent/${bestAg.id}?year=${currentYear}`);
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
        let bestC = null, bestCD = Math.max(hitR * 1.4, 3.0);
        for (const c of overlay.communities || []) {
          if (!commLayers[c.layer]) continue;
          const d = Math.hypot(c.centroid[0] - wx, c.centroid[1] - wy);
          if (d <= bestCD) { bestCD = d; bestC = c; }
        }
        if (bestC) {
          inspectEntity(`/api/community/${encodeURIComponent(bestC.id)}?year=${currentYear}`);
          return;
        }
      }
      const tx = Math.max(0, Math.min(meta.width - 1, Math.floor(wx)));
      const ty = Math.max(0, Math.min(meta.height - 1, Math.floor(wy)));
      inspectEntity(`/api/tile?year=${currentYear}&x=${tx}&y=${ty}`);
    } else if (mode === "agents" && my > 48 && hoveredNetNode && hoveredNetNode.entity_url) {
      inspectEntity(hoveredNetNode.entity_url);
    } else if (mode === "culture" && my >= 76 && my < H - 62 && hoveredCultNode && hoveredCultNode.entity_url) {
      inspectEntity(hoveredCultNode.entity_url);
    }
  });

  canvas.addEventListener("wheel", (e) => {
    e.preventDefault();
    const mx = e.clientX, my = e.clientY;
    const win = hitWindowAt(mx, my);
    if (win && !win.min) {
      win.scroll = Math.max(0, Math.min(win.maxScroll, win.scroll + Math.sign(e.deltaY) * 28));
      render();
      return;
    }
    if (mode === "map") {
      const f = e.deltaY < 0 ? 1.18 : 0.85;
      mapCam.zoom = Math.max(0.4, Math.min(24.0, mapCam.zoom * f));
      render();
    } else if (mode === "agents") {
      const f = e.deltaY < 0 ? 1.14 : 0.88;
      netCam.zoom = Math.max(0.4, Math.min(4.0, netCam.zoom * f));
      render();
    } else if (mode === "culture") {
      cultScrollY += Math.sign(e.deltaY) * 32;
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
    for (const w of windows) {
      w.w = Math.min(w.w, Math.max(160, W - 20));
      w.h = Math.min(w.h, Math.max(86, H - 64));
      w.x = Math.max(0, Math.min(Math.max(0, W - w.w), w.x));
      w.y = Math.max(24, Math.min(Math.max(24, H - 44), w.y));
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
      computeAgentLayout();
    }
    render();
  }
  window.addEventListener("resize", resize);

  // --- BOOT ---
  async function boot() {
    resize();
    try {
      const [mRes, cRes, lRes] = await Promise.all([
        fetch("/api/meta"),
        fetch("/api/chronicle"),
        fetch("/api/lab"),
      ]);
      if (!mRes.ok) throw new Error(`HTTP ${mRes.status}`);
      meta = await mRes.json();
      chronicle = cRes.ok ? await cRes.json() : [];
      labData = lRes.ok ? await lRes.json() : null;
      currentYear = meta.years.length ? meta.years[meta.years.length - 1] : 0;
      fitMapCamera();
      didInitialFit = true;
      await loadYearData(currentYear);
      render();
    } catch (_err) {
      hoverStatus = "FAILED TO LOAD ARCHIVE METADATA · VERIFY LOCAL UNOSIM SERVER";
      render();
    }
  }
  boot();
})();
