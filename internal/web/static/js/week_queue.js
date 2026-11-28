// Removing an item or a cheat from a day answers at once: the row goes the moment it is tapped, the
// request is kept in localStorage and sent in the background (one at a time, retried when the network
// is not there), and the day is taken from the server once the queue is empty, so the totals follow.
// The server answers 204 to the header X-Week-Queue instead of drawing the day. A form this file does
// not know (a meal, which asks to confirm; anything else) goes through htmx as before.
(function () {
  "use strict";
  var KEY = "nutreek.week.queue";
  var PATH = /^\/(meal-items|meal-cheat-items)\/(\d+)\/delete\?start=\d{4}-\d{2}-\d{2}$/;
  var DATE = /^\d{4}-\d{2}-\d{2}$/;
  var TIMEOUT = 15000;
  var queue = load(), busy = false, wait = 1000, retry, refreshTimer, failing = "";

  function valid(op) {
    return op && typeof op.path === "string" && PATH.test(op.path) && DATE.test(op.date || "");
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

  // The row of a queued removal, if the page has it.
  function rowOf(op) {
    var f = document.querySelector('form[action^="' + plain(op.path) + '"]');
    return f ? f.closest("li") : null;
  }
  function paint(op) {
    var li = rowOf(op);
    if (!li) return;
    li.style.display = "none";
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

  function schedule() {
    clearTimeout(retry);
    retry = setTimeout(send, wait);
    wait = Math.min(wait * 2, 30000);
  }

  // refresh takes the day the user is looking at, unless something is open on it.
  function refresh(date) {
    if (queue.length || busy) return;
    var cur = document.querySelector("#day-panel section[data-day]");
    if (!cur || cur.getAttribute("data-day") !== date || !window.htmx) return; // another day is on screen: it loads when opened
    var a = document.activeElement;
    if (document.querySelector("#modal-host dialog[open], #day-panel .menu-panel:not(.hidden), #day-panel .sortable-chosen") ||
        (a && a.matches && a.matches("#day-panel input, #day-panel select, #day-panel textarea"))) {
      clearTimeout(refreshTimer);
      refreshTimer = setTimeout(function () { refresh(date); }, 2000);
      return;
    }
    window.htmx.ajax("GET", "/days/" + date, { target: "#day-panel", swap: "innerHTML" });
  }

  function drop() {
    var done = queue.shift();
    save();
    wait = 1000;
    if (queue.length) { send(); return; }
    failing = "";
    note();
    clearTimeout(refreshTimer);
    refreshTimer = setTimeout(function () { refresh(done.date); }, 150);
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
      keepalive: true,
      signal: ctl ? ctl.signal : undefined,
      headers: { "Content-Type": "application/x-www-form-urlencoded", "X-Week-Queue": "1" },
      body: "csrf_token=" + encodeURIComponent(token)
    }).then(function (r) {
      clearTimeout(timer);
      busy = false;
      if (r.status === 204) { drop(); return; }
      if (r.type === "opaqueredirect" || r.status === 401 || r.status === 403) { // signed out, or an old token
        failing = "auth"; note(); schedule(); return;
      }
      if (r.status >= 400 && r.status < 500) { drop(); return; } // 404: it is gone already; any other 4xx will not be accepted
      failing = "net"; note(); schedule(); // 5xx
    }).catch(function () {
      clearTimeout(timer);
      busy = false;
      failing = "net";
      note();
      schedule();
    });
  }

  // Capture phase on the document: it runs before htmx, which listens on the form itself.
  document.addEventListener("submit", function (e) {
    var f = e.target;
    if (!f || !f.getAttribute) return;
    var action = f.getAttribute("action") || "";
    if (!PATH.test(action)) return;
    var section = f.closest("section[data-day]");
    var date = section ? section.getAttribute("data-day") : "";
    if (!DATE.test(date)) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (!busy) queue = load(); // another tab may have added or sent changes meanwhile
    var op = { path: action, date: date };
    if (!queue.some(function (o, i) { return o.path === op.path && !(i === 0 && busy); })) queue.push(op);
    save();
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
