/* Motion and drawer gestures. Everything here moves things that are already in their final
   place, so each screen settles into exactly what the design draws. Loaded after shell.js. */
(() => {
  const root = document.documentElement;
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const OUT = 'cubic-bezier(.16,1,.3,1)', SETTLE = 'cubic-bezier(.24,1.2,.38,1)';
  const canvas = () => document.querySelector('[data-canvas-width]');
  const scale = () => canvas().getBoundingClientRect().width / 390 || 1;
  const ours = (n) => n.nodeType === 1 && n.classList.contains('mo-ghost');
  const openSheet = () => [...document.querySelectorAll('.sheet')].find((n) => n.style.visibility === 'visible');

  // Child boxes, seen through the runtime's display: contents wrappers
  const kids = (n) => [...n.children].flatMap((c) => ours(c) ? [] : getComputedStyle(c).display === 'contents' ? kids(c) : [c]);

  /* ---------- Drawers: drag from anywhere, follow the finger, close on distance or a flick ---------- */

  const SLOP = 6, FAR = 90, FLICK = 0.45; // Design units, and units per millisecond
  let drag = null;

  // The design's own detector only hears part of the header. This one replaces it.
  addEventListener('pointerdown', (e) => { if (e.target.closest('.sheet')) e.stopPropagation(); }, true);

  const place = (d, y) => {
    d.y = y;
    d.sheet.style.transition = 'none';
    d.sheet.style.transform = 'translateY(' + y + 'px)';
    if (d.scrim) {
      d.scrim.style.transition = 'none';
      d.scrim.style.opacity = String(1 - Math.max(0, Math.min(1, y / d.height)) * 0.8);
    }
  };
  const release = (close) => {
    const d = drag;
    drag = null;
    if (!d || !d.on) return;
    d.sheet.style.transition = '';
    if (d.scrim) d.scrim.style.transition = '';
    d.sheet.getBoundingClientRect(); // Start the settle from where the finger left it
    if (close) {
      if (d.sheet.contains(document.activeElement)) document.activeElement.blur();
      d.sheet.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
      if (d.sheet.style.visibility !== 'visible') return;
    }
    d.sheet.style.transform = 'translateY(0px)';
    if (d.scrim) d.scrim.style.opacity = '1';
  };
  const finger = (e) => [...e.changedTouches].find((t) => drag && t.identifier === drag.id);

  addEventListener('touchstart', (e) => {
    if (drag) return;
    const sheet = e.target.closest('.sheet'), t = e.changedTouches[0];
    if (!sheet || sheet.style.visibility !== 'visible') return;
    const before = sheet.previousElementSibling;
    drag = { sheet, id: t.identifier, x: t.clientX, from: t.clientY, k: scale(), on: false, y: 0, trail: [],
      list: e.target.closest('.list'), scrim: before && before.classList.contains('fade') ? before : null };
  }, { passive: true });

  addEventListener('touchmove', (e) => {
    const t = finger(e), d = drag;
    if (!t) return;
    const dx = (t.clientX - d.x) / d.k, dy = (t.clientY - d.from) / d.k;
    if (!d.on) {
      if (Math.hypot(dx, dy) < SLOP) return;
      // Sideways, or scrolling a list inside the drawer, is not a drawer drag
      if (Math.abs(dx) > Math.abs(dy) || (d.list && d.list.scrollHeight > d.list.clientHeight && (dy < 0 || d.list.scrollTop > 0))) { drag = null; return; }
      d.on = true;
      d.height = d.sheet.offsetHeight + 16;
      d.base = new DOMMatrix(getComputedStyle(d.sheet).transform).m42; // Catch it mid-flight
      d.from = t.clientY;
    }
    if (e.cancelable) e.preventDefault();
    const y = d.base + (t.clientY - d.from) / d.k;
    d.trail.push([e.timeStamp, y]);
    while (d.trail.length > 2 && e.timeStamp - d.trail[0][0] > 80) d.trail.shift();
    place(d, y < 0 ? -12 * (1 - Math.exp(y / 60)) : y); // Gives a little when pulled up
  }, { passive: false });

  addEventListener('touchend', (e) => {
    if (!finger(e)) return;
    const d = drag, a = d.trail[0], z = d.trail[d.trail.length - 1];
    // A finger that stopped before lifting is not a flick
    const speed = a && z[0] > a[0] && e.timeStamp - z[0] < 60 ? (z[1] - a[1]) / (z[0] - a[0]) : 0;
    release(speed > FLICK || (d.y > FAR && speed > -0.1));
  }, { passive: true });
  addEventListener('touchcancel', (e) => { if (finger(e)) release(false); }, { passive: true });

  /* ---------- Messages: rise from the composer, and typing dots that grow into the reply ---------- */

  let chat = { who: '', rows: 0, last: null, top: 0, dots: null };
  const rowOf = (b) => b.parentElement.parentElement;
  const log = () => document.querySelector('[role=log]');
  const at = (el, n) => n.offsetTop - el.scrollTop;

  const readChat = (el) => {
    const section = el.closest('section'), rows = [...el.querySelectorAll('.bub')].map(rowOf);
    const dot = el.querySelector('.dot'), dots = dot && dot.parentElement, last = rows[rows.length - 1] || null;
    return { who: section.style.visibility === 'visible' ? section.getAttribute('aria-label') : '', rows: rows.length, all: rows, last,
      top: last ? at(el, last) : 0, dots: dots && { node: dots, w: dots.offsetWidth, h: dots.offsetHeight } };
  };

  const messages = () => {
    const el = log();
    if (!el) { chat = { who: '', rows: 0, last: null, top: 0, dots: null }; return; }
    const was = chat, now = chat = readChat(el);
    if (calm.matches || !now.who || now.who !== was.who || now.rows < was.rows) return;
    const fresh = now.all.slice(was.rows), dotsIn = now.dots && !was.dots;

    // Everything already there glides by however far it was pushed
    const shift = was.last && was.last.isConnected ? was.top - at(el, was.last) : 0;
    if (Math.abs(shift) > 1 && Math.abs(shift) < el.clientHeight) {
      kids(el).filter((n) => !fresh.includes(n) && !(dotsIn && n === now.dots.node) && n.offsetHeight).forEach((n) =>
        n.animate({ transform: ['translateY(' + shift + 'px)', 'translateY(0)'] }, { duration: 300, easing: OUT, composite: 'add' }));
    }
    if (dotsIn) now.dots.node.animate({ transform: ['scale(.6)', 'scale(1)'], opacity: [0, 1], transformOrigin: ['0 100%', '0 100%'] }, { duration: 240, easing: SETTLE });

    fresh.forEach((row) => {
      const bub = row.querySelector('.bub');
      if (row.style.justifyContent === 'flex-end') {
        // From behind the message box, up into place
        row.animate({ transform: ['translateY(64px)', 'translateY(0)'] }, { duration: 300, easing: SETTLE });
        bub.animate({ transform: ['scale(.92)', 'scale(1)'], transformOrigin: ['100% 100%', '100% 100%'] }, { duration: 300, easing: OUT });
      } else if (was.dots && !now.dots) {
        const up = Math.max(0, bub.offsetHeight - was.dots.h), side = Math.max(0, bub.offsetWidth - was.dots.w), round = ' round 20px 20px 20px 6px)';
        bub.animate({ clipPath: ['inset(' + up + 'px ' + side + 'px 0 0' + round, 'inset(0 0 0 0' + round] }, { duration: 300, easing: OUT });
        [...bub.children].forEach((n) => n.animate({ opacity: [0, 1] }, { duration: 180, delay: 70, fill: 'backwards' }));
      } else {
        row.animate({ transform: ['translateY(12px)', 'translateY(0)'], opacity: [0, 1] }, { duration: 240, easing: OUT });
      }
    });
  };
  addEventListener('scroll', (e) => { if (e.target === log() && chat.last) chat.top = at(e.target, chat.last); }, { capture: true, passive: true });

  /* ---------- Reactions: the emoji flies from the menu to the bubble and lands ---------- */

  const chips = () => { const el = log(); return el ? [...el.querySelectorAll('.bub > span, .bub > * > span')].filter((n) => n.style.position === 'absolute' && n.style.bottom === '-17px') : []; };

  const fly = (button) => {
    const face = button.textContent.trim(), before = new Map(chips().map((n) => [n, n.textContent])), a = button.getBoundingClientRect();
    requestAnimationFrame(() => {
      const chip = chips().find((n) => before.get(n) !== n.textContent && n.textContent.trim() === face), stage = canvas();
      if (!chip) return;
      const b = chip.getBoundingClientRect(), o = stage.getBoundingClientRect(), view = log().getBoundingClientRect(), k = scale();
      if (b.top < view.top || b.bottom > view.bottom + 4) return; // Landing spot is scrolled away
      const x = (r) => (r.left + r.width / 2 - o.left) / k, y = (r) => (r.top + r.height / 2 - o.top) / k;
      const outer = document.createElement('div'), inner = document.createElement('div');
      outer.className = 'mo-ghost mo-fly';
      outer.setAttribute('aria-hidden', 'true');
      inner.textContent = face;
      outer.append(inner);
      stage.append(outer);
      const time = 400;
      chip.animate({ opacity: [0, 0] }, { duration: time - 20 });
      // Across and down on different curves, which bends the path
      outer.animate({ transform: ['translateX(' + x(a) + 'px)', 'translateX(' + x(b) + 'px)'] }, { duration: time, easing: 'cubic-bezier(.3,.1,.5,1)', fill: 'both' });
      inner.animate([
        { transform: 'translate(-50%,-50%) translateY(' + y(a) + 'px) scale(1)', easing: 'cubic-bezier(.3,0,.4,1)' },
        { transform: 'translate(-50%,-50%) translateY(' + y(b) + 'px) scale(' + 14 / 23 + ')' }
      ], { duration: time, fill: 'both' }).finished.catch(() => 0).then(() => {
        outer.remove();
        chip.animate({ transform: ['scale(1.18,.78)', 'scale(.94,1.1)', 'scale(1)'] }, { duration: 260, easing: 'ease-out' });
      });
    });
  };

  /* ---------- Profile picture: the dither turns over pixel by pixel, corner to corner ---------- */

  const pixels = (svg) => {
    const grid = new Array(256).fill(svg.querySelector('rect').getAttribute('fill'));
    svg.querySelectorAll('path').forEach((p) => {
      for (const m of (p.getAttribute('d') || '').matchAll(/M(\d+) (\d+)h6/g)) grid[m[2] / 6 * 16 + m[1] / 6] = p.getAttribute('fill');
    });
    return grid;
  };
  const turn = (button) => {
    const svg = button.querySelector('svg'), old = pixels(svg);
    requestAnimationFrame(() => {
      const next = pixels(svg), size = svg.clientWidth;
      if (!svg.isConnected || old.join() === next.join()) return;
      button.querySelectorAll('.mo-ghost').forEach((n) => n.remove());
      const c = document.createElement('canvas'), g = c.getContext('2d'), px = 12, WAVE = 220, EACH = 150;
      c.className = 'mo-ghost';
      c.width = c.height = 16 * px;
      c.style.cssText = 'display:block;pointer-events:none;width:' + size + 'px;height:' + size + 'px;margin-top:-' + size + 'px';
      const draw = (ms) => {
        for (let i = 0; i < 256; i++) {
          const cx = i % 16, cy = i >> 4, p = Math.max(0, Math.min(1, (ms - (cx + cy) / 30 * WAVE) / EACH)), s = Math.round(px * (1 - (1 - p) * (1 - p)));
          g.fillStyle = old[i];
          g.fillRect(cx * px, cy * px, px, px);
          if (s) { g.fillStyle = next[i]; g.fillRect(cx * px + (px - s >> 1), cy * px + (px - s >> 1), s, s); }
        }
      };
      draw(0);
      svg.after(c);
      const t0 = performance.now(), step = (t) => {
        if (!c.isConnected) return;
        if (t - t0 >= WAVE + EACH) { c.remove(); return; }
        draw(t - t0);
        requestAnimationFrame(step);
      };
      requestAnimationFrame(step);
    });
  };

  addEventListener('click', (e) => {
    if (calm.matches) return;
    const b = e.target.closest('button');
    if (!b) return;
    if (b.getAttribute('aria-label') === 'Try another picture') turn(b);
    else if (b.closest('[aria-label=React]') && b.getAttribute('aria-pressed') !== 'true') fly(b);
  }, true);

  /* ---------- Drawers that change content: the height glides, old fades out, then new fades in ---------- */

  let seen = { sheet: null, height: 0, boxes: new Map() }, sizing = null;

  const readSheet = (sheet) => ({ sheet, height: sheet.offsetHeight,
    boxes: new Map(kids(sheet).map((n) => [n, { top: n.offsetTop, left: n.offsetLeft, width: n.offsetWidth }])) });

  const drawers = (records) => {
    const sheet = openSheet();
    if (!sheet) { seen = { sheet: null, height: 0, boxes: new Map() }; sizing = null; return; }
    const changed = records.some((r) => r.type !== 'attributes' && sheet.contains(r.target) && ![...r.addedNodes, ...r.removedNodes].some(ours));
    if (sizing && !changed) return; // Mid-glide, heights are not the real ones
    const was = seen;
    let from = was.height;
    if (sizing) { from = sheet.offsetHeight; sizing.forEach((a) => a.cancel()); sizing = null; }
    const now = seen = readSheet(sheet);
    if (calm.matches || !changed || was.sheet !== sheet) return;

    const fresh = [...now.boxes.keys()].filter((n) => !was.boxes.has(n)), gone = [...was.boxes].filter(([n]) => !now.boxes.has(n));
    if (fresh.length) {
      sheet.querySelectorAll(':scope > .mo-ghost').forEach((n) => n.remove());
      gone.forEach(([n, box]) => {
        const ghost = n.cloneNode(true);
        [ghost, ...ghost.querySelectorAll('[id],[aria-label],[role]')].forEach((m) => ['id', 'aria-label', 'role'].forEach((k) => m.removeAttribute(k)));
        ghost.classList.add('mo-ghost');
        ghost.inert = true;
        Object.assign(ghost.style, { position: 'absolute', margin: 0, boxSizing: 'border-box', top: box.top + 'px', left: box.left + 'px', width: box.width + 'px' });
        sheet.append(ghost);
        ghost.animate({ opacity: [1, 0] }, { duration: 80, easing: 'linear', fill: 'both' }).finished.catch(() => 0).then(() => ghost.remove());
      });
      fresh.forEach((n) => n.animate({ opacity: [0, 1] }, { duration: 190, delay: 70, easing: 'ease-out', fill: 'backwards' }));
    }
    if (Math.abs(from - now.height) < 2) return;
    const time = { duration: 300, easing: OUT };
    const main = sheet.animate({ height: [from + 'px', now.height + 'px'], overflow: ['hidden', 'hidden'] }, time);
    const all = sizing = [main, ...kids(sheet).map((n) => n.animate({ flexShrink: [0, 0] }, time))];
    main.onfinish = () => { if (sizing === all) { sizing = null; if (openSheet() === sheet) seen = readSheet(sheet); } };
  };

  new MutationObserver((records) => { messages(); drawers(records); })
    .observe(root, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['style', 'aria-label'] });
})();
