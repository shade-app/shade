/* Live data for the design, from the engine (Engine.kt). GPL-3.0-or-later. See LICENSE.
   Without the engine, or with ?demo, window.shade stays empty and the design shows its demo people. */
(() => {
  const native = window.ShadeNative;
  if (!native || !native.boot || /[?&]demo/.test(location.search)) return;

  const waiting = new Map(), heard = new Set();
  let next = 1;
  const shade = window.shade = {
    signedIn: false, me: {}, settings: {}, code: null, rooms: new Map(), people: new Map(), net: { online: true, relays: [] }, news: null, later: null,

    /** Asks the engine to do something. Answers with an object, which has .error if it failed. */
    call(name, args) {
      return new Promise((done) => { waiting.set(next, done); native.call(next, name, JSON.stringify(args || {})); next += 1; });
    },
    on(fn) { heard.add(fn); if (shade.early) { shade.early = false; setTimeout(() => fn({ t: 'all' }), 0); } if (shade.later) { const o = shade.later; shade.later = null; setTimeout(() => shade.push(o), 80); } return () => heard.delete(fn); },
    load() {
      const o = JSON.parse(native.boot());
      Object.assign(shade, { signedIn: o.signedIn, me: o.me || {}, settings: o.settings || {}, code: o.code || null, net: o.net || shade.net, news: o.news || null, calls: !!o.calls, ringing: o.call || null });
      shade.rooms = new Map((o.rooms || []).map((r) => [r.id, r]));
      shade.people = new Map((o.people || []).map((p) => [p.id, p]));
    },
    /** The app came back to the front: catch up on whatever happened meanwhile. */
    back() { if (!shade.signedIn) return; shade.load(); heard.forEach((fn) => fn({ t: 'all' })); shadeCall.take({ t: 'call', call: shade.ringing }); },
    push(o) {
      if (o.t === 'answer') { const done = waiting.get(o.id); waiting.delete(o.id); if (done) done(o.answer); return; }
      if (o.t === 'call' || o.t === 'loud') { if (o.t === 'call') shade.ringing = o.call; if (window.shadeCall) shadeCall.take(o); return; }
      if (o.t === 'room') { shade.rooms.set(o.room.id, o.room); o.people.forEach((p) => shade.people.set(p.id, p)); }
      if (o.t === 'person') shade.people.set(o.person.id, o.person);
      if (o.t === 'net') shade.net = o.net;
      if (o.t === 'me') shade.me = o.me;
      if (o.t === 'news') shade.news = o.news;
      if (!heard.size) { if (o.t === 'open' || o.t === 'link') shade.later = o; else shade.early = true; return; }
      heard.forEach((fn) => fn(o));
    },

    /** The picture somebody picked in Shade, or one worked out from their key. */
    face(p) {
      if (p && p.face) return [p.face, (p.face - 1) % 5];
      const n = parseInt(String(p && p.id || '0').replace(/[^0-9a-f]/g, '').slice(0, 8) || '0', 16);
      return [n % 997 + 1, n % 8];
    },
    called(id) {
      const r = shade.rooms.get(id), p = shade.people.get(id);
      if (p) return p.name;
      if (!r) return '';
      return r.title || r.members.map((m) => shade.called(m)).join(', ');
    },
    time(at) {
      const d = new Date(at * 1000), now = new Date(), days = Math.round((new Date(now).setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 864e5);
      if (now - d < 6e4) return 'now';
      if (days < 1) return String(d.getHours()).padStart(2, '0') + ':' + String(d.getMinutes()).padStart(2, '0');
      return days < 7 ? d.toLocaleDateString('en-GB', { weekday: 'short' }) : d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' });
    },
    day(at) {
      const d = new Date(at * 1000), days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 864e5);
      return days < 1 ? 'Today' : days < 2 ? 'Yesterday' : days < 7 ? d.toLocaleDateString('en-GB', { weekday: 'long' }) : d.toLocaleDateString('en-GB', { day: 'numeric', month: 'long' });
    },

    /** Rooms in the shape the design's own demo people have. */
    list(face) {
      const all = [...shade.rooms.values()].sort((a, b) => b.at - a.at).map((r) => {
        const group = r.members.length > 1, ids = r.thread.map((m) => m.id), at = new Map(ids.map((id, i) => [id, i])), marks = {}, moods = {}, mine = {};
        r.thread.forEach((m, i) => {
          if (m.mark === 'wait' || m.mark === 'fail') marks[i] = m.mark;
          if (m.mood) { moods[i] = m.mood; mine[i] = m.mine; }
        });
        return { name: r.id, title: shade.called(r.id), members: group ? r.members : undefined, pin: false, time: shade.time(r.at), day: shade.day(r.thread.length ? r.thread[0].at : r.at), unread: r.unread,
          stranger: r.ask ? 'ask' : '', ids, marks, moods, mine,
          thread: r.thread.map((m) => [m.from === '' ? 1 : group ? m.from : 0, m.text || '', { re: at.get(m.re), photo: m.photo ? '/photo/' + m.id : '', gif: m.gif || 0, voice: m.voice, peek: m.flag === 'peek', scratch: m.flag === 'scratch', edited: m.flag === 'edited', note: !!m.note }]), timer: r.timer || 0,
          ...face(...shade.face(group ? { id: r.id.slice(1) } : shade.people.get(r.id) || { id: r.id })) };
      });
      // Stands in when there is no chat to show yet
      return [...all, { name: '', title: '', pin: false, time: '', day: '', unread: false, stranger: 'find', ids: [], marks: {}, moods: {}, mine: {}, thread: [], ...face(1, 0) }];
    }
  };
  shade.load();
})();
