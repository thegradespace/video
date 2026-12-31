// The clock and the few helpers an animated scene is written with. The app moves the clock, so a
// scene looks the same however slowly it is drawn. Nothing here reads the time of day or chance.
"use strict";
(() => {
  const data = window.__film; // {seconds, width, height, words: [{t, w}]}
  const faults = [], painters = [], later = [];
  let now = 0, seed = 7, ticket = 0;
  const fault = (text) => { if (faults.length < 12) faults.push(String(text).slice(0, 300)); };
  addEventListener("error", (e) => fault(e.message));
  addEventListener("unhandledrejection", (e) => fault(e.reason));

  Math.random = () => { // mulberry32
    seed = (seed + 0x6d2b79f5) | 0;
    let x = Math.imul(seed ^ (seed >>> 15), 1 | seed);
    x = (x + Math.imul(x ^ (x >>> 7), 61 | x)) ^ x;
    return ((x ^ (x >>> 14)) >>> 0) / 4294967296;
  };
  Date.now = () => Math.round(now * 1000);
  performance.now = () => now * 1000;
  window.requestAnimationFrame = () => { fault("requestAnimationFrame is not available: use film.draw"); return 0; };
  window.setInterval = () => { fault("setInterval is not available: use film.draw"); return 0; };
  window.setTimeout = (f, ms = 0) => { later.push({ id: ++ticket, at: now + ms / 1000, f }); return ticket; };
  window.clearTimeout = (id) => { const i = later.findIndex((l) => l.id === id); if (i >= 0) later.splice(i, 1); };

  const all = (what) => {
    const found = typeof what === "string" ? [...document.querySelectorAll(what)] : [what].flat();
    if (!found.length) fault("nothing matches " + what);
    return found;
  };
  const plain = (w) => w.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  const ease = "cubic-bezier(.22,.8,.3,1)";

  window.film = {
    seconds: data.seconds, width: data.width, height: data.height,
    // When a word or phrase is said, in seconds; `or` when it is not said in this scene.
    said(phrase, or = 0) {
      const want = phrase.split(/\s+/).map(plain).filter(Boolean), words = data.words.map((x) => plain(x.w));
      const i = words.findIndex((_, i) => want.every((w, k) => words[i + k] === w));
      if (!want.length || i < 0) { fault("not said in this scene: " + phrase); return or; }
      return data.words[i].t;
    },
    // Changes styles over time: film.move("#box", [{opacity: 0}, {opacity: 1}], 1.2, 0.5).
    move(what, frames, at, seconds = 0.6, options = {}) {
      all(what).forEach((el, i) => el.animate(frames, { easing: ease, ...options, fill: "both", delay: (at + i * (options.stagger || 0)) * 1000, duration: Math.max(seconds, 0.001) * 1000 }));
    },
    enter(what, at, options = {}) { this.move(what, [{ opacity: 0, translate: "0 28px", scale: 0.94 }, { opacity: 1, translate: "0 0", scale: 1 }], at, options.seconds || 0.55, options); },
    leave(what, at, options = {}) { all(what).forEach((el) => el.animate([{ opacity: 1 }, { opacity: 0 }], { fill: "forwards", delay: at * 1000, duration: (options.seconds || 0.4) * 1000 })); },
    // Draws the outline of an SVG shape as if by hand.
    trace(what, at, seconds = 0.9) {
      all(what).forEach((el) => {
        const n = el.getTotalLength ? el.getTotalLength() : 0;
        if (!n) return fault("only an SVG shape can be traced");
        el.style.strokeDasharray = n;
        el.animate([{ strokeDashoffset: n }, { strokeDashoffset: 0 }], { fill: "both", easing: "ease-in-out", delay: at * 1000, duration: seconds * 1000 });
      });
    },
    count(what, from, to, at, seconds = 1, write = (n) => Math.round(n).toLocaleString("en-GB")) {
      const [el] = all(what);
      if (el) painters.push((t) => { const p = Math.min(Math.max((t - at) / seconds, 0), 1); el.textContent = write(from + (to - from) * (1 - (1 - p) ** 3)); });
    },
    // Called for every frame with the time in seconds; draw on a canvas or move things here.
    draw(f) { painters.push(f); },
  };

  // For the app.
  window.__seek = (t) => {
    if (t < now) seed = 7;
    now = t;
    for (let i = 0; i < later.length;) { if (later[i].at <= t) { const [l] = later.splice(i, 1); try { l.f(); } catch (e) { fault(e.message); } } else i++; }
    for (const a of document.getAnimations()) { a.pause(); a.currentTime = t * 1000; }
    for (const p of painters) { try { p(t); } catch (e) { fault(e.message); } }
  };
  // What a viewer would notice: words that are cut off, too small, or under the captions.
  window.__look = () => {
    const seen = [], { width: W, height: H } = data, small = Math.min(W, H) * 0.024, floor = H * (H > W ? 0.73 : 0.82);
    const walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
    while (walk.nextNode()) {
      const text = walk.currentNode.textContent.trim(), el = walk.currentNode.parentElement;
      if (!text || el.closest("script,style")) continue;
      let clear = 1;
      for (let e = el; e; e = e.parentElement) clear *= Number(getComputedStyle(e).opacity);
      const range = document.createRange(); range.selectNodeContents(walk.currentNode);
      const b = range.getBoundingClientRect();
      if (clear < 0.3 || !b.width || getComputedStyle(el).visibility === "hidden") continue;
      const say = (what) => seen.push(what + ": " + text.slice(0, 60));
      if (b.left < 0 || b.top < 0 || b.right > W || b.bottom > H) say("off the picture");
      else if (b.bottom > floor) say("under the captions");
      const n = [...text].length, lines = Math.max(1, Math.round(b.height / (parseFloat(getComputedStyle(el).fontSize) * 1.3)));
      if (b.height / lines < small && n > 1) say("too small to read");
    }
    return JSON.stringify([...new Set(seen)].slice(0, 12));
  };
  window.__ready = async () => { await document.fonts.ready; await Promise.all([...document.images].map((i) => i.decode().catch(() => fault("a picture did not load")))); window.__seek(0); return JSON.stringify(faults); };
  window.__faults = () => JSON.stringify(faults);
})();
