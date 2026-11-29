// Changes to a day that answer at once: removing an item or a cheat, saving the quantities of an
// item from its dialog, and moving an item from its menu. A removal, or a move to another day, hides
// the row the moment it is tapped; a save closes the dialog, and a move to another meal closes the
// menu, and both dim the row until the day comes back (the day a row went to is refreshed too). The request is kept in localStorage and sent in the
// background (one at a time, retried when the network is not there), and the day is taken from the
// server once the queue is empty, so the totals follow. The server answers 204 to the header
// X-Week-Queue instead of drawing the day. A form this file does not know (a meal, which asks to
// confirm; anything else) goes through htmx as before.
(function () {
  "use strict";
  var KEY = "nutreek.week.queue";
  var DEL = /^\/(meal-items|meal-cheat-items)\/(\d+)\/delete\?start=\d{4}-\d{2}-\d{2}$/;
  var PEOPLE = /^\/meal-items\/(\d+)\/people\?start=\d{4}-\d{2}-\d{2}$/;
  var MOVE = /^\/meal-items\/(\d+)\/move\?start=(\d{4}-\d{2}-\d{2})$/;
  var MOVE_BODY = /^(to_day=[0-6]|meal_id=\d+)$/;
  var DATE = /^\d{4}-\d{2}-\d{2}$/;
  var QTY = /^(\d+\.?\d*|\.\d+)$/;
  var TIMEOUT = 15000;
  var queue = load(), busy = false, wait = 1000, retry, refreshTimer, noteTimer, failing = "", arrivals = [];

  function known(path) { return DEL.test(path) || PEOPLE.test(path) || MOVE.test(path); }
  function valid(op) {
    return op && typeof op.path === "string" && known(op.path) && DATE.test(op.date || "") &&
      (op.body === undefined || typeof op.body === "string") &&
      (!MOVE.test(op.path) || MOVE_BODY.test(op.body || ""));
  }
  function load() {
    try {
      var a = JSON.parse(localStorage.getItem(KEY) || "[]");
      return Array.isArray(a) ? a.filter(valid) : [];
    } catch (e) { return []; }
  }
  function save() {
    try { localStorage.setItem(KEY, JSON.stringify(queue)); } catch (e) { /* private mode: the queue lives in this page only */ }
  }
  window.addEventListener("storage", function (e) {
    if (e.key === KEY && !busy) queue = load();
  });

  function csrf() {
    var f = document.querySelector("input[name=csrf_token]");
    return f ? f.value : "";
  }
  function plain(path) { return path.split("?")[0]; }

  // The row of a queued change, if the page has it.
  function rowOf(op) {
    var m = MOVE.exec(op.path);
    // Not li[data-id]: a cheat row carries the id of another table. Only an item has this menu.
    if (m) { var mb = document.querySelector('#day-panel [data-popover="move-menu-' + m[1] + '"]'); return mb ? mb.closest("li") : null; }
    var el = DEL.test(op.path)
      ? document.querySelector('form[action^="' + plain(op.path) + '"]')
      : document.querySelector('#day-panel button[hx-get^="' + plain(op.path) + '"]');
    return el ? el.closest("li") : null;
  }
  function paint(op) {
    var li = rowOf(op);
    if (!li) return;
    var moving = MOVE.test(op.path);
    if (moving || PEOPLE.test(op.path)) {
      // Saving or moving: the new figures, or the row in its new place, come with the day, and the
      // dialog or the menu must not open on the old ones meanwhile.
      li.querySelectorAll(".menu-panel").forEach(function (m) { m.classList.add("hidden"); });
      if (moving && op.body.indexOf("to_day=") === 0) { // it leaves this day: gone from it at once
        li.style.display = "none";
        li.dataset.removed = "1";
        return;
      }
      li.style.opacity = ".55";
      li.querySelectorAll('button[hx-get*="/people"], .item-actions button').forEach(function (b) { b.style.pointerEvents = "none"; });
      return;
    }
    li.style.display = "none";
    li.dataset.removed = "1";
    li.querySelectorAll(".menu-panel").forEach(function (m) { m.classList.add("hidden"); }); // the menu it was tapped in must not hold the refresh
  }
  function reapply() {
    queue.forEach(paint);
  }

  function note() {
    var el = document.querySelector("[data-week-sync]");
    if (!el) return;
    var n = queue.length;
    el.hidden = !(failing && n > 0);
    if (el.hidden) return;
    var t = failing === "auth" ? el.dataset.auth : (n === 1 ? el.dataset.one : el.dataset.many);
    el.textContent = t.replace("{n}", String(n));
  }
  // A change the server refused is undone by the day that follows: say so for a moment.
  function rejected() {
    var el = document.querySelector("[data-week-sync]");
    if (!el || !el.dataset.rejected) return;
    el.textContent = el.dataset.rejected;
    el.hidden = false;
    clearTimeout(noteTimer);
    noteTimer = setTimeout(note, 4000);
  }

  function schedule() {
    clearTimeout(retry);
    retry = setTimeout(send, wait);
    wait = Math.min(wait * 2, 30000);
  }

  // refresh takes the day the user is looking at, unless something is open on it.
  function refresh() {
    if (queue.length || busy) return;
    var cur = document.querySelector("#day-panel section[data-day]");
    var date = cur ? cur.getAttribute("data-day") : "";
    if (!DATE.test(date) || !window.htmx) return;
    var a = document.activeElement;
    if (document.querySelector("#modal-host dialog[open], #day-panel .menu-panel:not(.hidden), #day-panel .sortable-chosen") ||
        (a && a.matches && a.matches("#day-panel input, #day-panel select, #day-panel textarea"))) {
      clearTimeout(refreshTimer);
      refreshTimer = setTimeout(refresh, 2000);
      return;
    }
    var chain = window.htmx.ajax("GET", "/days/" + date, { target: "#day-panel", swap: "innerHTML" });
    // The days a row left or went to: their tabs and the week's figures come out of band, the card itself
    // is not needed. One after the other, because htmx keeps only the last of several waiting requests.
    arrivals.splice(0).forEach(function (d) {
      if (d === date) return;
      chain = Promise.resolve(chain).then(function () {
        return window.htmx.ajax("GET", "/days/" + d, { target: "#day-panel", swap: "none" });
      });
    });
  }
  // The days a sent move touched when it changed the day: the one the row left and the one it went to.
  // to_day counts from the Monday of the week.
  function arrived(op) {
    var m = MOVE.exec(op.path), t = m && /^to_day=([0-6])$/.exec(op.body);
    if (!t) return;
    var d = new Date(m[2] + "T00:00:00Z");
    d.setUTCDate(d.getUTCDate() + Number(t[1]));
    [op.date, d.toISOString().slice(0, 10)].forEach(function (iso) {
      if (arrivals.indexOf(iso) < 0) arrivals.push(iso);
    });
  }

  function drop() {
    queue.shift();
    save();
    wait = 1000;
    if (queue.length) { send(); return; }
    failing = "";
    note();
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(refresh, 150);
  }

  function send() {
    clearTimeout(retry);
    if (busy || !queue.length) return;
    var token = csrf();
    if (!token) return; // a page without forms: the next page that has the token sends it
    var op = queue[0];
    busy = true;
    var ctl = window.AbortController ? new AbortController() : null;
    var timer = ctl ? setTimeout(function () { ctl.abort(); }, TIMEOUT) : null;
    fetch(op.path, {
      method: "POST",
      credentials: "same-origin",
      redirect: "manual", // a session that expired answers with a redirect to the login: not a success
      keepalive: (op.body || "").length < 8000,
      signal: ctl ? ctl.signal : undefined,
      headers: { "Content-Type": "application/x-www-form-urlencoded", "X-Week-Queue": "1" },
      body: (op.body ? op.body + "&" : "") + "csrf_token=" + encodeURIComponent(token)
    }).then(function (r) {
      clearTimeout(timer);
      busy = false;
      if (r.status === 204) { arrived(op); drop(); return; }
      if (r.type === "opaqueredirect" || r.status === 401 || r.status === 403) { // signed out, or an old token
        failing = "auth"; note(); schedule(); return;
      }
      if (r.status >= 400 && r.status < 500) { // 404: it is gone already; any other 4xx will not be accepted
        var refused = !DEL.test(op.path) && (r.status !== 404 || MOVE.test(op.path)); // a move to a meal that is gone did not happen
        drop();
        if (refused) rejected();
        return;
      }
      failing = "net"; note(); schedule(); // 5xx
    }).catch(function () {
      clearTimeout(timer);
      busy = false;
      failing = "net";
      note();
      schedule();
    });
  }

  // The numbers of the dialog, as the server reads them (a comma or a dot, nothing else, at most
  // 100000): false when one is not, and the form then goes to the server, which answers in words.
  function numbersOk(f) {
    var ok = true;
    f.querySelectorAll("input[name=q_owner], input[name^=q_]").forEach(function (i) {
      var v = i.value.trim().replace(",", ".");
      if (v !== "" && !(QTY.test(v) && Number(v) <= 100000)) ok = false;
    });
    return ok;
  }

  // A change of the unit is read against the stored one, so a second try of the same request would
  // read it as a plain save: it goes to the server in the usual way, one try, no replay.
  function unitChanged(f) {
    var changed = false;
    f.querySelectorAll("input[name=qty_unit]").forEach(function (r) { if (r.checked !== r.defaultChecked) changed = true; });
    return changed;
  }

  function body(f) {
    var p = new URLSearchParams();
    new FormData(f).forEach(function (v, k) { if (typeof v === "string" && k !== "csrf_token") p.append(k, v); });
    return p.toString();
  }

  // Capture phase on the document: it runs before htmx, which listens on the form itself.
  document.addEventListener("submit", function (e) {
    var f = e.target;
    if (!f || !f.getAttribute) return;
    var action = f.getAttribute("action") || "";
    var del = DEL.test(action), ppl = PEOPLE.test(action), mv = MOVE.test(action);
    if (!del && !ppl && !mv) return;
    if (ppl && (!numbersOk(f) || unitChanged(f))) return;
    if (mv && !MOVE_BODY.test(body(f))) return;
    var section = f.closest("section[data-day]") || (ppl ? document.querySelector("#day-panel section[data-day]") : null);
    var date = section ? section.getAttribute("data-day") : "";
    if (!DATE.test(date)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (!busy) queue = load(); // another tab may have added or sent changes meanwhile
    var op = { path: action, date: date };
    if (ppl || mv) op.body = body(f);
    // A change not sent yet to the same row is replaced by this one; the one on its way stays.
    queue = queue.filter(function (o, i) { return o.path !== op.path || (i === 0 && busy); });
    queue.push(op);
    save();
    if (ppl) { var d = f.closest("dialog"); if (d && d.close) d.close(); }
    paint(op);
    clearTimeout(refreshTimer);
    send();
  }, true);

  document.addEventListener("htmx:afterSwap", function () { reapply(); note(); });
  window.addEventListener("online", function () { wait = 1000; send(); });
  document.addEventListener("visibilitychange", function () { if (document.visibilityState === "visible") { wait = 1000; send(); } });
  window.addEventListener("pageshow", function () { send(); });

  reapply();
  send();
})();
