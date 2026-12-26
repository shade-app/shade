/* Bridge between the design and the Android activity (MainActivity.kt). */
(() => {
  const WIDTH = 390, MIN_HEIGHT = 760;

  // Everything the design would load from the web, bundled with the app
  window.__resources = {
    './WelcomeLit.dc.html': 'WelcomeLit.dc.html',
    './ChatList.dc.html': 'ChatList.dc.html',
    'https://fonts.googleapis.com/css2?family=Onest:wght@400..700&display=swap': 'fonts/onest.css',
    'https://cdn.jsdelivr.net/npm/react@18.3.1/umd/react.production.min.js': 'lib/react.production.min.js',
    'https://cdn.jsdelivr.net/npm/react-dom@18.3.1/umd/react-dom.production.min.js': 'lib/react-dom.production.min.js'
  };

  const root = document.documentElement;
  const shown = (sel) => [...document.querySelectorAll(sel)].filter((n) => n.style.visibility === 'visible').pop();
  let height = 844, share = 0, kb = 0;

  // The design is laid out 390 units wide, then scaled as one picture to the real screen.
  // Taller phones get more height. Squat screens and tablets keep MIN_HEIGHT and centre it.
  const fit = () => {
    const box = root.getBoundingClientRect(); // Fractional, unlike innerWidth
    if (!box.width || !box.height) return;
    const scale = Math.min(box.width / WIDTH, box.height / MIN_HEIGHT);
    height = box.height / scale;
    root.style.setProperty('--scale', scale);
    root.style.setProperty('--left', (box.width - WIDTH * scale) / 2 + 'px');
    root.style.setProperty('--app-h', height + 'px');
    if (kb) window.shadeKeyboard(share);
  };
  addEventListener('resize', fit);
  addEventListener('DOMContentLoaded', fit);

  // Sheets ride up with the keyboard, but never so far that their top leaves the screen
  const lift = () => {
    const sheet = kb && shown('.sheet');
    const room = sheet ? height - sheet.offsetHeight - 8 - 52 : 0;
    root.style.setProperty('--lift', Math.max(0, Math.min(kb, room)) + 'px');
  };
  // While somebody is taken to an old message, shadeStay says until when to leave the chat where it is
  const toEnd = () => { if (performance.now() < (window.shadeStay || 0)) return; const log = document.querySelector('[role=log]'); if (log) log.scrollTop = log.scrollHeight; };

  // Keeps the newest message in view when the keyboard or a reply bar takes room from the chat
  let last = { who: '', count: 0, typing: false, room: 0 };
  const follow = () => {
    const log = document.querySelector('[role=log]');
    if (!log) return;
    const chat = log.closest('section');
    const now = {
      who: chat.style.visibility === 'visible' ? chat.getAttribute('aria-label') : '',
      count: log.querySelectorAll('.bub').length,
      typing: !!log.querySelector('.dot'),
      room: log.clientHeight
    };
    if (now.who && (now.who !== last.who || now.count > last.count || (now.typing && !last.typing) || now.room < last.room)) toEnd();
    last = now;
  };
  new MutationObserver(follow).observe(root, { childList: true, subtree: true, attributes: true, attributeFilter: ['style', 'aria-label'] });

  // value: keyboard height as a fraction of the page height
  window.shadeKeyboard = (value) => {
    share = value;
    kb = Math.round(share * height);
    root.style.setProperty('--kb', kb + 'px');
    root.style.setProperty('--pen-gap', kb ? '8px' : '28px');
    lift();
    if (kb) { const end = performance.now() + 320, step = () => { toEnd(); if (performance.now() < end) requestAnimationFrame(step); }; step(); }
  };
  addEventListener('focusin', () => requestAnimationFrame(lift));

  // Android back: close whatever is on top. False means there is nothing left to close.
  window.shadeBack = () => {
    if (window.shadeCall && shadeCall.busy()) return false; // Leaves Shade, and the call goes on
    if (window.shadeView && shadeView.close()) return true;
    const bin = document.querySelector('[aria-label="Delete recording"]');
    if (bin) { bin.click(); return true; }
    const escape = (n) => n.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
    const sheet = shown('.sheet');
    if (sheet) {
      const up = sheet.querySelector('[aria-label="Back to settings"],[aria-label="Back"]');
      if (up) up.click(); else escape(sheet);
      return true;
    }
    const hidden = !shown('section.chat') && document.querySelector('[aria-label="Close hidden chats"]');
    if (hidden) { hidden.click(); return true; }
    const top = shown('section.chat') || document.querySelector('[aria-label="Search people and groups"]');
    if (top) escape(top);
    return !!top;
  };

  // Drop the launch screen once the first real frame is up, so nothing flashes
  const seen = new MutationObserver(() => {
    if (!document.querySelector('#dc-root h1')) return;
    seen.disconnect();
    document.fonts.load('600 40px Onest').finally(() => requestAnimationFrame(() => requestAnimationFrame(() => window.ShadeNative && ShadeNative.ready())));
  });
  seen.observe(root, { childList: true, subtree: true });
})();
