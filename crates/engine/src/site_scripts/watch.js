// The prelude every site script gets (see site_scripts.rs): `watch(visit, attributes)`.
// Calls `visit(node)` for every text node and every element of the page now, in open shadow
// roots too, and again for the whole page (debounced) after any change, so a single-page app that
// redraws is covered. `visit` must be idempotent: it is called on nodes it has already seen, and
// on its own edits. `attributes`: the attribute names whose change should also trigger a pass
// (none by default: a page that toggles classes all day would otherwise cost a pass each time).
// Match on words and roles, never on class names, which sites change.
function (visit, attributes) {
  var watched = new WeakSet();
  var pending = false;
  function scan(root) {
    if (!watched.has(root)) {
      watched.add(root);
      var options = { childList: true, subtree: true, characterData: true };
      if (attributes && attributes.length) {
        options.attributes = true;
        options.attributeFilter = attributes;
      }
      new MutationObserver(schedule).observe(root, options);
    }
    var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT);
    for (var n = walker.nextNode(); n; n = walker.nextNode()) {
      visit(n);
      if (n.nodeType === 1 && n.shadowRoot) scan(n.shadowRoot);
    }
  }
  function schedule() {
    if (pending) return;
    pending = true;
    setTimeout(function () { pending = false; scan(document); }, 30);
  }
  scan(document);
}
