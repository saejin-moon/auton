// Crisp 5x7 pixel bitmap font (printable ASCII 32..126) for authentic 1990s sim-game canvas UI.
// Zero external fonts, zero browser anti-aliasing blur, pixel-exact across Linux/Wayland/all browsers.
(function () {
  "use strict";

  // Each character is 7 rows of 5-bit patterns (MSB = left pixel, bit 0 = right pixel).
  const G = {
    " ": [0,0,0,0,0,0,0],
    "!": [4,4,4,4,4,0,4],
    "\"":[10,10,0,0,0,0,0],
    "#": [10,31,10,10,31,10,0],
    "$": [4,15,20,14,5,30,4],
    "%": [25,25,2,4,8,19,19],
    "&": [12,18,20,8,21,18,13],
    "'": [4,4,8,0,0,0,0],
    "(": [2,4,8,8,8,4,2],
    ")": [8,4,2,2,2,4,8],
    "*": [0,4,21,14,21,4,0],
    "+": [0,4,4,31,4,4,0],
    ",": [0,0,0,0,4,4,8],
    "-": [0,0,0,31,0,0,0],
    ".": [0,0,0,0,0,12,12],
    "/": [1,2,2,4,8,8,16],
    "0": [14,17,19,21,25,17,14],
    "1": [4,12,4,4,4,4,14],
    "2": [14,17,1,6,8,16,31],
    "3": [30,1,1,14,1,1,30],
    "4": [2,6,10,18,31,2,2],
    "5": [31,16,30,1,1,17,14],
    "6": [6,8,16,30,17,17,14],
    "7": [31,1,2,4,8,8,8],
    "8": [14,17,17,14,17,17,14],
    "9": [14,17,17,15,1,2,12],
    ":": [0,12,12,0,12,12,0],
    ";": [0,12,12,0,12,4,8],
    "<": [2,4,8,16,8,4,2],
    "=": [0,0,31,0,31,0,0],
    ">": [8,4,2,1,2,4,8],
    "?": [14,17,1,2,4,0,4],
    "@": [14,17,23,21,23,16,14],
    "A": [14,17,17,31,17,17,17],
    "B": [30,17,17,30,17,17,30],
    "C": [14,17,16,16,16,17,14],
    "D": [28,18,17,17,17,18,28],
    "E": [31,16,16,30,16,16,31],
    "F": [31,16,16,30,16,16,16],
    "G": [14,17,16,23,17,17,15],
    "H": [17,17,17,31,17,17,17],
    "I": [14,4,4,4,4,4,14],
    "J": [7,2,2,2,2,18,12],
    "K": [17,18,20,24,20,18,17],
    "L": [16,16,16,16,16,16,31],
    "M": [17,27,21,21,17,17,17],
    "N": [17,25,21,19,17,17,17],
    "O": [14,17,17,17,17,17,14],
    "P": [30,17,17,30,16,16,16],
    "Q": [14,17,17,17,21,18,13],
    "R": [30,17,17,30,20,18,17],
    "S": [15,16,16,14,1,1,30],
    "T": [31,4,4,4,4,4,4],
    "U": [17,17,17,17,17,17,14],
    "V": [17,17,17,17,17,10,4],
    "W": [17,17,17,21,21,27,17],
    "X": [17,17,10,4,10,17,17],
    "Y": [17,17,10,4,4,4,4],
    "Z": [31,1,2,4,8,16,31],
    "[": [14,8,8,8,8,8,14],
    "\\":[16,8,8,4,2,2,1],
    "]": [14,2,2,2,2,2,14],
    "^": [4,10,17,0,0,0,0],
    "_": [0,0,0,0,0,0,31],
    "`": [8,4,2,0,0,0,0],
    "a": [0,0,14,1,15,17,15],
    "b": [16,16,30,17,17,17,30],
    "c": [0,0,14,17,16,17,14],
    "d": [1,1,15,17,17,17,15],
    "e": [0,0,14,17,31,16,14],
    "f": [6,8,28,8,8,8,8],
    "g": [0,15,17,17,15,1,14],
    "h": [16,16,30,17,17,17,17],
    "i": [4,0,12,4,4,4,14],
    "j": [2,0,6,2,2,18,12],
    "k": [16,16,18,20,24,20,18],
    "l": [12,4,4,4,4,4,14],
    "m": [0,0,26,21,21,21,17],
    "n": [0,0,30,17,17,17,17],
    "o": [0,0,14,17,17,17,14],
    "p": [0,0,30,17,17,30,16],
    "q": [0,0,15,17,17,15,1],
    "r": [0,0,22,24,16,16,16],
    "s": [0,0,15,16,14,1,30],
    "t": [8,8,28,8,8,9,6],
    "u": [0,0,17,17,17,19,13],
    "v": [0,0,17,17,17,10,4],
    "w": [0,0,17,21,21,21,10],
    "x": [0,0,17,10,4,10,17],
    "y": [0,0,17,17,15,1,14],
    "z": [0,0,31,2,4,8,31],
    "{": [2,4,4,8,4,4,2],
    "|": [4,4,4,4,4,4,4],
    "}": [8,4,4,2,4,4,8],
    "~": [0,0,8,21,2,0,0],
    "°": [6,9,6,0,0,0,0],
    "·": [0,0,0,4,0,0,0],
    "×": [0,17,10,4,10,17,0],
    "→": [0,4,2,31,2,4,0],
    "←": [0,4,8,31,8,4,0],
    "▲": [0,4,14,31,0,0,0],
    "▼": [0,31,14,4,0,0,0],
    "■": [0,31,31,31,31,31,0],
    "◈": [4,14,27,17,27,14,4],
  };

  // Cache rendered glyph atlases per color for ultra-fast blitting.
  const CHARS = Object.keys(G);
  const CHAR_IDX = new Map();
  CHARS.forEach((ch, i) => CHAR_IDX.set(ch, i));
  const ATLAS_CACHE = new Map();
  const CELL_W = 6;
  const CELL_H = 8;

  function getAtlas(color) {
    let a = ATLAS_CACHE.get(color);
    if (a) return a;
    const c = document.createElement("canvas");
    c.width = CHARS.length * CELL_W;
    c.height = CELL_H;
    const g = c.getContext("2d");
    g.fillStyle = color;
    for (let i = 0; i < CHARS.length; i++) {
      const rows = G[CHARS[i]];
      const bx = i * CELL_W;
      for (let r = 0; r < 7; r++) {
        const bits = rows[r];
        for (let col = 0; col < 5; col++) {
          if (bits & (16 >> col)) {
            g.fillRect(bx + col, r, 1, 1);
          }
        }
      }
    }
    ATLAS_CACHE.set(color, c);
    return c;
  }

  function normalizeText(str) {
    if (str == null) return "";
    return String(str)
      .replace(/—/g, "-")
      .replace(/–/g, "-")
      .replace(/…/g, "...")
      .replace(/↔/g, "<->")
      .replace(/≤/g, "<=")
      .replace(/≥/g, ">=")
      .replace(/²/g, "2")
      .replace(/₀/g, "0")
      .replace(/₂/g, "2");
  }

  function drawPixelText(ctx, text, x, y, color, scale) {
    const sc = scale || 1;
    const s = normalizeText(text);
    const atlas = getAtlas(color || "#000000");
    let cx = Math.floor(x);
    const cy = Math.floor(y);
    const prevSmooth = ctx.imageSmoothingEnabled;
    ctx.imageSmoothingEnabled = false;
    for (let i = 0; i < s.length; i++) {
      const ch = s[i];
      const idx = CHAR_IDX.get(ch);
      if (idx !== undefined) {
        ctx.drawImage(atlas, idx * CELL_W, 0, 5, 7, cx, cy, 5 * sc, 7 * sc);
      }
      cx += CELL_W * sc;
    }
    ctx.imageSmoothingEnabled = prevSmooth;
    return cx - Math.floor(x);
  }

  function measurePixelText(text, scale) {
    const sc = scale || 1;
    return normalizeText(text).length * CELL_W * sc;
  }

  function wrapPixelText(text, maxWidthPx, scale) {
    const sc = scale || 1;
    const s = normalizeText(text);
    const maxChars = Math.max(8, Math.floor(maxWidthPx / (CELL_W * sc)));
    const out = [];
    for (const para of s.split("\n")) {
      if (!para.trim()) {
        out.push("");
        continue;
      }
      const words = para.split(/\s+/);
      let line = "";
      for (const w of words) {
        if (!line) {
          if (w.length <= maxChars) {
            line = w;
          } else {
            let rem = w;
            while (rem.length > maxChars) {
              out.push(rem.slice(0, maxChars));
              rem = rem.slice(maxChars);
            }
            line = rem;
          }
        } else if (line.length + 1 + w.length <= maxChars) {
          line += " " + w;
        } else {
          out.push(line);
          if (w.length <= maxChars) {
            line = w;
          } else {
            let rem = w;
            while (rem.length > maxChars) {
              out.push(rem.slice(0, maxChars));
              rem = rem.slice(maxChars);
            }
            line = rem;
          }
        }
      }
      if (line) out.push(line);
    }
    return out;
  }

  window.PixelFont = {
    CELL_W,
    CELL_H,
    draw: drawPixelText,
    measure: measurePixelText,
    wrap: wrapPixelText,
    normalize: normalizeText,
  };
})();
