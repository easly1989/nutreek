// reorder.js: the shopping list in the user's own order (#231).
//  - «Reorder» shows an up and a down arrow on every row, for the keyboard and
//    for those who cannot drag; drag and drop is dnd.js (Sortable).
//  - An arrow moves the row one place and saves the order like a drag does.
//  - The meals of a template have their arrows always on; the one that would
//    leave the list is marked off, and the new place is said aloud.
(function () {
  "use strict";

  function markEnds(list) {
    var rows = list.children;
    Array.prototype.forEach.call(rows, function (row, i) {
      row.querySelectorAll("[data-move]").forEach(function (b) {
        var off = b.dataset.move === "up" ? i === 0 : i === rows.length - 1;
        b.setAttribute("aria-disabled", off ? "true" : "false");
      });
    });
  }

  // A drag changes which rows are at the ends (the event is Sortable's).
  document.addEventListener("end", function (evt) {
    if (evt.target instanceof Element && evt.target.matches('[data-sortable="slots"]')) markEnds(evt.target);
  });

  // An order that is kept answers 204. Anything else for the meals of a template (the
  // session has ended, and the answer is the sign-in page) shows what is kept.
  document.addEventListener("htmx:afterRequest", function (evt) {
    var elt = evt.detail && evt.detail.elt;
    if (elt && elt.matches && elt.matches('[data-sortable="slots"]') && evt.detail.xhr.status !== 204) window.location.reload();
  });

  document.addEventListener("click", function (evt) {
    var t = evt.target;
    if (!(t instanceof Element)) return;

    var toggle = t.closest("[data-reorder-toggle]");
    if (toggle) {
      var list = document.getElementById("shop-list");
      var on = list.toggleAttribute("data-reorder-on");
      toggle.setAttribute("aria-pressed", on ? "true" : "false");
      return;
    }

    var btn = t.closest("[data-move]");
    if (!btn) return;
    var li = btn.closest('li[data-id], [data-sortable="slots"] > [data-id]');
    var ul = li && li.parentElement;
    if (!ul || !ul.dataset.sortUrl) return;
    var other = btn.dataset.move === "up" ? li.previousElementSibling : li.nextElementSibling;
    if (!other) return;
    if (btn.dataset.move === "up") ul.insertBefore(li, other);
    else ul.insertBefore(other, li);
    btn.focus({ preventScroll: true });

    var ids = Array.from(ul.children).map(function (c) { return c.dataset.id; }).filter(Boolean);
    var slots = ul.dataset.sortable === "slots";
    if (slots) {
      markEnds(ul);
      var status = document.querySelector("[data-move-status]");
      var name = li.querySelector("[data-name]").textContent.trim();
      if (status) status.textContent = name + ", " + (ids.indexOf(li.dataset.id) + 1) + "/" + ids.length;
    }
    htmx.ajax("POST", ul.dataset.sortUrl, {
      // With the list as its source, an order that fails reloads the page (dnd.js).
      source: slots ? ul : undefined,
      target: ul,
      swap: "none",
      values: { ids: ids.join(",") },
      headers: { "X-CSRF-Token": ul.dataset.csrf },
    });
  });
})();
