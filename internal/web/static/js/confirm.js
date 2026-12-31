(function () {
  // Closes the question that is open, if one is.
  var close = function () {};

  // `source` is what asks. Inside an open dialog the question goes into that
  // dialog: a modal one would cover it and leave it deaf.
  function showDialog(message, onConfirm, source) {
    close();
    var before = document.activeElement;

    var overlay = document.createElement('div');
    overlay.id = '_confirm-overlay';
    overlay.className = 'fixed inset-0 z-50 flex items-center justify-center bg-black/50 px-4';
    overlay.setAttribute('role', 'dialog');
    overlay.setAttribute('aria-modal', 'true');
    overlay.setAttribute('aria-labelledby', '_confirm-msg');
    overlay.innerHTML =
      '<div class="menu-panel max-w-sm w-full p-5">' +
        '<p class="text-text mb-5 leading-relaxed" id="_confirm-msg"></p>' +
        '<div class="flex justify-end gap-2">' +
          '<button id="_confirm-cancel" class="btn-secondary"></button>' +
          '<button id="_confirm-ok" class="btn bg-danger text-surface hover:opacity-90"></button>' +
        '</div>' +
      '</div>';

    overlay.querySelector('#_confirm-msg').textContent = message;
    // The labels come translated from <body data-confirm-ok/-cancel>.
    overlay.querySelector('#_confirm-cancel').textContent = document.body.dataset.confirmCancel;
    overlay.querySelector('#_confirm-ok').textContent = document.body.dataset.confirmOk;
    var host = (source && source.closest('dialog[open]')) || document.body;
    host.appendChild(overlay);

    var cancel = overlay.querySelector('#_confirm-cancel');
    var ok     = overlay.querySelector('#_confirm-ok');

    // Ahead of everything else: Escape closes the question and not what is under
    // it, and Tab stays between its two buttons.
    function keys(e) {
      if (e.key !== 'Escape' && e.key !== 'Tab') return;
      e.preventDefault();
      e.stopPropagation();
      if (e.key === 'Escape') dismiss();
      else (document.activeElement === cancel ? ok : cancel).focus();
    }
    close = function () {
      document.removeEventListener('keydown', keys, true);
      host.removeEventListener('close', close);
      overlay.remove();
    };
    // The dialog can close without a key, by the back gesture of a phone.
    if (host !== document.body) host.addEventListener('close', close);
    function dismiss() {
      close();
      if (before) before.focus();
    }

    document.addEventListener('keydown', keys, true);
    cancel.addEventListener('click', dismiss);
    ok.addEventListener('click', function () { close(); onConfirm(); });
    overlay.addEventListener('click', function (e) {
      if (e.target !== overlay) return;
      e.stopPropagation(); // or the menu that asked is closed by this same click
      dismiss();
    });
    cancel.focus();
  }

  // Intercept the submit of forms with data-confirm
  document.addEventListener('submit', function (e) {
    var msg = e.target.dataset.confirm;
    if (!msg) return;
    e.preventDefault();
    var form = e.target;
    showDialog(msg, function () {
      delete form.dataset.confirm;
      form.requestSubmit ? form.requestSubmit() : form.submit();
    }, form);
  }, true);

  // Intercept HTMX's hx-confirm
  document.addEventListener('htmx:confirm', function (e) {
    if (!e.detail.question) return;
    e.preventDefault();
    showDialog(e.detail.question, function () { e.detail.issueRequest(true); }, e.detail.elt);
  });

  // Expose showDialog globally for inline JS cases (recipes_list)
  window._showConfirm = showDialog;
})();
