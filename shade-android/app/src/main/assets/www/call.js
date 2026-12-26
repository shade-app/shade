/* The call screen. Somebody calling is their shade hanging halfway down; answering rolls it up. GPL-3.0-or-later. See LICENSE. */
(() => {
  const INKS = [['#1B0838', '#5A1E9E', '#A55FE6', '#ECD9FF'], ['#C4213F', '#FF5C4D', '#FF9B5E', '#FFD56E'], ['#1746D1', '#3D7BFF', '#7FB2FF', '#E3EEFF'], ['#0B6B45', '#2FAE5F', '#93D35B', '#F2E96B'],
    ['#A81C66', '#F2559B', '#FF9CB4', '#FFE3B8'], ['#0A5C6B', '#14A3A8', '#6FDCC8', '#E4FBE0'], ['#2B2B2B', '#6B6B6B', '#B8B8B8', '#F5F5F5'], ['#7A2E0E', '#D9701E', '#F7B23B', '#FFF0B8']];
  const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5], CELL = 6, COLS = 65, SOFT = 130, HALO = 65;
  const bay = (i, j) => (BAYER[(j % 4) * 4 + (i % 4)] + 0.5) / 16;
  const rnd = (n) => { const v = Math.sin(n * 127.1 + 311.7) * 43758.5453; return v - Math.floor(v); };
  const calm = matchMedia('(prefers-reduced-motion: reduce)');
  const icon = (size, ...d) => '<svg width="' + size + '" height="' + size + '" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">' + d.map((p) => '<path d="' + p + '"></path>').join('') + '</svg>';
  const ICONS = {
    call: icon(24, 'M8.04253 9.89057L8.32962 9.54607C9.13196 8.58326 9.53312 8.10186 9.67708 7.56536C9.79932 7.10976 9.79165 6.62904 9.65494 6.17757C9.49394 5.64593 9.07762 5.17757 8.24498 4.24085C7.64122 3.56162 7.33933 3.222 6.97835 3.09096C6.67272 2.98002 6.33952 2.97023 6.0279 3.06303C5.65985 3.17264 5.33854 3.49395 4.69593 4.13656L3.87514 4.95736C3.42449 5.408 3.19917 5.63332 3.08405 5.94695C2.96892 6.26057 2.99192 6.54106 3.03791 7.10204C3.64253 14.477 9.52318 20.3577 16.8981 20.9623C17.4591 21.0083 17.7396 21.0313 18.0532 20.9161C18.3669 20.801 18.5922 20.5757 19.0428 20.125L19.8636 19.3043C20.5062 18.6616 20.8275 18.3403 20.9371 17.9723C21.03 17.6607 21.0202 17.3275 20.9092 17.0218C20.7782 16.6608 20.4386 16.359 19.7593 15.7552C18.8226 14.9226 18.3542 14.5062 17.8226 14.3452C17.3711 14.2085 16.8904 14.2009 16.4348 14.3231C15.8983 14.4671 15.4169 14.8682 14.4541 15.6706L14.1096 15.9577C11.2048 14.9894 9.00786 12.7866 8.04253 9.89057Z'),
    end: icon(28, 'M4.68608 11.8562L8.27241 8.91997C9.09363 8.24762 9.50425 7.91144 9.62686 7.43546C9.74948 6.95947 9.55244 6.46656 9.15837 5.48073L9.08964 5.30881C8.56427 3.99453 8.30159 3.33739 7.73035 3.09241C7.15911 2.84743 6.50239 3.11029 5.18896 3.636L4.23135 4.0193C3.61206 4.26718 3.30241 4.39112 3.12904 4.67831C2.95567 4.96549 2.98711 5.26856 3.05001 5.8747C3.24604 7.76391 3.81427 10.0987 4.68608 11.8562ZM4.68608 11.8562C6.28944 15.0883 8.91961 17.7202 12.1496 19.3246M12.1496 19.3246L15.0839 15.7359C15.7558 14.9141 16.0918 14.5033 16.5674 14.3806C17.0431 14.2579 17.5357 14.455 18.5209 14.8494L18.6927 14.9181C20.0061 15.4438 20.6628 15.7067 20.9076 16.2783C21.1525 16.8499 20.8898 17.5071 20.3644 18.8214L19.9814 19.7796C19.7356 20.3944 19.6127 20.7018 19.3199 20.8753C19.0271 21.0487 18.7278 21.0123 18.1292 20.9393C16.3678 20.7246 13.8433 20.1658 12.1496 19.3246Z', 'M21 3L16 8M21 8L16 3'),
    mic: icon(26, 'M7 6.5C7 4.01472 9.01472 2 11.5 2C13.9853 2 16 4.01472 16 6.5V11.5C16 13.9853 13.9853 16 11.5 16C9.01472 16 7 13.9853 7 11.5V6.5Z', 'M11.5 19H11.0828C7.57267 19 4.57706 16.4623 4 13M11.5 19H11.9172C15.4273 19 18.4229 16.4623 19 13M11.5 19V22'),
    micoff: icon(26, 'M8.1572 4.1572C8.94761 2.86349 10.373 2 12 2C14.4853 2 16.5 4.01472 16.5 6.5V11.5C16.5 11.8111 16.4684 12.1149 16.4083 12.4083M7.5 7.5V11.5C7.5 13.9853 9.51472 16 12 16C13.1154 16 14.136 15.5942 14.9222 14.9222', 'M2 2L22 22', 'M12 19H11.5828C8.07267 19 5.07706 16.4623 4.5 13M12 19H12.4172C14.2325 19 15.9102 18.3213 17.1869 17.1869M12 19V22M19.5 13C19.3878 13.6733 19.1841 14.3116 18.903 14.903'),
    vol: icon(26, 'M14 14.8135V9.18646C14 6.04126 14 4.46866 13.0747 4.0773C12.1494 3.68593 11.0603 4.79793 8.88232 7.02192C7.75439 8.17365 7.11085 8.42869 5.50604 8.42869C4.10257 8.42869 3.40084 8.42869 2.89675 8.77262C1.85035 9.48655 2.00852 10.882 2.00852 12C2.00852 13.118 1.85035 14.5134 2.89675 15.2274C3.40084 15.5713 4.10257 15.5713 5.50604 15.5713C7.11085 15.5713 7.75439 15.8264 8.88232 16.9781C11.0603 19.2021 12.1494 20.3141 13.0747 19.9227C14 19.5313 14 17.9587 14 14.8135Z', 'M17 9C17.6254 9.81968 18 10.8634 18 12C18 13.1366 17.6254 14.1803 17 15', 'M20 7C21.2508 8.36613 22 10.1057 22 12C22 13.8943 21.2508 15.6339 20 17')
  };

  let box = null, el = {}, call = null, inks = INKS[0], seed = 1, edge = 0, roll = 0, before = null, level = 0, aim = 0, frame = 0, began = 0, timer = 0, leaving = 0;
  const full = () => box.clientHeight - 208;
  const send = (name, args) => window.shade && shade.call(name, args);

  // The person's own picture, the same one as everywhere else
  const portrait = () => {
    const ang = rnd(seed) * 6.283, f = 0.7 + rnd(seed + 9), ph = rnd(seed + 5) * 6.283, d = ['', '', '', ''];
    for (let j = 0; j < 16; j++) for (let i = 0; i < 16; i++) {
      const u = i / 15 - 0.5, w = j / 15 - 0.5, a = u * Math.cos(ang) + w * Math.sin(ang), b = w * Math.cos(ang) - u * Math.sin(ang);
      d[Math.max(0, Math.min(3, Math.floor((0.5 + a * 1.1 + 0.16 * Math.sin(b * 6.283 * f + ph)) * 3 + bay(i, j))))] += 'M' + i * 6 + ' ' + j * 6 + 'h6v6h-6z';
    }
    return '<svg width="128" height="128" viewBox="0 0 96 96" aria-hidden="true" style="display:block"><rect width="96" height="96" fill="' + inks[0] + '"></rect>' + [1, 2, 3].map((k) => '<path d="' + d[k] + '" fill="' + inks[k] + '" stroke="' + inks[k] + '" stroke-width="0.4"></path>').join('') + '</svg>';
  };

  // The shade itself, dark at the top and light where it ends. tall is the height its colours are spread over
  const weave = (line, tall) => {
    const c = el.shade, g = c.getContext('2d'), sway = 1.2 + rnd(seed + 5) * 1.6, rows = c.height;
    g.clearRect(0, 0, COLS, rows);
    if (line <= 0) return;
    for (let j = 0; j < rows && j * CELL < line; j++) {
      const thick = (line - j * CELL) / SOFT, v = j * CELL / tall;
      for (let i = 0; i < COLS; i++) {
        const b = bay(i, j);
        if (thick <= b * 0.55 + rnd(i * 13 + j * 57 + seed) * 0.45) continue;
        const ink = Math.min(3.4, Math.max(0, (v - 0.12) * 3.7 + 0.55 * Math.sin((i / COLS - 0.5) * 4.4 + sway) * (0.35 + v))) + b - 0.25;
        g.fillStyle = inks[Math.max(0, Math.min(3, Math.floor(ink)))];
        g.fillRect(i, j, 1, 1);
      }
    }
  };
  // Pixels around the picture, more of them the louder the voice
  const halo = (v) => {
    const g = el.halo.getContext('2d');
    g.clearRect(0, 0, HALO, HALO);
    for (let j = 0; j < HALO; j++) for (let i = 0; i < HALO; i++) {
      const x = Math.abs(i - 32), y = Math.abs(j - 32), d = Math.pow(Math.pow(x, 3.2) + Math.pow(y, 3.2), 1 / 3.2) - 12.6;
      if (d < 0) continue;
      const a = Math.min(0.5, v * 1.05 - d / (6 + v * 13));
      if (a <= bay(i, j)) continue;
      g.fillStyle = inks[a > 0.34 ? 1 : 0];
      g.fillRect(i, j, 1, 1);
    }
  };
  const paint = () => {
    if (!box) return;
    const f = full();
    if (roll > 0) weave(roll * (el.title.offsetTop + 2), el.title.offsetTop - 38); else weave(edge / f * (f + SOFT), f);
    el.shade.style.height = el.shade.height * CELL + 'px';
    el.cord.style.transform = 'translateY(' + (52 + edge / f * (f - 52)) + 'px)';
    el.low.style.opacity = Math.max(0, edge / f * 4 - 3);
  };
  const glide = (from, to, ms, step, done) => {
    cancelAnimationFrame(frame);
    if (calm.matches) { step(to); if (done) done(); return; }
    const t0 = performance.now(), go = (t) => { const p = Math.min(1, (t - t0) / ms); step(from + (to - from) * (1 - Math.pow(1 - p, 3))); if (p < 1) frame = requestAnimationFrame(go); else if (done) done(); };
    frame = requestAnimationFrame(go);
  };

  // Down hides who it is and mutes you. Up puts the microphone back the way it was
  const settle = (down) => {
    const f = full(), was = el.cord.getAttribute('aria-expanded') === 'true';
    el.cord.setAttribute('aria-expanded', String(down));
    el.cord.setAttribute('aria-label', down ? 'Lift the shade' : 'Pull the shade down and mute');
    el.title.setAttribute('aria-hidden', String(down));
    glide(edge, down ? f : 0, 320, (v) => { edge = v; paint(); });
    if (down === was) return;
    if (window.ShadeNative && ShadeNative.tick) ShadeNative.tick();
    if (down) { before = !!call.muted; if (!before) send('mutecall', { on: true }); } else { if (before === false && call.muted) send('mutecall', { on: false }); before = null; }
  };
  const pull = (e) => {
    if (e.button || !call || call.state === 'ringing' || call.state === 'over') return;
    cancelAnimationFrame(frame);
    const id = e.pointerId, y0 = e.clientY, base = edge, f = full(), scale = box.getBoundingClientRect().height / box.offsetHeight || 1;
    let on = false;
    const move = (m) => { if (m.pointerId !== id || !box) return; const dy = (m.clientY - y0) / scale; if (!on && Math.abs(dy) < 5) return; on = true; edge = Math.max(0, Math.min(f, base + dy)); paint(); };
    const up = (m) => {
      if (m.pointerId !== id) return;
      [['pointermove', move], ['pointerup', up], ['pointercancel', up]].forEach(([n, fn]) => removeEventListener(n, fn));
      if (!box) return;
      const went = edge - base;
      settle(!on ? !(base > f / 2) : Math.abs(went) > 70 ? went > 0 : base > f / 2);
    };
    [['pointermove', move], ['pointerup', up], ['pointercancel', up]].forEach(([n, fn]) => addEventListener(n, fn));
  };

  const clock = () => {
    const s = Math.max(0, Math.floor((performance.now() - began) / 1000)), two = (n) => String(n).padStart(2, '0');
    return (s >= 3600 ? Math.floor(s / 3600) + ':' + two(Math.floor(s / 60) % 60) : Math.floor(s / 60)) + ':' + two(s % 60);
  };
  const say = () => {
    const text = { calling: 'Calling', ringing: 'Calling you', linking: 'Connecting', on: clock(), lost: 'Reconnecting', over: call.why || 'Call ended' }[call.state] || '';
    if (el.sub.textContent !== text) el.sub.textContent = text;
    if (el.low.textContent !== text) el.low.textContent = text;
  };
  const beat = () => {
    if (!box) return;
    if (!document.hidden && call && call.state !== 'ringing') {
      const to = call.state === 'on' ? aim : call.state === 'over' ? 0 : 0.34;
      level += (to - level) * (to > level ? 0.5 : 0.18);
      if (Math.abs(level - (beat.drawn ?? -1)) > 0.012) { beat.drawn = level; halo(level); }
    }
    setTimeout(beat, calm.matches ? 400 : 50);
  };

  const button = (say_, art, act) => {
    const b = document.createElement('button');
    b.type = 'button'; b.className = 'tap'; b.setAttribute('aria-label', say_);
    b.style.cssText = 'width:68px;height:68px;border-radius:34px;background:#1f1f1f;color:#fff;display:flex;align-items:center;justify-content:center;transition:transform .1s,background-color .16s,color .16s';
    b.innerHTML = art; b.onclick = act;
    return b;
  };
  const pill = (text, art, white, act) => {
    const b = button(text, art + '<span>' + text + '</span>', act);
    b.style.cssText = 'flex:1;height:56px;border-radius:28px;background:' + (white ? '#fff' : '#262626') + ';color:' + (white ? '#171717' : '#fff') + ';font-size:17px;font-weight:500;letter-spacing:-.01em;display:flex;align-items:center;justify-content:center;gap:10px';
    return b;
  };
  const build = () => {
    const back = document.createElement('div');
    back.style.cssText = 'position:fixed;inset:0;z-index:60;background:#0a0a0a;overflow:hidden;touch-action:none;user-select:none;-webkit-user-select:none';
    back.setAttribute('role', 'dialog'); back.setAttribute('aria-modal', 'true'); back.setAttribute('aria-label', 'Call');
    box = document.createElement('div');
    box.className = 'callbox';
    box.style.cssText = 'position:absolute;left:var(--left);top:0;width:390px;height:var(--app-h);transform:scale(var(--scale));transform-origin:0 0;overflow:hidden;color:#fff;font-family:Onest,sans-serif';
    box.innerHTML = '<canvas class="halo" width="65" height="65" aria-hidden="true" style="position:absolute;left:0;top:calc(38.5% - 195px);width:390px;height:390px;image-rendering:pixelated"></canvas>'
      + '<div class="face" style="position:absolute;left:131px;top:calc(38.5% - 64px);width:128px;height:128px;border-radius:42px;overflow:hidden"></div>'
      + '<div class="title" style="position:absolute;left:24px;right:24px;top:66%;text-align:center"><div class="name" style="font-size:32px;line-height:40px;font-weight:600;letter-spacing:-.035em;overflow:hidden;text-overflow:ellipsis;white-space:nowrap"></div><div class="sub" role="status" style="margin-top:4px;font-size:17px;line-height:24px;color:#a3a3a3;font-variant-numeric:tabular-nums"></div></div>'
      + '<canvas class="shade" aria-hidden="true" style="position:absolute;left:0;top:0;width:390px;image-rendering:pixelated;pointer-events:none"></canvas>'
      + '<div class="low" aria-hidden="true" style="position:absolute;left:0;right:0;bottom:148px;text-align:center;font-size:17px;line-height:24px;color:#a3a3a3;font-variant-numeric:tabular-nums;opacity:0"></div>'
      + '<button type="button" class="cord pull" aria-expanded="false" aria-label="Pull the shade down and mute" style="position:absolute;left:0;top:0;width:390px;height:28px;display:flex;align-items:center;justify-content:center"><span style="width:36px;height:5px;border-radius:3px;background:#8f8f8f"></span></button>'
      + '<div class="ask" style="position:absolute;left:16px;right:16px;bottom:50px;display:flex;gap:12px"></div><div class="bar" style="position:absolute;left:0;right:0;bottom:44px;display:flex;justify-content:center;gap:28px"></div>';
    el = Object.fromEntries(['halo', 'face', 'title', 'name', 'sub', 'shade', 'low', 'cord', 'ask', 'bar'].map((k) => [k, box.querySelector('.' + k)]));
    el.back = back;
    el.mute = button('Mute', ICONS.mic, () => { before = null; send('mutecall', { on: !call.muted }); });
    el.loud = button('Speaker', ICONS.vol, () => send('speakercall', { on: !call.speaker }));
    el.end = button('Hang up', ICONS.end, () => send('endcall', { id: call.id }));
    el.end.style.background = '#ff6b61'; el.end.style.color = '#0a0a0a';
    el.bar.append(el.mute, el.loud, el.end);
    el.ask.append(pill('Decline', '', false, () => send('endcall', { id: call.id })), pill('Answer', ICONS.call, true, () => send('answercall', { id: call.id })));
    el.cord.addEventListener('click', (e) => { if (e.detail === 0 && call && call.state !== 'ringing') settle(edge < full() / 2); }); // From a keyboard or a screen reader
    // Pulling works anywhere above the buttons, as in a chat
    box.addEventListener('pointerdown', (e) => { if (!e.target.closest('.bar,.ask')) pull(e); });
    back.append(box);
    document.body.append(back);
    el.shade.width = COLS; el.shade.height = Math.ceil(full() / CELL);
    edge = 0; roll = 0; before = null; level = 0; aim = 0; beat.drawn = -1;
    timer = setInterval(() => { if (call) say(); }, 250);
    beat();
  };
  const close = () => {
    if (!box) return;
    clearInterval(timer); cancelAnimationFrame(frame);
    const b = el.back; box = null; el = {}; call = null;
    if (calm.matches || document.hidden) b.remove(); else { b.style.pointerEvents = 'none'; b.animate({ opacity: [1, 0] }, { duration: 200, easing: 'ease-out', fill: 'both' }).finished.then(() => b.remove()); }
  };

  const show = (next) => {
    if (!next) { close(); return; }
    if (call && call.id !== next.id) { const b = el.back; close(); b.remove(); }
    const was = call && call.state, first = !box;
    call = next;
    if (first) {
      if (document.activeElement) document.activeElement.blur();
      if (window.shadeView) shadeView.close(true);
      const person = shade.people.get(call.who) || { id: call.who }, look = shade.face(person);
      seed = look[0]; inks = INKS[look[1]];
      build();
      el.face.innerHTML = portrait();
      el.name.textContent = ((shade.settings.nicks || {})[call.who] || '').trim() || shade.called(call.who);
    }
    if (call.state === 'on') began = performance.now() - call.secs * 1000;
    const ringing = call.state === 'ringing', over = call.state === 'over';
    el.ask.style.display = ringing ? 'flex' : 'none';
    el.bar.style.display = ringing ? 'none' : 'flex';
    el.halo.style.visibility = el.face.style.visibility = el.cord.style.visibility = ringing ? 'hidden' : 'visible';
    el.bar.style.pointerEvents = over ? 'none' : ''; el.bar.style.opacity = over ? 0.4 : 1;
    const flip = (b, on, art, say_) => { b.innerHTML = art; b.style.background = on ? '#fff' : '#1f1f1f'; b.style.color = on ? '#171717' : '#fff'; b.setAttribute('aria-pressed', String(on)); b.setAttribute('aria-label', say_); };
    flip(el.mute, call.muted, call.muted ? ICONS.micoff : ICONS.mic, call.muted ? 'Unmute' : 'Mute');
    flip(el.loud, call.speaker, ICONS.vol, call.speaker ? 'Speaker off' : 'Speaker');
    say();
    if (first && ringing) glide(0, 1, 520, (v) => { roll = v; paint(); });
    else if (was === 'ringing' && !ringing && !(over && call.why === 'Missed call')) glide(1, 0, 420, (v) => { roll = v; paint(); });
    else if (first) paint();
  };

  window.shadeCall = {
    take(o) { if (o.t === 'loud') aim = 0.12 + Math.min(1, Math.pow(o.v, 0.6) * 1.6) * 0.75; else show(o.call); },
    /** Android back: a call stays until somebody ends it. */
    busy: () => !!box
  };
  addEventListener('resize', () => { if (box) setTimeout(() => { if (!box) return; el.shade.height = Math.ceil(full() / CELL); edge = edge > 0 ? full() : 0; paint(); }, 30); });
  if (window.shade) document.addEventListener('DOMContentLoaded', () => { if (shade.ringing) show(shade.ringing); });
})();
