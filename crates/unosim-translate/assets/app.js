// Minimal zero-dependency browser interaction helper for unosim-translate.
// All HTML pages & inspector partials are server-rendered by Rust (axum + maud).
(function () {
  "use strict";

  const PAGE = document.body.dataset;
  const MODE = PAGE.mode || "narrative";
  let currentYear = parseInt(PAGE.year || "0", 10);
  const YEARS = (PAGE.years || "0").split(",").map((s) => parseInt(s, 10)).filter((n) => !Number.isNaN(n));
  let playTimer = null;

  // --- Global Time Scrubber Controls ---
  const slider = document.getElementById("year-slider");
  const yearLabel = document.getElementById("year-label");
  function setYear(yr, reloadNonMap) {
    if (!YEARS.includes(yr)) return;
    currentYear = yr;
    if (slider) slider.value = String(YEARS.indexOf(yr));
    if (yearLabel) yearLabel.textContent = "Y" + String(yr).padStart(3, "0");
    const u = new URL(window.location.href);
    u.searchParams.set("year", String(yr));
    window.history.replaceState({}, "", u.toString());
    if (window.__unosimOnYearChange) {
      window.__unosimOnYearChange(yr);
    } else if (reloadNonMap) {
      window.location.href = u.toString();
    }
  }
  if (slider) {
    slider.addEventListener("input", () => {
      const idx = parseInt(slider.value, 10);
      setYear(YEARS[idx] ?? currentYear, false);
    });
    slider.addEventListener("change", () => {
      const idx = parseInt(slider.value, 10);
      if (!window.__unosimOnYearChange) setYear(YEARS[idx] ?? currentYear, true);
    });
  }
  const btnFirst = document.getElementById("btn-first");
  const btnPrev = document.getElementById("btn-prev");
  const btnNext = document.getElementById("btn-next");
  const btnPlay = document.getElementById("btn-play");
  if (btnFirst) btnFirst.onclick = () => setYear(YEARS[0], true);
  if (btnPrev) btnPrev.onclick = () => {
    const i = Math.max(0, YEARS.indexOf(currentYear) - 1);
    setYear(YEARS[i], true);
  };
  if (btnNext) btnNext.onclick = () => {
    const i = Math.min(YEARS.length - 1, YEARS.indexOf(currentYear) + 1);
    setYear(YEARS[i], true);
  };
  if (btnPlay) btnPlay.onclick = () => {
    if (playTimer) {
      clearInterval(playTimer);
      playTimer = null;
      btnPlay.textContent = "Play";
      return;
    }
    btnPlay.textContent = "Pause";
    playTimer = setInterval(() => {
      const idx = YEARS.indexOf(currentYear);
      const next = YEARS[(idx + 1) % YEARS.length];
      setYear(next, true);
    }, 950);
  };

  // --- Shared Binary RGBA Raster Fetcher ---
  async function fetchRasterCanvas(year, layer, run) {
    const resp = await fetch(`/api/year/${year}/raster/${layer}?run=${run || "primary"}`);
    if (!resp.ok) return null;
    const w = parseInt(resp.headers.get("X-Raster-Width") || "64", 10);
    const h = parseInt(resp.headers.get("X-Raster-Height") || "64", 10);
    const scale = parseInt(resp.headers.get("X-Raster-Scale") || "1", 10);
    const buf = await resp.arrayBuffer();
    const off = document.createElement("canvas");
    off.width = w;
    off.height = h;
    const ctx = off.getContext("2d");
    const img = ctx.createImageData(w, h);
    img.data.set(new Uint8ClampedArray(buf));
    ctx.putImageData(img, 0, 0);
    return { canvas: off, width: w, height: h, scale };
  }

  // --- MAP TAB ---
  const mapCanvas = document.getElementById("map-canvas");
  if (mapCanvas) {
    const ctx = mapCanvas.getContext("2d");
    const hud = document.getElementById("map-hud");
    const drawer = document.getElementById("inspector-drawer");
    let worldW = parseInt(PAGE.worldW || "256", 10);
    let worldH = parseInt(PAGE.worldH || "256", 10);
    let cam = { x: worldW / 2, y: worldH / 2, zoom: 1.0 };
    let dragging = false;
    let dragStart = { x: 0, y: 0, cx: 0, cy: 0 };
    let movedDist = 0;

    let baseLayer = "terrain";
    let rasterCache = new Map();
    let overlay = null;
    let selectedPath = null; // [[year, x, y], ...]
    let selectedLabel = "";

    const heatBoxes = Array.from(document.querySelectorAll('input[data-heatmap]'));
    const commBoxes = Array.from(document.querySelectorAll('input[data-comm]'));
    const markerBoxes = Array.from(document.querySelectorAll('input[data-marker]'));
    const baseRadios = Array.from(document.querySelectorAll('input[name="geo-base"]'));

    function fitCamera() {
      const rect = mapCanvas.getBoundingClientRect();
      mapCanvas.width = Math.max(300, Math.floor(rect.width));
      mapCanvas.height = Math.max(300, Math.floor(rect.height));
      cam.zoom = Math.min(mapCanvas.width / worldW, mapCanvas.height / worldH) * 0.94;
      cam.x = worldW / 2;
      cam.y = worldH / 2;
    }

    function worldToScreen(wx, wy) {
      return [
        (wx - cam.x) * cam.zoom + mapCanvas.width / 2,
        (wy - cam.y) * cam.zoom + mapCanvas.height / 2,
      ];
    }
    function screenToWorld(sx, sy) {
      return [
        (sx - mapCanvas.width / 2) / cam.zoom + cam.x,
        (sy - mapCanvas.height / 2) / cam.zoom + cam.y,
      ];
    }

    async function ensureRaster(yr, layer) {
      const k = `${yr}:${layer}`;
      if (rasterCache.has(k)) return rasterCache.get(k);
      const r = await fetchRasterCanvas(yr, layer, "primary");
      if (r) {
        if (rasterCache.size > 18) rasterCache.clear();
        rasterCache.set(k, r);
      }
      return r;
    }

    async function loadYearData(yr) {
      const reqYear = yr;
      const baseP = ensureRaster(yr, baseLayer);
      const heatPs = heatBoxes.filter((b) => b.checked).map((b) => ensureRaster(yr, b.dataset.heatmap));
      const ovP = fetch(`/api/year/${yr}/overlay?run=primary`).then((r) => (r.ok ? r.json() : null));
      await Promise.all([baseP, ...heatPs]);
      const nextOv = await ovP;
      if (reqYear !== currentYear) return;
      overlay = nextOv;
      renderMap();
    }

    const LAYER_STYLE = {
      social:  { fill: "rgba(56, 189, 248, 0.16)", stroke: "rgba(56, 189, 248, 0.85)", dash: [] },
      dialect: { fill: "rgba(245, 158, 11, 0.15)", stroke: "rgba(245, 158, 11, 0.85)", dash: [6, 4] },
      spatial: { fill: "rgba(167, 139, 250, 0.14)", stroke: "rgba(167, 139, 250, 0.80)", dash: [2, 3] },
    };

    function renderMap() {
      ctx.fillStyle = "#090c10";
      ctx.fillRect(0, 0, mapCanvas.width, mapCanvas.height);
      const [x0, y0] = worldToScreen(0, 0);
      const drawW = worldW * cam.zoom;
      const drawH = worldH * cam.zoom;
      ctx.imageSmoothingEnabled = cam.zoom < 2.2;

      const baseR = rasterCache.get(`${currentYear}:${baseLayer}`);
      if (baseR) ctx.drawImage(baseR.canvas, x0, y0, drawW, drawH);

      for (const b of heatBoxes) {
        if (!b.checked) continue;
        const r = rasterCache.get(`${currentYear}:${b.dataset.heatmap}`);
        if (r) ctx.drawImage(r.canvas, x0, y0, drawW, drawH);
      }

      if (overlay) {
        const enabledComms = new Set(commBoxes.filter((b) => b.checked).map((b) => b.dataset.comm));
        for (const c of overlay.communities || []) {
          if (!enabledComms.has(c.layer) || !c.hull || c.hull.length < 3) continue;
          const st = LAYER_STYLE[c.layer] || LAYER_STYLE.social;
          ctx.save();
          ctx.beginPath();
          c.hull.forEach(([hx, hy], idx) => {
            const [sx, sy] = worldToScreen(hx, hy);
            if (idx === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
          });
          ctx.closePath();
          ctx.fillStyle = st.fill;
          ctx.fill();
          ctx.strokeStyle = st.stroke;
          ctx.lineWidth = 1.6;
          ctx.setLineDash(st.dash);
          ctx.stroke();
          ctx.setLineDash([]);
          const [cx, cy] = worldToScreen(c.centroid[0], c.centroid[1]);
          const yOff = c.layer === "dialect" ? 10 : c.layer === "spatial" ? 22 : -4;
          ctx.fillStyle = st.stroke;
          ctx.font = "11px ui-monospace, monospace";
          ctx.fillText(`${c.id} (${c.member_count})`, cx + 4, cy + yOff);
          ctx.restore();
        }

        const showAsm = markerBoxes.find((b) => b.dataset.marker === "assemblies")?.checked;
        if (showAsm) {
          ctx.fillStyle = "#f59e0b";
          ctx.strokeStyle = "#090c10";
          ctx.lineWidth = 1;
          for (const a of overlay.assemblies || []) {
            const [sx, sy] = worldToScreen(a.x, a.y);
            const r = Math.min(7, 2.5 + a.nodes * 0.45);
            ctx.fillRect(sx - r, sy - r, r * 2, r * 2);
            ctx.strokeRect(sx - r, sy - r, r * 2, r * 2);
          }
        }

        const showAgents = markerBoxes.find((b) => b.dataset.marker === "agents")?.checked;
        if (showAgents) {
          for (const ag of overlay.agents || []) {
            const [sx, sy] = worldToScreen(ag.x, ag.y);
            ctx.beginPath();
            ctx.arc(sx, sy, Math.max(2.5, Math.min(5.5, 2.0 + cam.zoom * 0.4)), 0, Math.PI * 2);
            ctx.fillStyle = ag.endo >= 0.5 ? "#fb7185" : "#34d399";
            ctx.fill();
            ctx.strokeStyle = "#090c10";
            ctx.lineWidth = 1;
            ctx.stroke();
          }
        }
      }

      // Draw selected community or organism cross-year path polyline
      if (selectedPath && selectedPath.length >= 2) {
        ctx.save();
        ctx.beginPath();
        selectedPath.forEach((pt, idx) => {
          const [sx, sy] = worldToScreen(pt[1], pt[2]);
          if (idx === 0) ctx.moveTo(sx, sy); else ctx.lineTo(sx, sy);
        });
        ctx.strokeStyle = "#fef08a";
        ctx.lineWidth = 2.4;
        ctx.stroke();
        selectedPath.forEach((pt) => {
          const [sx, sy] = worldToScreen(pt[1], pt[2]);
          ctx.beginPath();
          ctx.arc(sx, sy, 3.2, 0, Math.PI * 2);
          ctx.fillStyle = "#fef08a";
          ctx.fill();
        });
        ctx.restore();
      }
    }

    async function loadInspectorPartial(url) {
      if (!drawer) return;
      drawer.textContent = "Loading…";
      const r = await fetch(url);
      if (!r.ok) {
        drawer.innerHTML = "";
        const card = document.createElement("div");
        card.className = "card";
        const p = document.createElement("p");
        p.style.color = "#f59e0b";
        p.textContent = `No record found (${r.status}) for this selection.`;
        card.appendChild(p);
        drawer.appendChild(card);
        selectedPath = null;
        renderMap();
        return;
      }
      drawer.innerHTML = await r.text();
      const pathEl = drawer.querySelector("[data-path-json]");
      if (pathEl) {
        try {
          selectedPath = JSON.parse(pathEl.dataset.pathJson);
          selectedLabel = pathEl.dataset.pathLabel || "";
        } catch (_) { selectedPath = null; }
      } else {
        selectedPath = null;
      }
      renderMap();
    }

    // Delegate inspector internal links (clicking an agent/community/assembly inside drawer)
    if (drawer) {
      drawer.addEventListener("click", (ev) => {
        const link = ev.target.closest("a[data-partial]");
        if (link) {
          ev.preventDefault();
          loadInspectorPartial(link.getAttribute("href"));
        }
      });
    }

    mapCanvas.addEventListener("mousedown", (e) => {
      dragging = true;
      movedDist = 0;
      dragStart = { x: e.clientX, y: e.clientY, cx: cam.x, cy: cam.y };
    });
    window.addEventListener("mouseup", () => { dragging = false; });
    mapCanvas.addEventListener("mousemove", (e) => {
      const rect = mapCanvas.getBoundingClientRect();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      if (dragging) {
        const dx = e.clientX - dragStart.x;
        const dy = e.clientY - dragStart.y;
        movedDist += Math.abs(dx) + Math.abs(dy);
        cam.x = dragStart.cx - dx / cam.zoom;
        cam.y = dragStart.cy - dy / cam.zoom;
        renderMap();
      }
      const [wx, wy] = screenToWorld(sx, sy);
      if (hud) {
        const tx = Math.max(0, Math.min(worldW - 1, Math.floor(wx)));
        const ty = Math.max(0, Math.min(worldH - 1, Math.floor(wy)));
        hud.textContent = `Y${String(currentYear).padStart(3, "0")} · tile (${tx}, ${ty}) · zoom ${cam.zoom.toFixed(2)}×${selectedLabel ? " · path: " + selectedLabel : ""}`;
      }
    });
    mapCanvas.addEventListener("wheel", (e) => {
      e.preventDefault();
      const factor = e.deltaY < 0 ? 1.18 : 0.85;
      cam.zoom = Math.max(0.25, Math.min(24.0, cam.zoom * factor));
      renderMap();
    }, { passive: false });
    mapCanvas.addEventListener("click", (e) => {
      if (movedDist > 8) return;
      const rect = mapCanvas.getBoundingClientRect();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const [wx, wy] = screenToWorld(sx, sy);
      const hitRadius = Math.max(3.5, 9.0 / cam.zoom);

      if (overlay) {
        const showAgents = markerBoxes.find((b) => b.dataset.marker === "agents")?.checked;
        if (showAgents) {
          for (const ag of overlay.agents || []) {
            if (Math.hypot(ag.x - wx, ag.y - wy) <= hitRadius) {
              loadInspectorPartial(`/partial/agent/${ag.id}?year=${currentYear}&mode=${MODE}`);
              return;
            }
          }
        }
        const showAsm = markerBoxes.find((b) => b.dataset.marker === "assemblies")?.checked;
        if (showAsm) {
          for (const a of overlay.assemblies || []) {
            if (Math.hypot(a.x - wx, a.y - wy) <= hitRadius) {
              loadInspectorPartial(`/partial/assembly/${a.id}?year=${currentYear}&mode=${MODE}`);
              return;
            }
          }
        }
        const enabledComms = new Set(commBoxes.filter((b) => b.checked).map((b) => b.dataset.comm));
        for (const c of overlay.communities || []) {
          if (enabledComms.has(c.layer) && Math.hypot(c.centroid[0] - wx, c.centroid[1] - wy) <= Math.max(hitRadius * 1.4, 5.0)) {
            loadInspectorPartial(`/partial/community/${encodeURIComponent(c.id)}?year=${currentYear}&mode=${MODE}`);
            return;
          }
        }
      }
      const tx = Math.max(0, Math.min(worldW - 1, Math.floor(wx)));
      const ty = Math.max(0, Math.min(worldH - 1, Math.floor(wy)));
      loadInspectorPartial(`/partial/tile?year=${currentYear}&x=${tx}&y=${ty}&mode=${MODE}`);
    });

    baseRadios.forEach((r) => r.addEventListener("change", () => {
      if (r.checked) { baseLayer = r.value; loadYearData(currentYear); }
    }));
    heatBoxes.forEach((b) => b.addEventListener("change", () => loadYearData(currentYear)));
    commBoxes.forEach((b) => b.addEventListener("change", () => renderMap()));
    markerBoxes.forEach((b) => b.addEventListener("change", () => renderMap()));

    const zIn = document.getElementById("btn-zoom-in");
    const zOut = document.getElementById("btn-zoom-out");
    const zReset = document.getElementById("btn-zoom-reset");
    if (zIn) zIn.onclick = () => { cam.zoom = Math.min(24.0, cam.zoom * 1.3); renderMap(); };
    if (zOut) zOut.onclick = () => { cam.zoom = Math.max(0.25, cam.zoom * 0.75); renderMap(); };
    if (zReset) zReset.onclick = () => { fitCamera(); renderMap(); };

    window.addEventListener("resize", () => { fitCamera(); renderMap(); });
    window.__unosimOnYearChange = (yr) => { loadYearData(yr); };

    fitCamera();
    const params = new URLSearchParams(window.location.search);
    const fx = params.get("focus_x");
    const fy = params.get("focus_y");
    const inspectComm = params.get("inspect_community");
    if (fx !== null && fy !== null) {
      const fxNum = Number(fx);
      const fyNum = Number(fy);
      if (Number.isFinite(fxNum) && Number.isFinite(fyNum)) {
        cam.x = Math.max(0, Math.min(worldW - 1, fxNum));
        cam.y = Math.max(0, Math.min(worldH - 1, fyNum));
        cam.zoom = Math.max(cam.zoom, 3.0);
        loadInspectorPartial(`/partial/tile?year=${currentYear}&x=${Math.floor(cam.x)}&y=${Math.floor(cam.y)}&mode=${MODE}`);
      }
    } else if (inspectComm) {
      loadInspectorPartial(`/partial/community/${encodeURIComponent(inspectComm)}?year=${currentYear}&mode=${MODE}`);
    }
    loadYearData(currentYear);
  }

  // --- FORCE-DIRECTED GRAPH CANVAS (Network & Culture tabs) ---
  const graphCanvas = document.getElementById("network-canvas") || document.getElementById("culture-canvas");
  if (graphCanvas) {
    const endpoint = graphCanvas.dataset.endpoint;
    const ctx = graphCanvas.getContext("2d");
    const drawer = document.getElementById("graph-inspector");
    const edgeChecks = Array.from(document.querySelectorAll("input[data-edge-kind]"));
    let nodes = [];
    let edges = [];
    let hovered = null;
    let dragged = null;

    const NODE_COLORS = {
      community: "#38bdf8",
      symbol: "#f59e0b",
      habit: "#34d399",
      "asexual-fission": "#a78bfa",
      hermaphroditic: "#34d399",
      "multi-mating-type": "#f59e0b",
      "binary-sexual": "#fb7185",
    };
    const EDGE_COLORS = {
      tom_positive: "rgba(52, 211, 153, 0.55)",
      tom_fear: "rgba(248, 113, 113, 0.70)",
      lineage: "rgba(56, 189, 248, 0.80)",
      genetic_similarity: "rgba(167, 139, 250, 0.45)",
      co_parent: "rgba(251, 191, 36, 0.80)",
      dialect: "rgba(148, 163, 184, 0.30)",
      uses_symbol: "rgba(245, 158, 11, 0.45)",
      practices_habit: "rgba(52, 211, 153, 0.45)",
    };

    function resizeGraph() {
      const r = graphCanvas.getBoundingClientRect();
      graphCanvas.width = Math.max(320, Math.floor(r.width));
      graphCanvas.height = Math.max(320, Math.floor(r.height));
    }

    function initLayout(data) {
      const w = graphCanvas.width;
      const h = graphCanvas.height;
      const n = data.nodes.length;
      nodes = data.nodes.map((nd, i) => {
        const ang = (i / Math.max(1, n)) * Math.PI * 2;
        const rad = Math.min(w, h) * 0.32 * (0.5 + 0.5 * ((i % 7) / 6));
        return { ...nd, x: w / 2 + Math.cos(ang) * rad, y: h / 2 + Math.sin(ang) * rad, vx: 0, vy: 0 };
      });
      const byId = new Map(nodes.map((nd) => [nd.id, nd]));
      edges = data.edges
        .map((e) => ({ ...e, s: byId.get(e.source), t: byId.get(e.target) }))
        .filter((e) => e.s && e.t);
      // Run 90 deterministic spring-layout steps
      for (let step = 0; step < 90; step++) {
        for (let i = 0; i < nodes.length; i++) {
          const a = nodes[i];
          a.vx += (w / 2 - a.x) * 0.004;
          a.vy += (h / 2 - a.y) * 0.004;
          for (let j = i + 1; j < Math.min(nodes.length, i + 64); j++) {
            const b = nodes[j];
            let dx = a.x - b.x;
            let dy = a.y - b.y;
            let d2 = dx * dx + dy * dy + 25;
            let f = 650 / d2;
            a.vx += dx * f * 0.05;
            a.vy += dy * f * 0.05;
            b.vx -= dx * f * 0.05;
            b.vy -= dy * f * 0.05;
          }
        }
        for (const e of edges) {
          const dx = e.t.x - e.s.x;
          const dy = e.t.y - e.s.y;
          const dist = Math.hypot(dx, dy) || 1;
          const pull = (dist - 58) * 0.015;
          e.s.vx += (dx / dist) * pull;
          e.s.vy += (dy / dist) * pull;
          e.t.vx -= (dx / dist) * pull;
          e.t.vy -= (dy / dist) * pull;
        }
        for (const nd of nodes) {
          nd.vx *= 0.82;
          nd.vy *= 0.82;
          nd.x = Math.max(24, Math.min(w - 24, nd.x + nd.vx));
          nd.y = Math.max(24, Math.min(h - 24, nd.y + nd.vy));
        }
      }
      drawGraph();
    }

    function drawGraph() {
      ctx.fillStyle = "#0a0d12";
      ctx.fillRect(0, 0, graphCanvas.width, graphCanvas.height);
      const allowed = new Set(edgeChecks.filter((c) => c.checked).map((c) => c.dataset.edgeKind));
      for (const e of edges) {
        if (edgeChecks.length > 0 && !allowed.has(e.kind)) continue;
        ctx.beginPath();
        ctx.moveTo(e.s.x, e.s.y);
        ctx.lineTo(e.t.x, e.t.y);
        ctx.strokeStyle = EDGE_COLORS[e.kind] || "rgba(148,163,184,0.35)";
        ctx.lineWidth = Math.min(3, 0.8 + e.weight * 0.6);
        ctx.stroke();
      }
      for (const nd of nodes) {
        ctx.beginPath();
        ctx.arc(nd.x, nd.y, nd.size + (hovered === nd ? 2 : 0), 0, Math.PI * 2);
        ctx.fillStyle = NODE_COLORS[nd.kind] || "#38bdf8";
        ctx.fill();
        ctx.strokeStyle = hovered === nd ? "#fef08a" : "#0a0d12";
        ctx.lineWidth = hovered === nd ? 2 : 1;
        ctx.stroke();
        if (nodes.length <= 80 || hovered === nd || nd.kind === "community") {
          ctx.fillStyle = "#e2e8f0";
          ctx.font = "11px ui-monospace, monospace";
          ctx.fillText(nd.label.slice(0, 26), nd.x + nd.size + 4, nd.y + 4);
        }
      }
    }

    function findNode(mx, my) {
      for (let i = nodes.length - 1; i >= 0; i--) {
        const nd = nodes[i];
        if (Math.hypot(nd.x - mx, nd.y - my) <= nd.size + 5) return nd;
      }
      return null;
    }

    graphCanvas.addEventListener("mousemove", (e) => {
      const r = graphCanvas.getBoundingClientRect();
      const mx = e.clientX - r.left;
      const my = e.clientY - r.top;
      if (dragged) {
        dragged.x = mx;
        dragged.y = my;
        drawGraph();
        return;
      }
      const h = findNode(mx, my);
      if (h !== hovered) { hovered = h; drawGraph(); }
    });
    graphCanvas.addEventListener("mousedown", (e) => {
      const r = graphCanvas.getBoundingClientRect();
      dragged = findNode(e.clientX - r.left, e.clientY - r.top);
    });
    window.addEventListener("mouseup", () => { dragged = null; });
    graphCanvas.addEventListener("click", async (e) => {
      const r = graphCanvas.getBoundingClientRect();
      const nd = findNode(e.clientX - r.left, e.clientY - r.top);
      if (!nd || !drawer) return;
      if (nd.entity_url) {
        const res = await fetch(`${nd.entity_url}&mode=${MODE}`);
        if (res.ok) {
          drawer.innerHTML = await res.text();
        } else {
          drawer.textContent = `Could not load inspector (${res.status}).`;
        }
      } else {
        drawer.innerHTML = "";
        const card = document.createElement("div");
        card.className = "card";
        const h3 = document.createElement("h3");
        h3.textContent = nd.label || "";
        const p = document.createElement("p");
        p.textContent = nd.detail || "";
        card.appendChild(h3);
        card.appendChild(p);
        drawer.appendChild(card);
      }
    });
    edgeChecks.forEach((c) => c.addEventListener("change", drawGraph));

    resizeGraph();
    fetch(endpoint).then((r) => r.json()).then(initLayout);
  }

  // --- LAB SYNCED DUAL-MAP CANVASES ---
  const labA = document.getElementById("lab-map-primary");
  const labB = document.getElementById("lab-map-compare");
  if (labA && labB) {
    const layerSel = document.getElementById("lab-layer-select");
    let cam = { ox: 0, oy: 0, zoom: 1.0 };
    let rA = null, rB = null;
    let drag = null;

    function fit(c) {
      const r = c.getBoundingClientRect();
      c.width = Math.max(240, Math.floor(r.width));
      c.height = Math.max(240, Math.floor(r.height));
    }
    function drawOne(canvas, raster, label) {
      const ctx = canvas.getContext("2d");
      ctx.fillStyle = "#090c10";
      ctx.fillRect(0, 0, canvas.width, canvas.height);
      if (!raster) {
        ctx.fillStyle = "#94a3b8";
        ctx.font = "13px ui-monospace, monospace";
        ctx.textAlign = "center";
        ctx.fillText(`Year Y${String(currentYear).padStart(3, "0")} not present in ${label} archive`, canvas.width / 2, canvas.height / 2);
        ctx.textAlign = "left";
        return;
      }
      const baseScale = Math.min(canvas.width / raster.width, canvas.height / raster.height) * 0.94 * cam.zoom;
      const dw = raster.width * baseScale;
      const dh = raster.height * baseScale;
      const dx = (canvas.width - dw) / 2 + cam.ox;
      const dy = (canvas.height - dh) / 2 + cam.oy;
      ctx.drawImage(raster.canvas, dx, dy, dw, dh);
    }
    function drawBoth() { drawOne(labA, rA, "Primary"); drawOne(labB, rB, "Compare"); }
    async function loadBoth() {
      const layer = layerSel ? layerSel.value : "terrain";
      [rA, rB] = await Promise.all([
        fetchRasterCanvas(currentYear, layer, "primary"),
        fetchRasterCanvas(currentYear, layer, "compare"),
      ]);
      drawBoth();
    }
    for (const c of [labA, labB]) {
      fit(c);
      c.addEventListener("mousedown", (e) => { drag = { x: e.clientX, y: e.clientY, ox: cam.ox, oy: cam.oy }; });
      c.addEventListener("mousemove", (e) => {
        if (!drag) return;
        cam.ox = drag.ox + (e.clientX - drag.x);
        cam.oy = drag.oy + (e.clientY - drag.y);
        drawBoth();
      });
      c.addEventListener("wheel", (e) => {
        e.preventDefault();
        cam.zoom = Math.max(0.4, Math.min(12.0, cam.zoom * (e.deltaY < 0 ? 1.15 : 0.87)));
        drawBoth();
      }, { passive: false });
    }
    window.addEventListener("mouseup", () => { drag = null; });
    if (layerSel) layerSel.addEventListener("change", loadBoth);
    loadBoth();
  }

  // --- CULTURE SEARCHABLE TABLES ---
  const cultureSearch = document.getElementById("culture-search");
  if (cultureSearch) {
    const tables = Array.from(document.querySelectorAll("table[data-culture-filter='true']"));
    cultureSearch.addEventListener("input", () => {
      const q = cultureSearch.value.trim().toLowerCase();
      for (const tbl of tables) {
        const rows = tbl.querySelectorAll("tbody tr");
        for (const tr of rows) {
          const hit = !q || (tr.textContent || "").toLowerCase().includes(q);
          tr.style.display = hit ? "" : "none";
        }
      }
    });
  }
})();
