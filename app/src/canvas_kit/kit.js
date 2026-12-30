/* The ready-made pieces, as elements. Each one builds ordinary markup inside
   itself once the page has been read, so a design can restyle or script it. */
(() => {
  const h = (tag, about = {}, ...inside) => {
    const node = document.createElement(tag);
    for (const [key, value] of Object.entries(about)) {
      if (value === undefined || value === null || value === false) continue;
      if (key.startsWith("on")) node.addEventListener(key.slice(2), value);
      else node.setAttribute(key, value === true ? "" : value);
    }
    node.append(...inside.flat().filter((part) => part !== undefined && part !== null && part !== ""));
    return node;
  };
  const list = (text) => (text || "").split(/\s*[,|]\s*/).filter(Boolean);
  const slug = (text) => text.toLowerCase().replace(/[^\p{L}\p{N}]+/gu, "-").replace(/^-|-$/g, "");
  const say = (el, name) => el.getAttribute(name) || undefined;
  const has = (el, name) => el.hasAttribute(name) && el.getAttribute(name) !== "false";
  let count = 0;

  /* Colours. */
  const brush = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const read = (colour) => {
    brush.fillStyle = "#808080";
    brush.fillStyle = colour.trim();
    brush.fillRect(0, 0, 1, 1);
    return [...brush.getImageData(0, 0, 1, 1).data].slice(0, 3);
  };
  const write = (colour) => `rgb(${colour.map(Math.round).join(" ")})`;
  const mix = (a, b, share) => a.map((part, i) => part + (b[i] - part) * share);
  const light = (colour) => {
    const [r, g, b] = colour.map((part) => {
      const x = part / 255;
      return x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const apart = (a, b) => {
    const [x, y] = [light(a), light(b)].sort((p, q) => q - p);
    return (x + 0.05) / (y + 0.05);
  };
  /* The first that can be told from `ground`, else the clearest of them. */
  const clear = (ground, choices, wanted) =>
    choices.find((c) => apart(ground, c) >= wanted) || choices.reduce((a, b) => (apart(ground, a) >= apart(ground, b) ? a : b));

  /* A clear light tone of a colour: mixing with white alone turns it dusty. */
  const bright = (colour) => {
    const [r, g, b] = colour.map((part) => part / 255), most = Math.max(r, g, b), span = most - Math.min(r, g, b);
    if (span < 0.08) return mix(colour, [255, 255, 255], 0.5);
    const hue = 60 * (most === r ? ((g - b) / span + 6) % 6 : most === g ? (b - r) / span + 2 : (r - g) / span + 4);
    const warm = hue > 300 || hue < 50 ? 20 : hue < 170 ? -20 : -12;
    const least = Math.min(r, g, b), full = span / (1 - Math.abs(most + least - 1));
    return read(`hsl(${hue + warm} ${Math.min(88, Math.max(30, full * 105))}% 66%)`);
  };

  const WHITE = [255, 255, 255], BLACK = [0, 0, 0];
  const paint = (board) => {
    for (const name of ["main", "paper", "ink"]) if (say(board, name)) board.style.setProperty(`--${name}`, say(board, name));
    const style = getComputedStyle(board);
    const [main, paper, ink] = ["main", "paper", "ink"].map((name) => read(style.getPropertyValue(`--${name}`)));
    const spark = say(board, "spark") && read(say(board, "spark"));
    const night = light(paper) < 0.2;
    const grounds = {
      paper,
      main,
      dark: night ? mix(paper, BLACK, 0.55) : mix(ink, main, 0.18),
      tint: mix(paper, main, night ? 0.24 : 0.13),
    };
    const set = (name, colour) => board.style.setProperty(`--${name}`, write(colour));
    for (const [name, ground] of Object.entries(grounds)) {
      const words = clear(ground, name === "main" ? [paper, ink, WHITE, BLACK] : [ink, paper, WHITE, BLACK], 4.5);
      const go = name === "main" ? words : clear(ground, [main, spark || words, words], 3);
      const sky = name === "main" ? mix(main, night ? BLACK : ink, 0.42) : main;
      set(name, ground);
      set(`${name}-fg`, words);
      set(`${name}-go`, go);
      set(`${name}-go-fg`, clear(go, [name === "main" ? main : paper, ink, WHITE, BLACK], 4.5));
      set(`${name}-sky`, sky);
    }
    const pale = night ? ink : paper, deep = night ? paper : ink;
    set("a1", spark || bright(main));
    set("a2", mix(main, deep, 0.62));
    set("a3", pale);
    set("a4", mix(main, deep, 0.86));
  };

  const ground = (el, wanted) => {
    const on = { ink: "ink", dark: "ink", main: "main", tint: "tint", paper: "paper" }[wanted] || "paper";
    el.classList.add("k-ground", `k-on-${on}`);
    el.dataset.on = on;
    el.style.setProperty("--sky", `var(--${on === "ink" ? "dark" : on}-sky)`);
  };
  const boardOf = (el) => el.closest("k-board");
  const part = (el, name) => {
    const board = boardOf(el);
    ground(el, say(el, "on") || (board && say(board, "on")) || "paper");
    el.classList.add(name);
    const called = say(el, "name") || say(el, "title");
    if (called && !el.id && board) el.id = `${board.dataset.k}-${slug(called)}`;
  };
  const head = (el) => {
    const title = say(el, "title"), text = say(el, "text");
    el.removeAttribute("title"); // else the title would also show as a tip
    if (!title && !text) return undefined;
    return h("div", { class: "k-head" }, title && h("h2", { class: "k-title" }, title), text && h("p", {}, text));
  };
  const take = (el) => { const title = say(el, "title"); el.removeAttribute("title"); return title; };

  /* Where a button leads: its own answer, the bag, a named part, or the next part. */
  const press = (el, button, what) => {
    const board = boardOf(el);
    el.dispatchEvent(new CustomEvent("act", { bubbles: true, detail: { title: what, price: say(el, "price") } }));
    const bag = board && board.querySelector("[data-bag]");
    if (say(el, "done")) button.textContent = say(el, "done");
    if (bag && say(el, "price")) { bag.textContent = Number(bag.textContent) + 1; return; }
    if (say(el, "done")) return;
    const named = say(el, "to") && board.querySelector(`[id="${board.dataset.k}-${slug(say(el, "to"))}"]`);
    const next = named || (board && [...board.querySelectorAll("k-form, k-prices")].find((x) => !x.contains(el))) || el.nextElementSibling;
    if (next) next.scrollIntoView({ block: "start" });
  };
  const go = (el, text, less, what) => {
    if (!text) return undefined;
    const button = h("button", { type: "button", class: less ? "k-go k-less" : "k-go" }, text);
    button.addEventListener("click", () => press(el, button, what || text));
    return button;
  };
  const picture = (el) => {
    const own = [...el.children].find((child) => child.matches("k-art, svg, [art]"));
    if (own && own.localName === "k-art") return own;
    // A picture with a shape of its own keeps it (kit.css), whatever the width.
    if (own) { const art = h("k-art", { "data-own": own.matches("svg[viewBox]") }); art.append(own); return art; }
    return say(el, "art") && h("k-art", { of: say(el, "art") });
  };

  const show = (tabs, panes, at, mark) => tabs.forEach((tab, i) => {
    tab.setAttribute("aria-selected", i === at);
    tab.tabIndex = i === at ? 0 : -1;
    mark(panes[i], i === at);
  });
  const choosing = (names, panes, mark) => {
    const tabs = names.map((name) => h("button", { type: "button", role: "tab" }, name));
    tabs.forEach((tab, i) => {
      tab.addEventListener("click", () => show(tabs, panes, i, mark));
      tab.addEventListener("keydown", (e) => {
        const step = { ArrowRight: 1, ArrowLeft: -1 }[e.key];
        if (!step) return;
        const next = (i + step + tabs.length) % tabs.length;
        show(tabs, panes, next, mark);
        tabs[next].focus();
      });
    });
    show(tabs, panes, 0, mark);
    return tabs;
  };

  /* Pictures: drawn from the design's own colours. */
  const A = "var(--a1)", B = "var(--a2)", C = "var(--a3)", D = "var(--a4)";
  const SCENES = {
    sun: `<circle cx="270" cy="120" r="72" fill="${A}"/><path d="M0 214q110-52 214-12t186-20v118H0z" fill="${B}"/><path d="M0 252q120-34 230-4t170-8v60H0z" fill="${D}"/>`,
    hills: `<circle cx="92" cy="84" r="34" fill="${C}"/><path d="M0 220L96 116l70 72 76-104 158 150v66H0z" fill="${A}"/><path d="M0 262l128-88 92 70 72-46 108 68v34H0z" fill="${B}"/>`,
    sea: `<circle cx="200" cy="128" r="58" fill="${C}"/><path d="M0 150h400v150H0z" fill="${B}"/><path d="M130 176h140M96 204h208M150 232h100M60 262h280" stroke="${A}" stroke-width="7" stroke-linecap="round"/>`,
    city: `<path d="M0 300V170h52v-54h60v84h34V72h66v110h40v-68h58v44h44v-30h46v172z" fill="${B}"/><path d="M0 300v-70h84v-28h58v44h78v-60h70v40h50v-22h60v96z" fill="${D}"/><g fill="${A}"><path d="M160 92h14v14h-14zM184 92h14v14h-14zM160 118h14v14h-14zM184 144h14v14h-14zM268 132h12v12h-12zM66 134h12v12H66zM88 160h12v12H88zM20 254h14v14H20zM100 226h12v12h-12zM240 214h14v14h-14z"/></g>`,
    cup: `<ellipse cx="190" cy="262" rx="150" ry="18" fill="${B}"/><path d="M84 122h212l-22 106q-6 26-34 26h-100q-28 0-34-26z" fill="${C}"/><path d="M292 144q56-6 50 38t-68 42" fill="none" stroke="${C}" stroke-width="17"/><ellipse cx="190" cy="124" rx="106" ry="20" fill="${A}"/><ellipse cx="190" cy="126" rx="91" ry="14" fill="${D}"/><path d="M152 92q-18-22 0-42M190 86q-18-26 0-50M230 92q-18-22 0-42" stroke="${C}" stroke-width="6" fill="none" stroke-linecap="round" opacity=".7"/>`,
    beans: [[90, 90, 20], [210, 70, -30], [320, 120, 40], [130, 200, -50], [250, 190, 12], [350, 240, -24], [40, 250, 60]].map(([x, y, turn], i) => `<g transform="translate(${x} ${y}) rotate(${turn})"><ellipse rx="34" ry="50" fill="${i % 3 ? B : A}"/><path d="M-6-46q26 46 6 92" stroke="${i % 3 ? A : D}" stroke-width="6" fill="none"/></g>`).join(""),
    leaf: `<path d="M200 286V120" stroke="${C}" stroke-width="7"/><path d="M200 210q-116-4-124-112 110 2 124 112z" fill="${A}"/><path d="M200 172q6-104 118-118 8 108-118 118z" fill="${C}"/><path d="M200 262q-76 10-104-50 74-12 104 50zM200 250q22-66 98-58-14 66-98 58z" fill="${B}"/>`,
    bread: `<ellipse cx="200" cy="246" rx="158" ry="18" fill="${B}"/><path d="M58 208q-10-96 142-96t142 96q0 36-36 36H94q-36 0-36-36z" fill="${A}"/><path d="M118 136q22 26 12 58M176 122q22 30 12 66M236 122q22 30 12 66M292 142q16 24 8 48" stroke="${C}" stroke-width="13" fill="none" stroke-linecap="round"/>`,
    bottle: `<ellipse cx="200" cy="276" rx="110" ry="12" fill="${B}"/><path d="M176 30h48v62q34 20 34 62v98q0 22-22 22h-72q-22 0-22-22v-98q0-42 34-62z" fill="${D}"/><path d="M142 162h116v66H142z" fill="${C}"/><circle cx="200" cy="195" r="20" fill="${A}"/><path d="M172 22h56v24h-56z" fill="${A}"/>`,
    house: `<path d="M0 246h400v54H0z" fill="${B}"/><path d="M84 142h232v110H84z" fill="${C}"/><path d="M62 150L200 56l138 94z" fill="${D}"/><path d="M176 180h48v72h-48z" fill="${A}"/><path d="M108 172h42v38h-42zM250 172h42v38h-42z" fill="${B}"/>`,
    person: `<circle cx="200" cy="112" r="54" fill="${C}"/><path d="M142 108q-6-70 62-68t56 72q-20-34-54-34t-64 30z" fill="${D}"/><path d="M76 300q6-116 124-116t124 116z" fill="${A}"/>`,
    music: `<circle cx="200" cy="150" r="116" fill="${D}"/><g fill="none" stroke="${B}" stroke-width="3"><circle cx="200" cy="150" r="98"/><circle cx="200" cy="150" r="82"/><circle cx="200" cy="150" r="66"/></g><circle cx="200" cy="150" r="42" fill="${A}"/><circle cx="200" cy="150" r="8" fill="${C}"/>`,
    screen: `<rect x="62" y="52" width="276" height="186" rx="8" fill="${C}"/><path d="M62 60q0-8 8-8h260q8 0 8 8v20H62z" fill="${D}"/><path d="M86 104h92v12H86zM86 128h64v9H86zM86 148h74v9H86z" fill="${B}"/><path d="M200 210v-54h26v54zM240 210v-84h26v84zM280 210v-38h26v38z" fill="${A}"/>`,
    map: `<path d="M-10 90L150 60l100 50 160-40M60-10l30 160-50 160M240-10l-20 150 60 170" stroke="${C}" stroke-width="10" fill="none" opacity=".5"/><path d="M-10 230q110-40 200 0t220-20v100H-10z" fill="${B}"/><path d="M200 70a40 40 0 0 1 40 40q0 30-40 74-40-44-40-74a40 40 0 0 1 40-40z" fill="${A}"/><circle cx="200" cy="110" r="14" fill="${C}"/>`,
    waves: [0, 1, 2, 3, 4].map((i) => `<path d="M-20 ${90 + i * 46}q60-44 120 0t120 0 120 0 120 0V320H-20z" fill="${[C, A, B, D, B][i]}" opacity="${i === 4 ? 0.6 : 1}"/>`).join(""),
    stripes: [0, 1, 2, 3, 4, 5, 6].map((i) => `<path d="M${i * 80 - 120} 300L${i * 80 + 60} 0h34L${i * 80 - 86} 300z" fill="${[A, B, C][i % 3]}"/>`).join(""),
    shapes: `<circle cx="112" cy="150" r="82" fill="${A}"/><path d="M200 68h164v164H200z" fill="${B}"/><path d="M200 232a82 82 0 0 1 164 0z" fill="${C}"/><path d="M112 68v164A82 82 0 0 1 112 68z" fill="${D}"/>`,
  };

  /* One thing in the middle is shown whole; a landscape fills its place. */
  const THINGS = ["cup", "leaf", "bread", "bottle", "music", "screen", "shapes"];

  const NUMBER =/^(.*?)\s*(-?[\d.]+)$/;
  const chart = (el) => {
    const values = list(say(el, "values")).map((one) => NUMBER.exec(one)).filter(Boolean).map((found) => [found[1], Number(found[2])]);
    if (!values.length) return h("p", { class: "k-dim" }, "This chart has no values.");
    const unit = say(el, "unit") || "", most = Math.max(...values.map((v) => v[1]), 0) || 1, least = Math.min(...values.map((v) => v[1]), 0);
    const W = 640, H = 260, step = W / values.length, y = (v) => 30 + (1 - (v - least) / (most - least)) * (H - 66);
    const words = (text) => text.replace(/[&<>]/g, (c) => `&#${c.charCodeAt(0)};`);
    const x = (i) => step * (i + 0.5);
    const marks = values.map(([name, value], i) => {
      const at = say(el, "type") === "line"
        ? `<circle cx="${x(i)}" cy="${y(value)}" r="5" fill="var(--go)"/>`
        : `<rect x="${x(i) - step * 0.34}" y="${Math.min(y(value), y(0))}" width="${step * 0.68}" height="${Math.abs(y(0) - y(value))}" fill="var(--go)"/>`;
      return `${at}<text class="k-worth" x="${x(i)}" y="${y(Math.max(value, 0)) - 10}" text-anchor="middle">${value}${words(unit)}</text><text x="${x(i)}" y="${H - 8}" text-anchor="middle">${words(name)}</text>`;
    }).join("");
    const line = say(el, "type") === "line" ? `<polyline points="${values.map((v, i) => `${x(i)},${y(v[1])}`).join(" ")}" fill="none" stroke="var(--go)" stroke-width="3" stroke-linejoin="round"/>` : "";
    const box = h("div");
    box.innerHTML = `<svg viewBox="0 0 ${W} ${H}" role="img"><path d="M0 ${y(0)}H${W}" stroke="var(--line)"/>${line}${marks}</svg>`;
    box.firstChild.setAttribute("aria-label", values.map((v) => `${v[0]} ${v[1]}${unit}`).join(", "));
    return box.firstChild;
  };

  /* A design in a frame has its own board, with the outer one's colours. */
  const framed = (el, kind, top) => {
    const outer = boardOf(el), inner = h("k-board");
    for (const name of ["look", "main", "paper", "ink", "spark", "on"]) {
      const value = say(el, name) || (name !== "on" && outer && say(outer, name));
      if (value) inner.setAttribute(name, value);
    }
    inner.append(...el.childNodes);
    el.append(h("figure", { class: kind }, h("div", { class: "k-glass" }, top, inner), say(el, "name") && h("figcaption", {}, say(el, "name"))));
  };

  const EDGED = ["swiss", "product", "night", "luxury", "terminal"];
  const LIVELY = ["poster", "playful"];
  const cardGround = (el) => {
    const board = boardOf(el), look = (board && say(board, "look")) || "";
    const under = el.parentElement.closest(".k-ground"), on = (under && under.dataset.on) || "paper";
    if (say(el, "on")) return say(el, "on");
    if (EDGED.includes(look)) return on;
    const choice = LIVELY.includes(look) ? ["tint", "ink", "paper", "main"].filter((x) => x !== on) : [on === "tint" ? "paper" : "tint"];
    return choice[[...el.parentElement.children].indexOf(el) % choice.length];
  };

  /* In this order: a frame must hold its pieces before they look for their board. */
  const BUILD = {
    "k-board"(el) {
      el.dataset.k = `k${++count}`;
      paint(el);
      ground(el, say(el, "on"));
    },
    "k-phone"(el) { framed(el, "k-phone"); },
    "k-window"(el) { el.classList.add("k-window"); framed(el, "k-window", h("div", { class: "k-cap" }, say(el, "bar") || say(el, "name") || "")); },
    "k-boards"(el) {
      const boards = [...el.children].filter((child) => child.localName === "k-board");
      if (boards.length < 2) { boards.forEach((b) => b.classList.add("k-on")); return; }
      const tabs = choosing(boards.map((b, i) => say(b, "name") || `Design ${i + 1}`), boards, (board, on) => board.classList.toggle("k-on", on));
      el.prepend(h("div", { class: "k-switch", role: "tablist", "aria-label": "Designs" }, tabs));
    },
    "k-bar"(el) {
      part(el, "k-bar");
      const board = boardOf(el);
      const links = list(say(el, "links")).map((name) => h("a", { href: `#${board ? board.dataset.k : "k"}-${slug(name)}` }, name));
      el.prepend(h("span", { class: "k-brand" }, say(el, "brand")), links.length ? h("nav", {}, links) : "",
        say(el, "bag") ? h("span", { "aria-live": "polite" }, `${say(el, "bag")} `, h("b", { "data-bag": true }, "0")) : "", go(el, say(el, "action")) || "");
    },
    "k-hero"(el) {
      const art = picture(el);
      const layout = say(el, "layout") || (art ? "split" : "plain");
      part(el, "k-hero");
      el.dataset.layout = layout;
      const own = [...el.childNodes].filter((node) => node !== art);
      const buttons = [go(el, say(el, "action")), go(el, say(el, "second"), true)].filter(Boolean);
      const words = h("div", { class: "k-words" }, h("h1", {}, take(el) || ""), say(el, "text") && h("p", {}, say(el, "text")), own, buttons.length ? h("div", { class: "k-doing" }, buttons) : "");
      el.replaceChildren(words, ...(art ? [art] : []));
    },
    "k-part"(el) { part(el, "k-part"); el.prepend(head(el) || ""); },
    "k-cards"(el) {
      part(el, "k-part");
      const inside = [...el.childNodes];
      el.append(head(el) || "", h("div", { class: "k-cards", "data-layout": say(el, "layout") }, inside));
    },
    "k-card"(el) {
      ground(el, cardGround(el));
      el.classList.add("k-card");
      // On the main colour a picture on that same colour would have no edge.
      const under = el.parentElement.closest(".k-ground");
      if (under && under.dataset.on === "main") el.style.setProperty("--sky", "var(--main-sky)");
      const art = picture(el), title = take(el);
      const own = [...el.childNodes].filter((node) => node !== art);
      const end = [say(el, "price") && h("span", { class: "k-price" }, say(el, "price")), go(el, say(el, "action"), false, title)].filter(Boolean);
      el.replaceChildren(...(art ? [art] : []), h("div", { class: "k-in" }, title && h("h3", {}, title), say(el, "text") && h("p", { class: "k-dim" }, say(el, "text")), own, end.length ? h("div", { class: "k-end" }, end) : ""));
    },
    "k-list"(el) {
      part(el, "k-part");
      const inside = [...el.childNodes];
      el.append(head(el) || "", h("div", { class: "k-list" }, inside));
    },
    "k-item"(el) {
      const title = take(el), own = [...el.childNodes];
      el.append(h("div", { class: "k-item" }, h("div", {}, h("h3", {}, title || ""), say(el, "text") && h("p", { class: "k-dim" }, say(el, "text")), own),
        h("div", { class: "k-end" }, say(el, "price") && h("span", { class: "k-price" }, say(el, "price")), go(el, say(el, "action"), true, title))));
    },
    "k-prices"(el) {
      part(el, "k-part");
      const inside = [...el.childNodes];
      el.append(head(el) || "", h("div", { class: "k-prices" }, inside));
    },
    "k-plan"(el) {
      const under = el.parentElement.closest(".k-ground");
      ground(el, say(el, "on") || (has(el, "best") ? (under && under.dataset.on === "main" ? "paper" : "main") : under && under.dataset.on));
      const title = take(el), own = [...el.childNodes];
      el.classList.add("k-plan");
      el.replaceChildren(h("h3", { class: "k-title" }, title || ""), h("p", { class: "k-sum" }, say(el, "price") || "", say(el, "per") && h("small", {}, say(el, "per"))),
        say(el, "text") && h("p", { class: "k-dim" }, say(el, "text")) || "", h("ul", {}, list(say(el, "has")).map((one) => h("li", {}, one))), ...own, go(el, say(el, "action"), !has(el, "best"), title) || "");
    },
    "k-stats"(el) {
      part(el, "k-part");
      const inside = [...el.childNodes];
      el.append(head(el) || "", h("div", { class: "k-stats" }, inside));
    },
    "k-stat"(el) { el.classList.add("k-stat"); el.prepend(h("b", {}, say(el, "value") || ""), h("span", {}, say(el, "text") || "")); },
    "k-quote"(el) {
      part(el, "k-part");
      const said = [...el.childNodes];
      el.append(h("figure", { class: "k-quote" }, h("blockquote", {}, said), say(el, "by") && h("figcaption", {}, say(el, "by"))));
    },
    "k-form"(el) {
      part(el, "k-part");
      const fields = [...el.childNodes], note = h("p", { class: "k-said", role: "status" });
      const form = h("form", { class: "k-form", novalidate: true }, fields, h("div", {}, h("button", { class: "k-go" }, say(el, "action") || "Send")), note);
      form.addEventListener("submit", (e) => {
        e.preventDefault();
        const empty = [...form.querySelectorAll("[data-needed]")].find((field) => !field.value.trim());
        if (empty) { note.textContent = `Please fill in: ${empty.dataset.needed}`; empty.focus(); return; }
        el.dispatchEvent(new CustomEvent("act", { bubbles: true, detail: { title: "form", values: Object.fromEntries(new FormData(form)) } }));
        form.replaceChildren(h("p", { class: "k-said", role: "status" }, say(el, "done") || "Thank you. We have your message."));
      });
      el.append(head(el) || "", form);
    },
    "k-field"(el) {
      const label = say(el, "label") || "", kind = say(el, "type") || "text", needed = has(el, "needed") ? label : undefined;
      const about = { name: slug(label), placeholder: say(el, "hint"), "data-needed": needed };
      const input = say(el, "options") ? h("select", about, list(say(el, "options")).map((one) => h("option", {}, one)))
        : kind === "long" ? h("textarea", { ...about, rows: 4 }) : h("input", { ...about, type: kind });
      if (say(el, "value")) input.value = say(el, "value");
      el.append(h("label", { class: "k-field" }, label, input));
    },
    "k-faq"(el) {
      part(el, "k-part");
      const inside = [...el.childNodes];
      el.append(head(el) || "", h("div", { class: "k-faq" }, inside));
    },
    "k-tabs"(el) {
      part(el, "k-part");
      const panes = [...el.children], top = head(el);
      const tabs = choosing(panes.map((pane, i) => say(pane, "tab") || `${i + 1}`), panes, (pane, on) => { pane.hidden = !on; pane.style.display = on ? "" : "none"; });
      el.prepend(top || "", h("div", { role: "tablist" }, tabs));
      el.classList.add("k-tabs");
    },
    "k-footer"(el) {
      part(el, "k-foot");
      el.prepend(h("b", {}, say(el, "brand") || ""), ...list(say(el, "facts")).map((one) => h("span", {}, one)));
    },
    "k-row"(el) { part(el, "k-part"); const inside = [...el.childNodes]; el.append(head(el) || "", h("div", { class: "k-row" }, inside)); },
    "k-chart"(el) { part(el, "k-part"); el.classList.add("k-chart"); el.append(head(el) || "", chart(el)); },
    "k-art"(el) {
      if (el.querySelector("svg")) return;
      const asked = (say(el, "of") || "").toLowerCase(), name = SCENES[asked] ? asked : "shapes";
      el.innerHTML = `<svg viewBox="0 0 400 300" preserveAspectRatio="xMidYMid ${THINGS.includes(name) ? "meet" : "slice"}" aria-hidden="true">${SCENES[name]}</svg>`;
    },
    "k-arrow"(el) {
      const from = document.querySelector(say(el, "from")), to = document.querySelector(say(el, "to"));
      const home = from && from.parentElement.closest("section, .k-ground");
      if (!from || !to || !home) return;
      home.style.position = "relative";
      const box = h("div");
      box.innerHTML = `<svg class="k-arrows" width="1" height="1" aria-hidden="true"><path/><path class="k-tip" d="M0 0L-11 -6V6z"/><text></text></svg>`;
      const svg = box.firstChild, [line, tip, words] = svg.children;
      words.textContent = el.textContent.trim();
      home.append(svg);
      const draw = () => {
        const o = home.getBoundingClientRect(), a = from.getBoundingClientRect(), b = to.getBoundingClientRect();
        const across = b.left >= a.right || a.left >= b.right, on = across ? b.left >= a.right : b.top >= a.top;
        const p = across ? [on ? a.right : a.left, a.top + a.height / 2] : [a.left + a.width / 2, on ? a.bottom : a.top];
        const q = across ? [on ? b.left : b.right, b.top + b.height / 2] : [b.left + b.width / 2, on ? b.top : b.bottom];
        const [x, y, u, v] = [p[0] - o.left, p[1] - o.top, q[0] - o.left, q[1] - o.top], m = across ? (x + u) / 2 : (y + v) / 2;
        line.setAttribute("d", across ? `M${x} ${y}C${m} ${y} ${m} ${v} ${u} ${v}` : `M${x} ${y}C${x} ${m} ${u} ${m} ${u} ${v}`);
        tip.setAttribute("transform", `translate(${u} ${v}) rotate(${across ? (on ? 0 : 180) : on ? 90 : -90})`);
        words.setAttribute("x", (x + u) / 2);
        words.setAttribute("y", (y + v) / 2 - 8);
      };
      new ResizeObserver(draw).observe(home);
      draw();
    },
  };

  let built = false;
  const waiting = [];
  window.kit = {
    /* Run once every piece is there. */
    ready(then) { built ? then() : waiting.push(then); },
    pictures: Object.keys(SCENES),
  };
  document.addEventListener("DOMContentLoaded", () => {
    for (const [name, build] of Object.entries(BUILD)) {
      customElements.define(name, class extends HTMLElement {
        connectedCallback() {
          if (this.dataset.built) return;
          this.dataset.built = "1";
          build(this);
        }
      });
    }
    built = true;
    waiting.forEach((then) => then());
  });
})();
