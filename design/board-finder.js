// Quick-jump finder for the 127-step user paths board (`/` or Cmd/Ctrl+K).
// Cut hint: delete design/board-finder.js and remove the {{FINDER}} / #find-btn seam in design/board.html + scripts/board.py.

export function filterSteps(items, query, limit = 8) {
  const q = String(query || '').trim().toLowerCase();
  if (!q) return items.slice(0, limit);
  const terms = q.split(/\s+/).filter(Boolean);
  const scored = [];
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    const id = it.idLower;
    const title = it.titleLower;
    const hay = it.haystack;
    let ok = true;
    for (let t = 0; t < terms.length; t++) {
      if (!hay.includes(terms[t])) { ok = false; break; }
    }
    if (!ok) continue;
    let score = 0;
    if (id === q) score += 1000;
    else if (id.startsWith(q)) score += 600;
    else if (title.startsWith(q)) score += 400;
    else if (title.includes(q)) score += 200;
    else score += 50;
    scored.push({ item: it, score, index: i });
  }
  scored.sort((a, b) => b.score - a.score || a.index - b.index);
  return scored.slice(0, limit).map(s => s.item);
}

export function initBoardFinder({ steps, go, focusReturn }) {
  const btn = document.getElementById('find-btn');
  const modal = document.getElementById('finder');
  const input = document.getElementById('finder-input');
  const list = document.getElementById('finder-list');
  if (!btn || !modal || !input || !list) return;

  const items = steps.map(el => {
    const label = el.querySelector('span')?.textContent || '';
    const id = el.id.slice(1);
    const note = el.dataset.note || '';
    const title = label.startsWith(id + ' ') ? label.slice(id.length + 1) : label;
    return {
      el,
      id,
      title,
      note,
      idLower: id.toLowerCase(),
      titleLower: title.toLowerCase(),
      haystack: `${id} ${title} ${note}`.toLowerCase(),
    };
  });

  let shown = [];
  let sel = 0;

  function render() {
    shown = filterSteps(items, input.value, 8);
    if (sel >= shown.length) sel = Math.max(0, shown.length - 1);
    list.textContent = '';
    if (!shown.length) {
      const empty = document.createElement('div');
      empty.className = 'finder-empty';
      empty.textContent = 'No matching steps';
      list.appendChild(empty);
      return;
    }
    shown.forEach((it, idx) => {
      const row = document.createElement('button');
      row.type = 'button';
      row.className = 'finder-row' + (idx === sel ? ' on' : '');
      row.setAttribute('role', 'option');
      row.setAttribute('aria-selected', idx === sel ? 'true' : 'false');
      const code = document.createElement('code');
      code.textContent = it.id;
      const body = document.createElement('span');
      const strong = document.createElement('b');
      strong.textContent = it.title;
      const small = document.createElement('small');
      small.textContent = it.note;
      body.append(strong, small);
      row.append(code, body);
      row.onmouseenter = () => { if (sel !== idx) { sel = idx; syncSelection(); } };
      row.onclick = () => pick(idx);
      list.appendChild(row);
    });
  }

  function syncSelection() {
    [...list.children].forEach((el, idx) => {
      el.classList.toggle('on', idx === sel);
      el.setAttribute('aria-selected', idx === sel ? 'true' : 'false');
    });
  }

  function open() {
    modal.hidden = false;
    input.value = '';
    sel = 0;
    render();
    input.focus();
  }

  function close() {
    if (modal.hidden) return;
    modal.hidden = true;
    focusReturn?.();
  }

  function pick(idx) {
    const hit = shown[idx];
    if (!hit) return;
    close();
    go(hit.el);
  }

  btn.onclick = open;
  modal.addEventListener('click', e => { if (e.target === modal) close(); });
  input.addEventListener('input', () => { sel = 0; render(); });
  input.addEventListener('keydown', e => {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); close(); }
    else if (e.key === 'ArrowDown') { e.preventDefault(); if (shown.length) { sel = (sel + 1) % shown.length; syncSelection(); } }
    else if (e.key === 'ArrowUp') { e.preventDefault(); if (shown.length) { sel = (sel - 1 + shown.length) % shown.length; syncSelection(); } }
    else if (e.key === 'Enter') { e.preventDefault(); pick(sel); }
  });

  addEventListener('keydown', e => {
    const tag = document.activeElement?.tagName;
    const typing = tag === 'INPUT' || tag === 'TEXTAREA';
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      modal.hidden ? open() : close();
      return;
    }
    if (!typing && !e.metaKey && !e.ctrlKey && !e.altKey && e.key === '/') {
      e.preventDefault();
      open();
    }
  });
}
