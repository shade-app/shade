/* Full-screen photos: pinch or double-tap to zoom, drag down to close. GPL-3.0-or-later. See LICENSE. */
(() => {
  const calm = matchMedia('(prefers-reduced-motion: reduce)'), EASE = 'cubic-bezier(.16,1,.3,1)';
  let box = null, img = null, from = null, x = 0, y = 0, z = 1, fingers = new Map(), start = null, tapped = 0;

  const place = (glide) => {
    img.style.transition = glide && !calm.matches ? 'transform .28s ' + EASE : 'none';
    img.style.transform = 'translate(' + x + 'px,' + y + 'px) scale(' + z + ')';
    const away = z === 1 ? Math.min(1, Math.abs(y) / innerHeight * 2) : 0;
    box.style.background = 'rgb(0 0 0 / ' + (1 - away * 0.7) + ')';
  };
  // Never lets the photo drift off its own edges
  const hold = () => {
    if (z <= 1) { x = y = 0; z = 1; return; }
    const s = Math.min(innerWidth / img.naturalWidth, innerHeight / img.naturalHeight) * z;
    const mx = Math.max(0, (img.naturalWidth * s - innerWidth) / 2), my = Math.max(0, (img.naturalHeight * s - innerHeight) / 2);
    x = Math.max(-mx, Math.min(mx, x)); y = Math.max(-my, Math.min(my, y));
  };
  // Zooms about a point on the screen, so what is under the finger stays there
  const zoom = (to, px, py, was) => {
    const cx = px - innerWidth / 2, cy = py - innerHeight / 2;
    x = cx - (cx - was.x) * to / was.z; y = cy - (cy - was.y) * to / was.z; z = to;
  };
  const mid = () => { const p = [...fingers.values()], a = p[0], b = p[1] || a; return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, gap: Math.hypot(a.x - b.x, a.y - b.y) }; };
  const begin = (t) => { start = { ...mid(), t, was: { x, y, z } }; };

  const down = (e) => {
    if (e.target.closest('button')) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    box.setPointerCapture(e.pointerId);
    if (fingers.size === 1) { start = null; begin(e.timeStamp); start.alone = true; } else begin(e.timeStamp);
  };
  const move = (e) => {
    if (!fingers.has(e.pointerId)) return;
    fingers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    const m = mid();
    if (fingers.size > 1) {
      zoom(Math.max(0.8, Math.min(5, start.was.z * m.gap / (start.gap || 1))), start.x, start.y, start.was);
      x += m.x - start.x; y += m.y - start.y;
    } else if (z > 1) { x = start.was.x + m.x - start.x; y = start.was.y + m.y - start.y; hold(); }
    else { x = 0; y = m.y - start.y; }
    place();
  };
  const up = (e) => {
    if (!fingers.has(e.pointerId)) return;
    const m = mid();
    fingers.delete(e.pointerId);
    if (fingers.size) { begin(e.timeStamp); return; }
    const dy = m.y - start.y, took = e.timeStamp - start.t, still = start.alone && Math.hypot(m.x - start.x, dy) < 10;
    if (z === 1 && start.alone && !still && (Math.abs(dy) > 120 || Math.abs(dy) / took > 0.6 && Math.abs(dy) > 30)) { close(); return; }
    if (still && took < 300) {
      if (e.timeStamp - tapped < 300) { tapped = 0; if (z > 1) z = 1; else zoom(2.5, m.x, m.y, { x, y, z }); } else tapped = e.timeStamp;
    }
    hold();
    place(true);
  };

  const open = (src, button) => {
    close(true);
    from = button; x = y = 0; z = 1; fingers.clear();
    const k = document.querySelector('[data-canvas-width]').getBoundingClientRect().width / 390 || 1;
    box = document.createElement('div');
    box.className = 'viewer';
    box.setAttribute('role', 'dialog');
    box.setAttribute('aria-modal', 'true');
    box.setAttribute('aria-label', 'Photo');
    box.style.cssText = 'position:fixed;inset:0;z-index:50;background:#000;touch-action:none;overflow:hidden';
    img = document.createElement('img');
    img.src = src; img.alt = 'Photo'; img.draggable = false;
    img.style.cssText = 'position:absolute;inset:0;width:100%;height:100%;object-fit:contain';
    const x_ = document.createElement('button');
    x_.type = 'button'; x_.className = 'tap';
    x_.setAttribute('aria-label', 'Close photo');
    x_.style.cssText = 'position:absolute;right:' + 16 * k + 'px;top:' + 56 * k + 'px;width:' + 44 * k + 'px;height:' + 44 * k + 'px;border-radius:50%;background:#2e2e2e;color:#fff;display:flex;align-items:center;justify-content:center';
    x_.innerHTML = '<svg width="' + 18 * k + '" height="' + 18 * k + '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" aria-hidden="true"><path d="M19 19L5 5M19 5L5 19"/></svg>';
    x_.onclick = () => close();
    box.append(img, x_);
    box.addEventListener('pointerdown', down);
    box.addEventListener('pointermove', move);
    box.addEventListener('pointerup', up);
    box.addEventListener('pointercancel', up);
    box.addEventListener('keydown', (e) => { if (e.key === 'Escape') close(); if (e.key === 'Tab') e.preventDefault(); });
    document.body.append(box);
    if (!calm.matches) {
      box.animate({ opacity: [0, 1] }, { duration: 160, easing: 'ease-out' });
      img.animate({ scale: ['.92', '1'] }, { duration: 280, easing: EASE });
    }
    x_.focus({ preventScroll: true });
  };
  // Says whether there was anything to close
  const close = (now) => {
    if (!box) return false;
    const b = box, still = calm.matches || now;
    box = null;
    b.style.pointerEvents = 'none';
    if (still) b.remove(); else b.animate({ opacity: [1, 0] }, { duration: 160, easing: 'ease-out', fill: 'both' }).finished.then(() => b.remove());
    if (from && from.isConnected) from.focus({ preventScroll: true });
    return true;
  };
  window.shadeView = { open, close };
})();
