/* The scroll bar of a design: it lies over the content like the window's own
   and takes no column from it. One bar, for whatever scrolls under the pointer. */
(() => {
  const bar = document.createElement("div");
  bar.dataset.auroraBar = ""; // left out of the agent's pictures (canvas_camera.rs)
  const look = (over) => {
    bar.style.cssText = `all:initial;position:fixed;z-index:2147483647;width:6px;border-radius:3px;background:rgba(128,128,128,${over ? 0.85 : 0.6});display:none`;
  };
  look(false);
  let box = null, held = null;
  const tall = (el) => el && el.scrollHeight > el.clientHeight + 1 && el.clientHeight > 40;
  const scrolls = (el) => tall(el) && (el === document.scrollingElement || /auto|scroll/.test(getComputedStyle(el).overflowY));
  const under = (el) => {
    for (; el && el !== document; el = el.parentElement) if (el.nodeType === 1 && scrolls(el)) return el;
    return scrolls(document.scrollingElement) ? document.scrollingElement : null;
  };
  const room = () => {
    const whole = box === document.scrollingElement;
    const at = whole ? { top: 0, right: innerWidth, height: innerHeight } : box.getBoundingClientRect();
    const size = Math.max(36, (at.height * box.clientHeight) / box.scrollHeight - 4);
    return { at, size, way: at.height - 4 - size, far: box.scrollHeight - box.clientHeight };
  };
  const draw = () => {
    if (!box || !box.isConnected || !tall(box)) { bar.style.display = "none"; return; }
    const { at, size, way, far } = room();
    bar.style.display = "block";
    bar.style.left = `${at.right - 8}px`;
    bar.style.height = `${size}px`;
    bar.style.top = `${at.top + 2 + way * (box.scrollTop / far)}px`;
  };
  const follow = (el) => {
    const next = under(el);
    if (next !== box) box = next;
    draw();
  };
  addEventListener("scroll", (e) => { if (!held) follow(e.target === document ? document.scrollingElement : e.target); }, { capture: true, passive: true });
  addEventListener("pointermove", (e) => {
    if (held) {
      const { way, far } = room();
      box.scrollTo({ top: held.from + ((e.clientY - held.y) * far) / way, behavior: "instant" });
      draw();
    } else if (e.target !== bar) follow(e.target);
  }, { capture: true, passive: true });
  bar.addEventListener("pointerdown", (e) => {
    held = { y: e.clientY, from: box.scrollTop };
    bar.setPointerCapture(e.pointerId);
    e.preventDefault();
  });
  bar.addEventListener("lostpointercapture", () => { held = null; look(false); draw(); });
  bar.addEventListener("pointerenter", () => { look(true); draw(); });
  bar.addEventListener("pointerleave", () => { if (!held) { look(false); draw(); } });
  /* Before anything is touched: the largest part that scrolls. */
  const first = () => {
    if (!bar.isConnected) document.documentElement.append(bar);
    if (box && box.isConnected && tall(box) && box.checkVisibility()) { draw(); return; }
    follow(document.elementFromPoint(innerWidth / 2, innerHeight * 0.6));
  };
  addEventListener("load", () => {
    first();
    new ResizeObserver(first).observe(document.documentElement);
  });
  addEventListener("click", () => requestAnimationFrame(first));
})();
