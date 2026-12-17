// Runs in the Chrome Web Store's page (see webstore.rs): says "Lointain" where its install
// button says "Chrome". The store is a single-page app, so this watches the page for changes
// and matches on the words, never on class names, which Google can change at any time.
// It touches only the text (and aria-label) of a button, and only when the whole text is one
// of the install button's states. The install itself is Chromium's own.
(function () {
  if (window.__lointainStore) return;
  window.__lointainStore = true;
  var STATE = /^(Add to|Adding to|Added to|Remove from|Removing from) Chrome(\s*(\.\.\.|\u2026))?$/;
  var BUTTON = 'button, [role="button"]';
  function relabel(s) {
    var t = s.trim();
    return STATE.test(t) ? s.replace('Chrome', 'Lointain') : null;
  }
  function fixNode(text) {
    var next = relabel(text.nodeValue);
    if (next !== null && text.parentElement && text.parentElement.closest(BUTTON)) text.nodeValue = next;
  }
  function fixLabel(el) {
    var label = el.getAttribute('aria-label');
    var next = label && relabel(label);
    if (next) el.setAttribute('aria-label', next);
  }
  var watched = new WeakSet();
  function scan(root) {
    if (!watched.has(root)) {
      watched.add(root);
      new MutationObserver(schedule).observe(root, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ['aria-label'] });
    }
    var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (var n = walker.nextNode(); n; n = walker.nextNode()) {
      if (n.nodeType === 3) fixNode(n);
      else {
        if (n.matches(BUTTON)) fixLabel(n);
        if (n.shadowRoot) scan(n.shadowRoot);
      }
    }
  }
  var pending = false;
  function schedule() {
    if (pending) return;
    pending = true;
    setTimeout(function () { pending = false; scan(document); }, 30);
  }
  scan(document);
})();
