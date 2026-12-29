// The page loads empty and white, and its own script gives it a size, a dark ground and words.
setTimeout(() => {
  document.body.style.cssText = "margin:0;width:480px;height:600px;background:#0f1525;color:#fff";
  document.body.textContent = "Drawn";
  document.title = "DRAWN";
}, 60);
