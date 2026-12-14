"use strict";

document.querySelectorAll(".study-view").forEach(view => {
  const toggle = view.querySelector("button");
  const link = view.querySelector(".study-picture");
  const [after, before] = link.querySelectorAll("img");
  const status = view.querySelector(".study-status");

  function display(showBefore) {
    const current = showBefore ? before : after;
    before.hidden = !showBefore;
    after.hidden = showBefore;
    link.href = current.src;
    link.dataset.caption = current.alt;
    status.textContent = showBefore ? before.dataset.label : after.dataset.label;
    toggle.setAttribute("aria-pressed", String(showBefore));
  }

  toggle.addEventListener("click", () => display(before.hidden));
  function ready() {
    if (after.naturalWidth && !before.naturalWidth && before.loading === "lazy") {
      before.loading = "eager";
    }
    if (before.naturalWidth && after.naturalWidth) toggle.disabled = false;
  }
  function fallback() {
    toggle.hidden = true;
    status.textContent = "图片未能完整加载，请打开下方的文件链接。";
  }
  toggle.hidden = false;
  for (const image of [after, before]) {
    image.addEventListener("load", ready);
    image.addEventListener("error", fallback);
    if (image.complete && !image.naturalWidth) fallback();
  }
  ready();
});
