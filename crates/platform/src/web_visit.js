// Runs beside a website's own scripts, in a world of its own they cannot see. It lists what can be
// used on the page, finds it again later, and draws the pointer the film shows.
if (!globalThis.__kit) {
  const MOST = 160;
  const words = (s) => (s || "").replace(/\s+/g, " ").trim().slice(0, 90);
  const shown = (el) => {
    const r = el.getBoundingClientRect(), s = getComputedStyle(el);
    return r.width > 3 && r.height > 3 && s.visibility !== "hidden" && s.display !== "none" && Number(s.opacity) > 0.05;
  };
  const inView = (r) => r.bottom > 0 && r.right > 0 && r.top < innerHeight && r.left < innerWidth;
  const label = (el) => {
    const by = (el.getAttribute("aria-labelledby") || "").split(/\s+/).map((id) => id && document.getElementById(id)?.textContent).filter(Boolean).join(" ");
    const own = el.labels && el.labels.length ? el.labels[0].textContent : "";
    const inside = /^(INPUT|TEXTAREA|SELECT)$/.test(el.tagName) ? (/^(submit|button|reset)$/.test(el.type) ? el.value : "") : el.innerText;
    return words(el.getAttribute("aria-label") || by || own || inside || el.placeholder || el.title || el.querySelector?.("img[alt]")?.alt || el.name);
  };
  const kind = (el) => {
    const role = el.getAttribute("role"), tag = el.tagName;
    if (/^H[1-4]$/.test(tag) || role === "heading") return "heading";
    if (tag === "SELECT") return "list";
    if (tag === "TEXTAREA" || el.isContentEditable || role === "textbox" || role === "searchbox" || role === "combobox") return "field";
    if (tag === "INPUT") return /^(submit|button|reset|image)$/.test(el.type) ? "button" : /^(checkbox|radio)$/.test(el.type) ? "choice" : "field";
    if (tag === "A" && el.href) return "link";
    return "button";
  };
  const secret = (el) => el.matches?.('input[type=password], input[autocomplete*="cc-"], input[autocomplete*="one-time-code"], input[name*="card" i], input[name*="cvc" i], input[name*="cvv" i], input[id*="cardnumber" i]');
  const asksForSecrets = (form) => !!form && [...form.elements].some(secret);
  // Why the app must not use it by itself: "secret", "file" or "form"; empty when it may.
  const shut = (el) => {
    if (secret(el)) return "secret";
    if (el.type === "file") return "file";
    const form = el.form || el.closest("form");
    if (!form) return "";
    if (asksForSecrets(form)) return "secret";
    const sends = (el.tagName === "BUTTON" && el.type === "submit") || (el.tagName === "INPUT" && /^(submit|image)$/.test(el.type));
    return sends && (el.formMethod || form.method) === "post" ? "form" : "";
  };
  const path = (el) => {
    const steps = [];
    for (let e = el; e && e.nodeType === 1 && steps.length < 7; e = e.parentElement) {
      if (e.id && document.querySelectorAll("#" + CSS.escape(e.id)).length === 1) { steps.unshift("#" + CSS.escape(e.id)); break; }
      const same = e.parentElement ? [...e.parentElement.children].filter((c) => c.tagName === e.tagName) : [e];
      steps.unshift(e.tagName.toLowerCase() + (same.length > 1 ? `:nth-of-type(${same.indexOf(e) + 1})` : ""));
    }
    return steps.join(">");
  };
  const USABLE = "a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=tab],[role=menuitem],[role=textbox],[role=searchbox],[role=combobox],[role=checkbox],[role=switch],[contenteditable=true],h1,h2,h3,h4,[role=heading]";
  const all = () => [...document.querySelectorAll(USABLE)].filter(shown);
  const find = (what) => {
    const fits = (el) => el && shown(el) && kind(el) === what.kind && label(el) === what.label;
    let el = null;
    try { el = document.querySelector(what.path); } catch { /* not a path any more */ }
    if (fits(el)) return el;
    // a heading may write itself anew all the time, and nothing is pressed there
    return all().find(fits) || (el && what.kind === "heading" && kind(el) === "heading" && shown(el) ? el : null);
  };

  // Pictures of a page leave out what the graphics chip is moving, so the film's clock moves the
  // page's own animations: `t` is the film's time in seconds.
  const moved = new WeakMap();
  const animate = (t) => {
    for (const a of document.getAnimations()) {
      if (a.timeline !== document.timeline || a.currentTime == null) continue;
      const mine = moved.get(a);
      if (!mine) {
        if (a.playState !== "running") continue;
        a.pause();
        moved.set(a, { t });
        continue;
      }
      if (a.playState === "finished" || a.playState === "idle") continue;
      const now = a.currentTime + (t - mine.t) * 1000 * (a.playbackRate || 1), end = a.effect?.getComputedTiming().endTime ?? 0;
      mine.t = t;
      if (now >= end || now < 0) a.finish(); else a.currentTime = now;
    }
  };

  // The pointer the film shows, above everything the website draws.
  let layer = null;
  const draw = () => {
    if (layer?.isConnected) return layer;
    layer = document.createElement("div");
    layer.setAttribute("aria-hidden", "true");
    const root = layer.attachShadow({ mode: "closed" });
    const ns = "http://www.w3.org/2000/svg";
    const ring = document.createElement("div"), arrow = document.createElementNS(ns, "svg"), shape = document.createElementNS(ns, "path");
    Object.assign(layer.style, { position: "fixed", inset: "0", zIndex: "2147483647", pointerEvents: "none", margin: "0", border: "0", padding: "0", background: "none" });
    Object.assign(ring.style, { position: "absolute", border: "3px solid #0f8ea3", boxSizing: "border-box", opacity: "0", boxShadow: "0 0 0 2px rgba(255,255,255,.85)" });
    arrow.setAttribute("viewBox", "0 0 24 24");
    Object.assign(arrow.style, { position: "absolute", width: "30px", height: "30px", filter: "drop-shadow(0 2px 3px rgba(0,0,0,.4))", transformOrigin: "4px 3px", opacity: "0" });
    shape.setAttribute("d", "M4 2.5 L4 19.5 L8.6 15.4 L11.5 21.8 L14.6 20.4 L11.7 14.2 L18 13.8 Z");
    shape.setAttribute("fill", "#111"); shape.setAttribute("stroke", "#fff"); shape.setAttribute("stroke-width", "1.6"); shape.setAttribute("stroke-linejoin", "round");
    arrow.append(shape); root.append(ring, arrow);
    layer.parts = { ring, arrow };
    (document.body || document.documentElement).append(layer);
    return layer;
  };
  let hand = null, changed = performance.now();
  new MutationObserver((list) => { if (list.some((m) => m.target !== layer && ![...m.addedNodes].includes(layer))) changed = performance.now(); })
    .observe(document, { subtree: true, childList: true, characterData: true });

  globalThis.__kit = {
    id: String(Math.random()),
    // How long nothing on the page has changed, and whether it can be used yet.
    still: () => JSON.stringify({ id: __kit.id, at: location.href, ready: document.readyState, quiet: Math.round(performance.now() - changed) }),
    sight() {
      const list = all();
      // what is in view first, when there is too much
      const kept = list.length <= MOST ? list : [...list.filter((el) => inView(el.getBoundingClientRect())), ...list.filter((el) => !inView(el.getBoundingClientRect()))].slice(0, MOST);
      const things = kept.map((el) => ({ kind: kind(el), label: label(el), path: path(el), shut: shut(el), seen: inView(el.getBoundingClientRect()), away: el.tagName === "A" && !!el.host && el.host !== location.host }));
      return JSON.stringify({ title: words(document.title), address: location.href, things: things.filter((t) => t.label) });
    },
    // Where a thing is, and how far the page has to scroll to show it well.
    aim(what) {
      const el = find(what);
      if (!el) return "null";
      let r = el.getBoundingClientRect();
      const from = scrollY, most = Math.max(document.documentElement.scrollHeight - innerHeight, 0);
      const well = what.kind === "heading" ? r.top >= innerHeight * 0.1 && r.bottom <= innerHeight * 0.5 : r.top >= 0 && r.bottom <= innerHeight * 0.94;
      const to = well ? from : Math.min(Math.max(from + r.top - innerHeight * (what.kind === "heading" ? 0.14 : 0.4), 0), most);
      return JSON.stringify({ x: r.left, y: r.top, w: r.width, h: r.height, from, to, shut: shut(el) });
    },
    // For a thing the page itself cannot scroll to, such as one in a box that scrolls.
    bring(what) { find(what)?.scrollIntoView({ block: "center", behavior: "instant" }); return "1"; },
    press(what) {
      const el = find(what);
      if (!el || shut(el)) return "null";
      const r = el.getBoundingClientRect(), at = { bubbles: true, cancelable: true, composed: true, view: window, clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, button: 0 };
      for (const [make, name] of [[PointerEvent, "pointerover"], [MouseEvent, "mouseover"], [PointerEvent, "pointerdown"], [MouseEvent, "mousedown"]]) el.dispatchEvent(new make(name, at));
      if (el.focus) el.focus({ preventScroll: true });
      for (const [make, name] of [[PointerEvent, "pointerup"], [MouseEvent, "mouseup"]]) el.dispatchEvent(new make(name, at));
      el.click();
      return "1";
    },
    type(what, text) {
      const el = find(what) || document.activeElement;
      if (!el || shut(el)) return "null";
      if (document.activeElement !== el) el.focus({ preventScroll: true });
      if (el.isContentEditable) el.textContent = text;
      else Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), "value")?.set?.call(el, text);
      el.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, inputType: "insertText", data: text.slice(-1) }));
      return "1";
    },
    enter(what) {
      const el = find(what) || document.activeElement;
      if (!el || shut(el)) return "null";
      const key = { key: "Enter", code: "Enter", keyCode: 13, which: 13, bubbles: true, cancelable: true, composed: true };
      const go = el.dispatchEvent(new KeyboardEvent("keydown", key));
      el.dispatchEvent(new KeyboardEvent("keyup", key));
      // only a form that asks for a page, such as a search; one that sends something is the person's to press
      if (go && el.form && el.form.method === "get") el.form.requestSubmit();
      return "1";
    },
    // One moment of the film: the pointer at x, y; the ring round a place; the page scrolled to y.
    show(m) {
      const { ring, arrow } = draw().parts;
      if (m.t != null) animate(m.t);
      if (m.scroll != null) scrollTo({ top: m.scroll, behavior: "instant" });
      const at = m.hand ? hand : m;
      arrow.style.opacity = at ? "1" : "0";
      if (at) { arrow.style.left = at.x - 5 + "px"; arrow.style.top = at.y - 3 + "px"; arrow.style.transform = at.down ? "scale(.84)" : ""; }
      ring.style.opacity = m.ring ? String(m.ring.strength) : "0";
      if (m.ring) Object.assign(ring.style, { left: m.ring.x - 6 + "px", top: m.ring.y - 6 + "px", width: m.ring.w + 12 + "px", height: m.ring.h + 12 + "px", borderRadius: Math.min(m.ring.h / 2 + 6, 12) + "px" });
      return "1";
    },
    // Show the page as it is once it has come in, without the pointer.
    clear() {
      layer?.remove();
      layer = null;
      for (const a of document.getAnimations()) if (a.timeline === document.timeline && Number.isFinite(a.effect?.getComputedTiming().endTime)) a.finish();
      return "1";
    },
    // Follow the person's own pointer.
    follow() {
      if (this.following) return "1";
      this.following = true;
      const to = (down) => (e) => { hand = { x: e.clientX, y: e.clientY, down: down ?? hand?.down ?? false }; };
      addEventListener("mousemove", to(), true);
      addEventListener("mousedown", to(true), true);
      addEventListener("mouseup", to(false), true);
      return "1";
    },
  };
}
