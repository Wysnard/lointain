// The Chrome Web Store: says "Lointain" where its install button says "Chrome".
// It touches only the text (and aria-label) of a button, and only when the whole text is one
// of the install button's states. The install itself is Chromium's own.
var STATE = /^(Add to|Adding to|Added to|Remove from|Removing from) Chrome(\s*(\.\.\.|\u2026))?$/;
var BUTTON = 'button, [role="button"]';
function relabel(s) {
  return STATE.test(s.trim()) ? s.replace('Chrome', 'Lointain') : null;
}
watch(function (n) {
  if (n.nodeType === 3) {
    var next = relabel(n.nodeValue);
    if (next !== null && n.parentElement && n.parentElement.closest(BUTTON)) n.nodeValue = next;
  } else if (n.matches(BUTTON)) {
    var label = n.getAttribute('aria-label');
    var fixed = label && relabel(label);
    if (fixed) n.setAttribute('aria-label', fixed);
  }
}, ['aria-label']);
