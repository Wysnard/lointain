// The popup's title says which cookie its profile holds for the fixed pages ("JAR:work" in
// Work's jar), then it opens a tab on the same page server, as an extension may.
chrome.cookies.getAll({ domain: '127.0.0.1', name: 'lointain' }, (cs) => {
  document.title = 'JAR:' + (cs.length ? cs[0].value : 'none');
  chrome.tabs.query({ active: true, currentWindow: true }, (tabs) => {
    const base = tabs.length && tabs[0].url ? tabs[0].url : 'http://127.0.0.1:47183/';
    chrome.tabs.create({ url: new URL('/cookie.html?from=ext', base).href });
  });
});
