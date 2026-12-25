"use strict";

(function (global) {
  const GOLD = ["#f6e27a", "#e8c547", "#c9a227", "#fff4c2", "#a67c1a"];
  const LAPIS = ["#1b3f8b", "#2457b5", "#16356e", "#3d74d6"];
  const CRIMSON = ["#8b1e3f", "#b4234d", "#6e1530", "#d4456a"];
  const EMERALD = ["#0f6b4c", "#178a62", "#0b4f38", "#2bb37f"];
  const IVORY = ["#f3e6c4", "#e7d3a1", "#d9c08a"];
  const PALETTES = [GOLD, LAPIS, CRIMSON, EMERALD, IVORY, GOLD];

  const MYTHIC_GODS = {
    322: "Jupiter",
    323: "Juno",
    324: "Neptune",
    325: "Minerva",
    326: "Mars",
    327: "Venus",
    328: "Apollo",
    329: "Diana",
    330: "Vulcan",
    331: "Mercury",
    332: "Ceres",
    333: "Vesta",
  };

  const ARCHETYPES = [
    { id: 17, title: "Gold Leaf Pantokrator Study", motif: "christogram", mythic: false },
    { id: 88, title: "Theodora Procession", motif: "court", mythic: false },
    { id: 204, title: "Hagia Sophia Dome Fragment", motif: "dome", mythic: false },
    { id: 322, title: "Jupiter Optimus Maximus", motif: "mythic", mythic: true, god: "Jupiter" },
    { id: 327, title: "Venus of the Golden Tile", motif: "mythic", mythic: true, god: "Venus" },
    { id: 333, title: "Vesta of the Hearth", motif: "mythic", mythic: true, god: "Vesta" },
  ];

  function prefersReducedMotion() {
    return !!(global.matchMedia && global.matchMedia("(prefers-reduced-motion: reduce)").matches);
  }

  function hash32(n) {
    let x = (n | 0) ^ 0x9e3779b9;
    x = Math.imul(x ^ (x >>> 16), 0x7feb352d);
    x = Math.imul(x ^ (x >>> 15), 0x846ca68b);
    return (x ^ (x >>> 16)) >>> 0;
  }

  function pick(arr, n) {
    return arr[n % arr.length];
  }

  function clamp(v, a, b) {
    return Math.max(a, Math.min(b, v));
  }

  function mythicGod(tokenId) {
    return MYTHIC_GODS[Number(tokenId)] || "";
  }

  function isMythic(tokenId) {
    const id = Number(tokenId);
    return id >= 322 && id <= 333;
  }

  function loadImage(src) {
    return new Promise((resolve) => {
      if (!src) {
        resolve(null);
        return;
      }
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => resolve(null);
      img.src = src;
    });
  }

  async function loadArtwork(src) {
    if (!src) return null;
    try {
      const res = await fetch(src);
      const ctype = (res.headers.get("content-type") || "").toLowerCase();
      if (!res.ok || ctype.indexOf("image/svg") !== -1) return null;
    } catch (e) {
      return null;
    }
    return loadImage(src);
  }

  function buildTiles(size, seed) {
    const tiles = [];
    const cx = size / 2;
    const cy = size / 2;
    const rings = 16;
    for (let r = 1; r <= rings; r++) {
      const radius = (r / rings) * (size * 0.46);
      const count = Math.max(8, Math.round(r * 7.2));
      for (let i = 0; i < count; i++) {
        const h = hash32(seed * 131 + r * 17 + i * 91);
        const ang = (i / count) * Math.PI * 2 + ((h % 40) - 20) * 0.002;
        const jitter = ((h >> 5) % 7) - 3;
        const x = cx + Math.cos(ang) * (radius + jitter * 0.35);
        const y = cy + Math.sin(ang) * (radius + jitter * 0.35);
        const w = 7 + (h % 5);
        const ht = 6 + ((h >> 3) % 5);
        const tiltX = (((h >> 8) % 21) - 10) / 18;
        const tiltY = (((h >> 13) % 21) - 10) / 18;
        const palette = r > 13 ? GOLD : pick(PALETTES, h + r);
        tiles.push({
          x,
          y,
          w,
          h: ht,
          rot: ang + Math.PI / 2,
          tiltX,
          tiltY,
          color: pick(palette, h >> 4),
          gold: palette === GOLD || r > 13,
          sparkle: (h % 11) === 0,
        });
      }
    }
    return tiles;
  }

  function drawMedallion(ctx, size, tiles, lightX, lightY, time, opts) {
    const cx = size / 2;
    const cy = size / 2;
    ctx.clearRect(0, 0, size, size);

    const plaster = ctx.createRadialGradient(cx, cy, size * 0.08, cx, cy, size * 0.52);
    plaster.addColorStop(0, "#3a2a16");
    plaster.addColorStop(0.55, "#24180e");
    plaster.addColorStop(1, "#120c08");
    ctx.fillStyle = plaster;
    ctx.beginPath();
    ctx.arc(cx, cy, size * 0.49, 0, Math.PI * 2);
    ctx.fill();

    const lx = (lightX - cx) / size;
    const ly = (lightY - cy) / size;

    for (let i = 0; i < tiles.length; i++) {
      const t = tiles[i];
      const nx = t.tiltX + (t.x - cx) / size;
      const ny = t.tiltY + (t.y - cy) / size;
      const ndot = clamp(nx * lx * 2.4 + ny * ly * 2.4 + 0.42, 0, 1);
      const shimmer = t.gold ? 0.18 + 0.55 * ndot + 0.08 * Math.sin(time * 0.003 + i) : 0.08 * ndot;
      ctx.save();
      ctx.translate(t.x, t.y);
      ctx.rotate(t.rot);
      ctx.fillStyle = t.color;
      ctx.fillRect(-t.w / 2, -t.h / 2, t.w, t.h);
      if (shimmer > 0.12) {
        ctx.fillStyle = "rgba(255, 236, 170," + shimmer.toFixed(3) + ")";
        ctx.fillRect(-t.w / 2, -t.h / 2, t.w * (0.35 + ndot * 0.5), t.h);
      }
      ctx.strokeStyle = "rgba(42, 28, 14, 0.55)";
      ctx.lineWidth = 0.7;
      ctx.strokeRect(-t.w / 2, -t.h / 2, t.w, t.h);
      ctx.restore();
    }

    if (opts && opts.image) {
      ctx.save();
      ctx.beginPath();
      ctx.arc(cx, cy, size * 0.28, 0, Math.PI * 2);
      ctx.clip();
      ctx.drawImage(opts.image, cx - size * 0.28, cy - size * 0.28, size * 0.56, size * 0.56);
      const sheen = ctx.createRadialGradient(lightX, lightY, 8, lightX, lightY, size * 0.34);
      sheen.addColorStop(0, "rgba(255, 226, 140, 0.38)");
      sheen.addColorStop(1, "rgba(255, 226, 140, 0)");
      ctx.fillStyle = sheen;
      ctx.fillRect(0, 0, size, size);
      ctx.restore();
    } else {
      drawPortrait(ctx, size, opts && opts.motif, lightX, lightY);
    }

    ctx.beginPath();
    ctx.arc(cx, cy, size * 0.475, 0, Math.PI * 2);
    ctx.strokeStyle = "rgba(232, 197, 71, 0.85)";
    ctx.lineWidth = 5;
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(cx, cy, size * 0.455, 0, Math.PI * 2);
    ctx.strokeStyle = "rgba(139, 30, 63, 0.55)";
    ctx.lineWidth = 2;
    ctx.stroke();
  }

  function drawPortrait(ctx, size, motif, lightX, lightY) {
    const cx = size / 2;
    const cy = size / 2;
    ctx.save();
    ctx.beginPath();
    ctx.arc(cx, cy, size * 0.27, 0, Math.PI * 2);
    ctx.fillStyle = "#1a2744";
    ctx.fill();
    ctx.clip();

    ctx.fillStyle = "#d8b15a";
    ctx.beginPath();
    ctx.ellipse(cx, cy + size * 0.08, size * 0.11, size * 0.14, 0, 0, Math.PI * 2);
    ctx.fill();
    ctx.beginPath();
    ctx.arc(cx, cy - size * 0.05, size * 0.075, 0, Math.PI * 2);
    ctx.fill();

    ctx.strokeStyle = "#f6e27a";
    ctx.lineWidth = 3;
    ctx.beginPath();
    ctx.arc(cx, cy - size * 0.05, size * 0.11, Math.PI * 1.05, Math.PI * 1.95);
    ctx.stroke();

    if (motif === "christogram" || motif === "dome") {
      ctx.strokeStyle = "#f3e6c4";
      ctx.lineWidth = 2.4;
      ctx.beginPath();
      ctx.moveTo(cx, cy - size * 0.2);
      ctx.lineTo(cx, cy + size * 0.02);
      ctx.moveTo(cx - size * 0.05, cy - size * 0.12);
      ctx.lineTo(cx + size * 0.05, cy - size * 0.12);
      ctx.stroke();
    }
    if (motif === "court") {
      ctx.fillStyle = "#8b1e3f";
      ctx.fillRect(cx - size * 0.12, cy + size * 0.12, size * 0.24, size * 0.05);
    }
    if (motif === "mythic") {
      ctx.strokeStyle = "#e8c547";
      ctx.lineWidth = 2;
      for (let i = 0; i < 9; i++) {
        const a = -Math.PI + (i / 8) * Math.PI;
        ctx.beginPath();
        ctx.moveTo(cx + Math.cos(a) * size * 0.12, cy - size * 0.02 + Math.sin(a) * size * 0.05);
        ctx.lineTo(cx + Math.cos(a) * size * 0.17, cy - size * 0.02 + Math.sin(a) * size * 0.08);
        ctx.stroke();
      }
    }

    const sheen = ctx.createRadialGradient(lightX, lightY, 6, lightX, lightY, size * 0.3);
    sheen.addColorStop(0, "rgba(255, 232, 160, 0.34)");
    sheen.addColorStop(1, "rgba(255, 232, 160, 0)");
    ctx.fillStyle = sheen;
    ctx.fillRect(0, 0, size, size);
    ctx.restore();
  }

  function pointerPos(canvas, ev) {
    const rect = canvas.getBoundingClientRect();
    const src = ev.touches && ev.touches[0] ? ev.touches[0] : ev;
    const x = ((src.clientX - rect.left) / rect.width) * canvas.width;
    const y = ((src.clientY - rect.top) / rect.height) * canvas.height;
    return { x, y };
  }

  function mountHero(canvas, options) {
    if (!canvas) return { destroy() {}, setArchetype() {} };
    const opts = options || {};
    const size = 520;
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    let seed = 17;
    let motif = "christogram";
    let tiles = buildTiles(size, seed);
    let image = null;
    let lightX = size * 0.38;
    let lightY = size * 0.28;
    let running = true;
    let raf = 0;
    const reduced = prefersReducedMotion();
    const sparkles = [];

    function frame(now) {
      if (!running) return;
      drawMedallion(ctx, size, tiles, lightX, lightY, reduced ? 0 : now, { image, motif });
      for (let i = sparkles.length - 1; i >= 0; i--) {
        const s = sparkles[i];
        s.life -= 1;
        s.x += s.vx;
        s.y += s.vy;
        ctx.fillStyle = s.color;
        ctx.globalAlpha = Math.max(0, s.life / 28);
        ctx.fillRect(s.x, s.y, s.s, s.s);
        ctx.globalAlpha = 1;
        if (s.life <= 0) sparkles.splice(i, 1);
      }
      raf = global.requestAnimationFrame(frame);
    }

    function onMove(ev) {
      const p = pointerPos(canvas, ev);
      lightX = p.x;
      lightY = p.y;
    }

    function burstAt(x, y) {
      if (reduced) return;
      const colors = ["#f6e27a", "#2457b5", "#b4234d", "#178a62", "#fff4c2"];
      for (let i = 0; i < 18; i++) {
        const h = hash32(i * 19 + ((x + y) | 0));
        sparkles.push({
          x,
          y,
          vx: ((h % 17) - 8) * 0.45,
          vy: (((h >> 4) % 17) - 10) * 0.45,
          s: 2 + (h % 4),
          life: 22 + (h % 10),
          color: colors[h % colors.length],
        });
      }
    }

    function onClick(ev) {
      const p = pointerPos(canvas, ev);
      burstAt(p.x, p.y);
    }

    canvas.addEventListener("pointermove", onMove);
    canvas.addEventListener("pointerdown", onClick);
    canvas.addEventListener("touchmove", onMove, { passive: true });
    raf = global.requestAnimationFrame(frame);

    let archSeq = 0;
    async function setArchetype(arch, imageUrl) {
      const seq = ++archSeq;
      seed = Number(arch && arch.id) || 17;
      motif = (arch && arch.motif) || "christogram";
      tiles = buildTiles(size, seed);
      image = null;
      if (typeof opts.onArchetype === "function") opts.onArchetype(arch, false);
      const loaded = imageUrl ? await loadArtwork(imageUrl) : null;
      if (seq !== archSeq) return;
      image = loaded;
      if (typeof opts.onArchetype === "function") opts.onArchetype(arch, !!image);
    }

    return {
      setArchetype,
      burst() {
        burstAt(lightX, lightY);
      },
      destroy() {
        running = false;
        global.cancelAnimationFrame(raf);
        canvas.removeEventListener("pointermove", onMove);
        canvas.removeEventListener("pointerdown", onClick);
        canvas.removeEventListener("touchmove", onMove);
      },
    };
  }

  function playUnseal(canvas, options) {
    if (!canvas) return Promise.resolve();
    const opts = options || {};
    const size = 420;
    canvas.width = size;
    canvas.height = size;
    const ctx = canvas.getContext("2d");
    const tiles = buildTiles(size, Number(opts.seed) || 17);
    const reduced = prefersReducedMotion();
    return loadArtwork(opts.imageUrl).then(
      (image) =>
        new Promise((resolve) => {
          if (reduced) {
            drawMedallion(ctx, size, tiles, size * 0.4, size * 0.3, 0, {
              image,
              motif: opts.motif || "christogram",
            });
            resolve(image);
            return;
          }
          const start = performance.now();
          const duration = 1400;
          function frame(now) {
            const t = clamp((now - start) / duration, 0, 1);
            ctx.clearRect(0, 0, size, size);
            ctx.fillStyle = "#140e0a";
            ctx.fillRect(0, 0, size, size);
            const shown = Math.floor(tiles.length * t);
            drawMedallion(ctx, size, tiles.slice(0, shown), size * (0.3 + t * 0.3), size * 0.28, now, {
              image: t > 0.72 ? image : null,
              motif: opts.motif || "christogram",
            });
            if (t < 1) global.requestAnimationFrame(frame);
            else resolve(image);
          }
          global.requestAnimationFrame(frame);
        })
    );
  }

  function burstCanvas(canvas) {
    if (!canvas || prefersReducedMotion()) return;
    const ctx = canvas.getContext("2d");
    const w = canvas.width;
    const h = canvas.height;
    const bits = [];
    const colors = ["#f6e27a", "#e8c547", "#2457b5", "#b4234d", "#178a62", "#fff4c2"];
    for (let i = 0; i < 42; i++) {
      const n = hash32(i * 77 + w);
      bits.push({
        x: w / 2,
        y: h / 2,
        vx: ((n % 21) - 10) * 0.7,
        vy: (((n >> 5) % 21) - 12) * 0.7,
        s: 3 + (n % 5),
        life: 28 + (n % 16),
        color: colors[n % colors.length],
        rot: (n % 12) * 0.2,
      });
    }
    let raf = 0;
    function frame() {
      let alive = false;
      for (let i = 0; i < bits.length; i++) {
        const b = bits[i];
        if (b.life <= 0) continue;
        alive = true;
        b.life -= 1;
        b.x += b.vx;
        b.y += b.vy;
        b.vy += 0.08;
        ctx.save();
        ctx.translate(b.x, b.y);
        ctx.rotate(b.rot);
        ctx.globalAlpha = Math.max(0, b.life / 30);
        ctx.fillStyle = b.color;
        ctx.fillRect(-b.s / 2, -b.s / 2, b.s, b.s * 0.75);
        ctx.restore();
      }
      ctx.globalAlpha = 1;
      if (alive) raf = global.requestAnimationFrame(frame);
    }
    raf = global.requestAnimationFrame(frame);
    return function stop() {
      global.cancelAnimationFrame(raf);
    };
  }

  function bindTiltCard(card) {
    if (!card) return function () {};
    const reduced = prefersReducedMotion();
    function setTilt(px, py) {
      const rect = card.getBoundingClientRect();
      const x = clamp((px - rect.left) / rect.width, 0, 1);
      const y = clamp((py - rect.top) / rect.height, 0, 1);
      const rx = reduced ? 0 : (0.5 - y) * 14;
      const ry = reduced ? 0 : (x - 0.5) * 16;
      card.style.setProperty("--tilt-x", rx.toFixed(2) + "deg");
      card.style.setProperty("--tilt-y", ry.toFixed(2) + "deg");
      card.style.setProperty("--sheen-x", (x * 100).toFixed(1) + "%");
      card.style.setProperty("--sheen-y", (y * 100).toFixed(1) + "%");
    }
    function onMove(ev) {
      const src = ev.touches && ev.touches[0] ? ev.touches[0] : ev;
      setTilt(src.clientX, src.clientY);
    }
    function onLeave() {
      card.style.setProperty("--tilt-x", "0deg");
      card.style.setProperty("--tilt-y", "0deg");
      card.style.setProperty("--sheen-x", "50%");
      card.style.setProperty("--sheen-y", "28%");
    }
    card.addEventListener("pointermove", onMove);
    card.addEventListener("pointerleave", onLeave);
    card.addEventListener("touchmove", onMove, { passive: true });
    onLeave();
    return function unbind() {
      card.removeEventListener("pointermove", onMove);
      card.removeEventListener("pointerleave", onLeave);
      card.removeEventListener("touchmove", onMove);
    };
  }

  global.TesseraeArt = {
    MYTHIC_GODS,
    ARCHETYPES,
    prefersReducedMotion,
    mythicGod,
    isMythic,
    mountHero,
    playUnseal,
    burstCanvas,
    bindTiltCard,
    loadImage,
  };
})(window);
