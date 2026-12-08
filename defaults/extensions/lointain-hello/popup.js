// The popup of the page you are on: it names the site and turns the page's badge on or off
// there. Opened from Lointain's sidebar it is a panel over the page; the "current tab" it asks
// for is that page.
const el = (id) => document.getElementById(id);
chrome.tabs.query({ active: true, currentWindow: true }, async (tabs) => {
  const t = tabs && tabs[0];
  const host = t && t.url ? new URL(t.url).host : "";
  const what = t ? host || "this page" : "no tab";
  el("tab").textContent = !t ? "No page to work on" : host ? "On " + host : "On this page (it has no site)";
  document.title = "SAW:" + what + " shim=" + !!chrome.__lointain;
  if (!t) return;
  chrome.tabs.sendMessage(t.id, { popupSaw: what }).catch(() => {});
  const key = "off:" + host;
  const off = (await chrome.storage.local.get(key))[key] === true;
  el("on").checked = !off;
  el("on").disabled = !host;
  el("on").addEventListener("change", async () => {
    const hide = !el("on").checked;
    await chrome.storage.local.set({ [key]: hide });
    chrome.tabs.sendMessage(t.id, { badge: !hide }).catch(() => {});
  });
});
