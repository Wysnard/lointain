// Marks the page so a person (or a test) can see that an extension ran here. The popup can
// turn the mark off for one site.
(() => {
  if (document.getElementById("lointain-hello")) return;
  const m = document.createElement("div");
  m.id = "lointain-hello";
  m.textContent = "✓ extension running";
  m.setAttribute("data-lointain-extension", "hello");
  Object.assign(m.style, {
    position: "fixed", right: "14px", bottom: "14px", zIndex: 2147483647,
    font: "600 12px -apple-system, system-ui, sans-serif", color: "#0b0b0f",
    background: "#c6f36b", padding: "7px 11px", borderRadius: "999px",
    boxShadow: "0 6px 20px rgba(0,0,0,.25)", pointerEvents: "none",
  });
  document.documentElement.appendChild(m);
  document.documentElement.setAttribute("data-lointain-extension", "hello");
  const key = "off:" + location.host;
  chrome.storage.local.get(key).then((v) => { if (v[key] === true) m.style.display = "none"; });
})();
chrome.runtime.onMessage.addListener((m) => {
  // What the popup said it is about, for checks to read; the page itself is left alone.
  if (m && m.popupSaw) document.documentElement.dataset.lointainPopupSaw = m.popupSaw;
  if (m && typeof m.badge === "boolean") {
    const b = document.getElementById("lointain-hello");
    if (b) b.style.display = m.badge ? "" : "none";
  }
});
