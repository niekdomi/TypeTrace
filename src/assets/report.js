/**
 * Tooltips for any element carrying a `data-tip` attribute.
 *
 * A single delegated listener covers every chart, so the number of marks on
 * the page does not affect the number of listeners.
 */
(() => {
  "use strict";

  const tooltip = document.getElementById("tooltip");
  if (!tooltip) {
    return;
  }

  const OFFSET = 12;
  let active = null;

  const place = (target, point) => {
    const box = target.getBoundingClientRect();
    const tip = tooltip.getBoundingClientRect();
    const anchorX = point ? point.clientX : box.left + box.width / 2;

    const x = Math.min(
      Math.max(OFFSET, anchorX - tip.width / 2),
      window.innerWidth - tip.width - OFFSET,
    );
    const above = box.top - tip.height - OFFSET;
    const y = above < OFFSET ? box.bottom + OFFSET : above;

    tooltip.style.translate = `${Math.round(x)}px ${Math.round(y)}px`;
  };

  const show = (target, point) => {
    const text = target.dataset.tip;
    if (!text) {
      return;
    }

    active = target;
    tooltip.textContent = text;
    tooltip.hidden = false;
    place(target, point);
    tooltip.dataset.visible = "true";
  };

  const hide = () => {
    active = null;
    delete tooltip.dataset.visible;
    tooltip.hidden = true;
  };

  const targetOf = (event) => event.target.closest("[data-tip]");

  document.addEventListener("pointermove", (event) => {
    const target = targetOf(event);
    if (target) {
      show(target, event);
    } else if (active) {
      hide();
    }
  });

  document.addEventListener("pointerleave", hide);

  document.addEventListener("focusin", (event) => {
    const target = targetOf(event);
    if (target) {
      show(target, null);
    } else {
      hide();
    }
  });

  document.addEventListener("focusout", hide);

  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      hide();
    }
  });

  window.addEventListener("scroll", hide, { passive: true });
})();
