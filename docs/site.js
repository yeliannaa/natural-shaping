(() => {
  'use strict';
  const all = (root, selector) => Array.from(root.querySelectorAll(selector));

  for (const img of all(document, 'img[srcset]')) {
    const useOriginal = () => img.removeAttribute('srcset');
    if (img.complete && !img.naturalWidth) useOriginal();
    else img.addEventListener('error', useOriginal, {once: true});
  }

  // Native links remain usable when enhancement or an image download fails.
  if ('HTMLDialogElement' in window && HTMLDialogElement.prototype.showModal) {
    const viewer = document.createElement('dialog');
    viewer.className = 'viewer';
    viewer.setAttribute('aria-labelledby', 'photo-title');
    viewer.innerHTML = `
      <div class="viewer-bar">
        <p id="photo-title" aria-live="polite"></p>
        <button type="button" data-swap title="方向键 ← 看左图，→ 看右图" hidden>对照</button>
        <button type="button" data-scale aria-pressed="false">原尺寸</button>
        <button type="button" data-close autofocus>关闭</button>
      </div>
      <div class="viewer-shell" tabindex="0"><img alt=""><a data-retry hidden>加载失败，打开图片重试 ↗</a></div>`;
    document.body.append(viewer);
    const shell = viewer.querySelector('.viewer-shell');
    const photo = shell.querySelector('img');
    const title = viewer.querySelector('p');
    const scale = viewer.querySelector('[data-scale]');
    const swap = viewer.querySelector('[data-swap]');
    const failed = viewer.querySelector('[data-retry]');
    let opener, views, active;
    const focusPoint = (x, y) => {
      // Keep the point the visitor chose, including when contain adds margins.
      const rect = photo.getBoundingClientRect();
      const ratio = Math.min(rect.width / photo.naturalWidth, rect.height / photo.naturalHeight);
      const unit = (pos, center, size) => Math.min(1, Math.max(0, .5 + (pos - center) / (size * ratio)));
      return [unit(x, rect.left + rect.width / 2, photo.naturalWidth),
              unit(y, rect.top + rect.height / 2, photo.naturalHeight)];
    };
    const center = ([x, y]) => {
      shell.scrollLeft = photo.offsetLeft + x * photo.width - shell.clientWidth / 2;
      shell.scrollTop = photo.offsetTop + y * photo.height - shell.clientHeight / 2;
    };
    const fit = (full, focus = [.5, .5]) => {
      shell.classList.toggle('full', full);
      scale.textContent = full ? '适应窗口' : '原尺寸';
      scale.setAttribute('aria-pressed', String(full));
      if (full) center(focus);
      else shell.scrollTo(0, 0);
    };
    function select(index) {
      const item = views[index];
      const full = shell.classList.contains('full');
      const focus = full && photo.naturalWidth
        ? [(shell.scrollLeft + shell.clientWidth / 2 - photo.offsetLeft) / photo.width,
           (shell.scrollTop + shell.clientHeight / 2 - photo.offsetTop) / photo.height]
        : [.5, .5];
      active = index;
      const preview = item.querySelector('img');
      title.textContent = photo.alt = preview?.alt || item.textContent.trim();
      swap.hidden = views.length !== 2;
      if (!swap.hidden) {
        const other = views[1 - index];
        swap.textContent = '看' + other.querySelector('.tag').textContent;
        // Preserve relative position only for the same framing ratio. Never stretch or align by face.
        const next = other.querySelector('img');
        const aspect = img => img.getAttribute('width') / img.getAttribute('height');
        if (Math.abs(aspect(preview) / aspect(next) - 1) > .002) {
          focus[0] = focus[1] = .5;
          title.textContent += ' · 画幅不同';
        }
      }
      failed.hidden = true;
      scale.disabled = true;
      photo.hidden = false;
      photo.onload = () => {
        scale.disabled = false;
        if (full) center(focus);
      };
      photo.onerror = () => {
        photo.hidden = true;
        failed.href = item.href;
        failed.hidden = false;
      };
      photo.src = item.href;
    }
    function toggle(event) {
      if (scale.disabled) return;
      const full = !shell.classList.contains('full');
      fit(full, full && event.currentTarget === photo ? focusPoint(event.clientX, event.clientY) : undefined);
    }
    photo.onclick = scale.onclick = toggle;
    swap.onclick = () => select(1 - active);
    viewer.addEventListener('keydown', event => {
      if (swap.hidden || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      if (event.key === 'ArrowLeft' || event.key === 'ArrowRight') {
        event.preventDefault();
        const index = event.key === 'ArrowLeft' ? 0 : 1;
        if (index !== active) select(index);
      }
    });
    viewer.querySelector('[data-close]').onclick = () => viewer.close();
    viewer.addEventListener('click', event => {
      if (event.target === viewer) viewer.close();
    });
    viewer.addEventListener('close', () => {
      document.body.classList.remove('zooming');
      photo.onload = photo.onerror = null;
      photo.removeAttribute('src');
      opener?.focus({preventScroll: true});
    });
    document.addEventListener('click', event => {
      const trigger = event.target.closest('a[data-zoom]');
      if (!trigger || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
      const preview = trigger.querySelector('img');
      if (preview && preview.complete && !preview.naturalWidth) return;
      event.preventDefault();
      opener = trigger;
      const pair = trigger.closest('.hero-pair, .shots, .frames');
      views = pair ? all(pair, 'a.view[data-zoom]') : [trigger];
      fit(false);
      select(views.indexOf(trigger));
      viewer.showModal();
      document.body.classList.add('zooming');
    });
  }

  // Each link also works as a jump to a complete article without JavaScript.
  all(document, '[data-switch]').forEach(section => {
    const links = all(section, '[data-choice]');
    const panels = all(section, '[data-panel]');
    const hashes = panels.map(panel => '#' + panel.id);
    if (!panels.length || links.length !== panels.length ||
        links.some(link => !hashes.includes(link.hash))) return;
    const show = hash => {
      links.forEach(link => {
        if (link.hash === hash) link.setAttribute('aria-current', 'true');
        else link.removeAttribute('aria-current');
      });
      panels.forEach(panel => { panel.hidden = '#' + panel.id !== hash; });
    };
    const followHash = () => {
      if (hashes.includes(location.hash)) {
        show(location.hash);
        section.scrollIntoView({block: 'start'});
      }
    };
    show(hashes.includes(location.hash) ? location.hash : links[0].hash);
    if (hashes.includes(location.hash)) requestAnimationFrame(followHash);
    window.addEventListener('hashchange', followHash);
    links.forEach(link => {
      link.setAttribute('aria-controls', link.hash.slice(1));
      link.addEventListener('click', event => {
        if (event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
        event.preventDefault();
        show(link.hash);
        try { history.replaceState(null, '', link.hash); } catch { /* Embedded preview. */ }
        const panel = panels.find(item => !item.hidden);
        if (section.id === 'flow' && matchMedia('(max-width: 900px)').matches) {
          panel.scrollIntoView({block: 'nearest'});
        } else if (section.getBoundingClientRect().top < 0) {
          section.scrollIntoView({block: 'start'});
        }
      });
    });
  });

  all(document, '[data-gallery]').forEach(gallery => {
    const buttons = all(gallery, '[data-pick]');
    const slides = all(gallery, '[data-sample]');
    const count = gallery.querySelector('[data-counter]');
    const pad = n => String(n).padStart(2, '0');
    function show(index) {
      buttons.forEach((button, i) => button.setAttribute('aria-pressed', String(i === index)));
      slides.forEach((slide, i) => { slide.hidden = i !== index; });
      if (count) count.textContent = pad(index + 1) + ' / ' + pad(slides.length);
    }
    buttons.forEach((button, index) => { button.onclick = () => show(index); });
    gallery.querySelector('[data-picker]').hidden = false;
    show(0);
  });

  all(document, '[data-pair]').forEach(pair => {
    const controls = pair.querySelector('.pair-controls');
    if (!controls) return;
    const buttons = all(controls, 'button');
    const [before, after] = all(pair, '.view');
    buttons.forEach(button => {
      button.onclick = () => {
        pair.dataset.view = button.dataset.view;
        before.hidden = pair.dataset.view === 'after';
        after.hidden = pair.dataset.view === 'before';
        buttons.forEach(b => b.setAttribute('aria-pressed', String(b === button)));
      };
    });
    controls.hidden = false;
  });

  all(document, '[data-flip]').forEach(figure => {
    if (!('decode' in HTMLImageElement.prototype)) return;
    figure.classList.add('enhanced');
    const buttons = figure.querySelector('button');
    const status = figure.querySelector('[role=status]');
    const [before, after] = all(figure, '.view');
    function show(original) {
      before.hidden = !original;
      after.hidden = original;
      status.textContent = original ? '修前' : '修后';
      buttons.setAttribute('aria-pressed', String(original));
      buttons.title = original ? '查看成片' : '查看修前';
    }
    // Start loading only close to the viewport. Until then, both links are visible.
    function activate() {
      const imgs = all(figure, 'img');
      imgs.forEach(img => { img.loading = 'eager'; });
      Promise.all(imgs.map(async img => {
        // A failed srcset rejects the first decode even if the full image is already loading.
        const hasPreview = img.hasAttribute('srcset');
        try {
          await img.decode();
        } catch (error) {
          if (!hasPreview) throw error;
          img.removeAttribute('srcset');
          await img.decode();
        }
      })).then(() => {
        buttons.hidden = false;
        buttons.onclick = () => show(before.hidden);
        show(false);
      }).catch(() => {
        status.textContent = '图片未能加载，点击图片区域可重试。';
      });
    }
    if (!('IntersectionObserver' in window)) return activate();
    const observer = new IntersectionObserver(([item]) => {
      if (!item.isIntersecting) return;
      observer.disconnect();
      activate();
    }, {rootMargin:'500px'});
    observer.observe(figure);
  });

  all(document, '[data-copy]').forEach(button => {
    const source = document.getElementById(button.dataset.copy);
    if (!source) return;
    const status = button.parentElement.querySelector('[role=status]');
    button.hidden = false;
    let timer;
    button.onclick = async () => {
      clearTimeout(timer);
      try {
        await navigator.clipboard.writeText(source.textContent.trim());
        status.textContent = '已复制';
      } catch {
        const range = document.createRange();
        range.selectNodeContents(source);
        const selection = getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
        status.textContent = '已选中，请手动复制';
      }
      timer = setTimeout(() => { status.textContent = ''; }, 4200);
    };
  });
})();
