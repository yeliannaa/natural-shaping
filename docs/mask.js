/* Numerical example from photocraft/tests/test_highp.py.
   Paint the mask, and separately compare the two RGB values with the composite. */
(() => {
  'use strict';
  const lab = document.querySelector('[data-lab]');
  const canvas = lab.querySelector('canvas');
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  const width = lab.querySelector('#width');
  const feather = lab.querySelector('#feather');
  const lock = lab.querySelector('#lock');
  const base = [20, 40, 60];
  const candidate = [70, 70, 80];
  const frame = ctx.createImageData(canvas.width, canvas.height);
  const format = new Intl.NumberFormat('en-US');

  // Match Python round() at exact halves, e.g. 255 * 0.5 / 3.
  function level(distance, radius) {
    if (distance === 0) return 0;
    if (radius === 0 || distance > radius) return 255;
    const v = 255 * ((distance - 0.5) / radius);
    const lower = Math.floor(v);
    return v - lower === 0.5 ? lower + lower % 2 : Math.round(v);
  }
  function render() {
    const composite = lab.dataset.layer === 'result';
    const edge = width.valueAsNumber;
    const radius = feather.valueAsNumber;
    let raw = 0, outside = 0, inside = 0, transition = 0;
    for (let y = 0; y < canvas.height; y++) {
      for (let x = 0; x < canvas.width; x++) {
        const keep = x >= edge || (lock.checked && x < 20 && y < 20);
        // Distance to the closest excluded pixel in either rectangle.
        const corner = Math.max(0, x - 19) + Math.max(0, y - 19);
        const distance = Math.min(edge - x, lock.checked ? corner : Infinity);
        const weight = level(Math.max(0, distance), radius);
        const k = (y * canvas.width + x) * 4;
        let changed = false;
        for (let c = 0; c < 3; c++) {
          const value = Math.round((candidate[c] * weight + base[c] * (255 - weight)) / 255);
          if (value !== base[c]) changed = true;
          frame.data[k + c] = composite ? value : weight;
        }
        frame.data[k + 3] = 255;
        if (keep) {
          if (base.some((v, c) => candidate[c] !== v)) raw++;
          if (changed) outside++;
        } else {
          inside++;
          if (weight < 255) transition++;
        }
      }
    }
    ctx.putImageData(frame, 0, 0);
    lab.querySelector('output[for=width]').textContent = edge + ' px';
    lab.querySelector('output[for=feather]').textContent = radius + ' px';
    lab.querySelector('[data-raw]').textContent = format.format(raw);
    lab.querySelector('[data-final]').textContent = format.format(outside);
    lab.querySelector('[data-zone]').textContent =
      '区内 ' + format.format(inside) + ' 个像素，其中 ' + format.format(transition) + ' 个参与过渡。';
  }
  function selectLayer(layer) {
    lab.dataset.layer = layer;
    for (const button of lab.querySelectorAll('button[data-layer]')) {
      button.setAttribute('aria-pressed', String(button.dataset.layer === layer));
    }
    canvas.setAttribute('aria-label', layer === 'mask'
      ? '当前蒙版。亮处采用候选，暗处保留底图'
      : '实际合成。深蓝是底图，灰色来自候选');
    render();
  }
  for (const button of lab.querySelectorAll('button[data-layer]')) {
    button.onclick = () => selectLayer(button.dataset.layer);
  }
  lab.querySelector('[data-reset]').onclick = () => {
    for (const node of [width, feather]) node.value = node.defaultValue;
    lock.checked = lock.defaultChecked;
    selectLayer('mask');
  };
  lab.addEventListener('input', render);
  selectLayer('mask');
  document.querySelector('.lab-fallback').hidden = true;
  lab.hidden = false;
})();
