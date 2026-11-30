// Hover and focus tips for icon buttons ([data-tip], placement in [data-tip-pos]).
// One floating element, not a pseudo-element of the button, so that (WCAG 1.4.13):
//  - it can be hovered: the pointer may move onto it and it stays;
//  - it can be dismissed with Esc;
//  - a click that lands on it does nothing, instead of pressing the button it belongs to
//    (a tip lying over the next button must never trigger a copy).
const SHOW_DELAY = 450;
const HIDE_GRACE = 160;
const GAP = 6;

export function installTips(): void {
  const tip = document.createElement("div");
  tip.className = "tip";
  tip.setAttribute("aria-hidden", "true"); // the buttons carry the same text as their accessible name
  tip.hidden = true;
  document.body.appendChild(tip);

  let owner: HTMLElement | null = null;
  let showTimer: ReturnType<typeof setTimeout> | undefined;
  let hideTimer: ReturnType<typeof setTimeout> | undefined;

  function place(el: HTMLElement) {
    const r = el.getBoundingClientRect();
    const t = tip.getBoundingClientRect();
    const pos = el.dataset.tipPos ?? "below";
    let x: number;
    let y: number;
    if (pos === "side") {
      x = r.left - GAP - t.width;
      y = r.top + r.height / 2 - t.height / 2;
    } else if (pos === "up") {
      x = r.right - t.width;
      y = r.top - GAP - t.height;
    } else if (pos === "left") {
      x = r.right - t.width;
      y = r.bottom + GAP;
    } else {
      x = r.left + r.width / 2 - t.width / 2;
      y = r.bottom + GAP;
    }
    x = Math.max(4, Math.min(x, window.innerWidth - t.width - 4));
    y = Math.max(4, Math.min(y, window.innerHeight - t.height - 4));
    tip.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`;
  }

  function show(el: HTMLElement, now = false) {
    clearTimeout(hideTimer);
    clearTimeout(showTimer);
    const go = () => {
      const text = el.dataset.tip;
      if (!text || !el.isConnected) return;
      owner = el;
      tip.textContent = text;
      tip.hidden = false;
      place(el);
    };
    if (now || (owner && !tip.hidden)) go();
    else showTimer = setTimeout(go, SHOW_DELAY);
  }

  function hide(now = false) {
    clearTimeout(showTimer);
    clearTimeout(hideTimer);
    const go = () => {
      tip.hidden = true;
      owner = null;
    };
    if (now) go();
    else hideTimer = setTimeout(go, HIDE_GRACE);
  }

  document.addEventListener("pointerover", (e) => {
    const el = (e.target as HTMLElement).closest?.<HTMLElement>("[data-tip]");
    if (el) show(el);
    else if ((e.target as HTMLElement) === tip) clearTimeout(hideTimer);
  });
  document.addEventListener("pointerout", (e) => {
    const to = e.relatedTarget as HTMLElement | null;
    if (to === tip || (owner && to && owner.contains(to))) return;
    hide();
  });
  tip.addEventListener("pointerleave", (e) => {
    if (owner && owner.contains(e.relatedTarget as Node)) return;
    hide();
  });
  // a click on the tip is swallowed: it belongs to no control
  tip.addEventListener("click", (e) => e.stopPropagation());
  document.addEventListener("focusin", (e) => {
    const el = (e.target as HTMLElement).closest?.<HTMLElement>("[data-tip]");
    if (el && el.matches(":focus-visible")) show(el, true);
    else hide(true);
  });
  document.addEventListener("focusout", () => hide(true));
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !tip.hidden) hide(true);
  });
  window.addEventListener("pointerdown", (e) => {
    if (e.target !== tip) hide(true);
  });
  window.addEventListener("scroll", () => hide(true), true);
  // tip text that changes while shown ("Копировать" → "Скопировано")
  new MutationObserver(() => {
    if (owner && !tip.hidden) {
      if (!owner.isConnected) return hide(true);
      tip.textContent = owner.dataset.tip ?? "";
      place(owner);
    }
  }).observe(document.body, { subtree: true, attributes: true, attributeFilter: ["data-tip"] });
}
