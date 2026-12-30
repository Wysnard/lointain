// Quick-jump finder for the 127-step user paths board (`/` or Cmd/Ctrl+K).
// Cut hint: delete design/board-finder.js and remove the {{FINDER_*}} / #find-btn seam in design/board.html + scripts/board.py.

export function filterSteps(items, query, limit = 20) {
  const q = String(query || '').trim().toLowerCase();
  if (!q) return { items: items.slice(0, limit), total: items.length };
  const terms = q.split(/\s+/).filter(Boolean);
  const scored = [];
  for (let i = 0; i < items.length; i++) {
    const it = items[i];
    const id = it.idLower;
    const title = it.titleLower;
    const journey = it.journeyLower || '';
    const rowLower = it.rowLower || '';
    const hay = it.haystack;
    let ok = true;
    for (let t = 0; t < terms.length; t++) {
      if (!hay.includes(terms[t])) { ok = false; break; }
    }
    if (!ok) continue;
    let score = 0;
    if (id === q) score += 1000;
    else if (id.startsWith(q)) score += 700;
    else if (journey.startsWith(q) || journey.includes(q)) score += 520;
    else if (rowLower.startsWith(q) || rowLower.includes(q)) score += 480;
    else if (title.startsWith(q)) score += 420;
    else if (title.includes(q)) score += 250;
    else score += 50;
    // Prefer the opening step of a matched journey or sub-path row (e.g. "split view" -> 4.1, "download" -> 2C.1).
    if (journey.includes(q) && id.endsWith('.1') && !/[A-Z]/i.test(id)) score += 120;
    else if (rowLower.includes(q) && id.endsWith('.1')) score += 100;
    scored.push({ item: it, score, index: i });
  }
  scored.sort((a, b) => b.score - a.score || a.index - b.index);
  return { items: scored.slice(0, limit).map(s => s.item), total: scored.length };
}

export function initBoardFinder({ steps, go, focusReturn }) {
  const btn = document.getElementById('find-btn');
  const modal = document.getElementById('finder');
  const input = document.getElementById('finder-input');
  const closeBtn = document.getElementById('finder-close');
  const list = document.getElementById('finder-list');
  const foot = document.getElementById('finder-foot');
  if (!btn || !modal || !input || !list) return;

  const items = steps.map(el => {
    const label = el.querySelector('span')?.textContent || '';
    const id = el.id.slice(1);
    const note = el.dataset.note || '';
    const journey = el.dataset.journey || '';
    const rowName = el.dataset.row || '';
    const title = label.startsWith(id + ' ') ? label.slice(id.length + 1) : label;
    return {
      el,
      id,
      title,
      note,
      journey,
      idLower: id.toLowerCase(),
      titleLower: title.toLowerCase(),
      journeyLower: journey.toLowerCase(),
      rowLower: rowName.toLowerCase(),
      haystack: `${id} ${journey} ${rowName} ${title} ${note}`.toLowerCase(),
    };
  });

  let shown = [];
  let sel = 0;

  function render() {
    const result = filterSteps(items, input.value, 20);
    shown = result.items;
    if (sel >= shown.length) sel = Math.max(0, shown.length - 1);
    list.textContent = '';
    if (!shown.length) {
      const empty = document.createElement('div');
      empty.className = 'finder-empty';
      empty.textContent = 'No matching steps';
      list.appendChild(empty);
    } else {
      shown.forEach((it, idx) => {
        const row = document.createElement('button');
        row.type = 'button';
        row.tabIndex = -1;
        row.id = `finder-opt-${idx}`;
        row.className = 'finder-row' + (idx === sel ? ' on' : '');
        row.setAttribute('role', 'option');
        row.setAttribute('aria-selected', idx === sel ? 'true' : 'false');
        const code = document.createElement('code');
        code.textContent = it.id;
        const body = document.createElement('span');
        const head = document.createElement('div');
        head.className = 'finder-head';
        const strong = document.createElement('b');
        strong.textContent = it.title;
        head.append(strong);
        if (it.journey) {
          const pathTag = document.createElement('em');
          pathTag.className = 'finder-path';
          pathTag.style.fontStyle = 'normal';
          pathTag.textContent = it.journey.replace(/^\d+\s+/, '');
          head.append(pathTag);
        }
        const small = document.createElement('small');
        small.textContent = it.note;
        body.append(head, small);
        row.append(code, body);
        row.onmouseenter = () => { if (sel !== idx) { sel = idx; syncSelection(false); } };
        row.onclick = () => pick(idx);
        list.appendChild(row);
      });
    }
    if (foot) {
      const q = input.value.trim();
      const countText = result.total > shown.length
        ? `Showing ${shown.length} of ${result.total} steps`
        : `${result.total} ${result.total === 1 ? 'step' : 'steps'}`;
      foot.textContent = '';
      const left = document.createElement('span');
      left.textContent = q ? countText : `${shown.length} of ${result.total} steps · type to filter`;
      const keys = document.createElement('span');
      keys.className = 'finder-keys';
      keys.textContent = '↑↓ move · ↵ jump · esc close';
      foot.append(left, keys);
    }
  }

  function syncSelection(scroll = true) {
    [...list.children].forEach((el, idx) => {
      el.classList.toggle('on', idx === sel);
      el.setAttribute('aria-selected', idx === sel ? 'true' : 'false');
      if (scroll && idx === sel) el.scrollIntoView({ block: 'nearest' });
    });
    const active = list.children[sel];
    if (active && active.id) input.setAttribute('aria-activedescendant', active.id);
    else input.removeAttribute('aria-activedescendant');
  }

  let opener = null;

  function setBackgroundInert(on) {
    for (const child of document.body.children) {
      if (child !== modal) child.inert = on;
    }
  }

  function open() {
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    modal.hidden = false;
    input.setAttribute('aria-expanded', 'true');
    setBackgroundInert(true);
    input.value = '';
    sel = 0;
    render();
    syncSelection(false);
    input.focus({ preventScroll: true });
  }

  function close(restoreFocus = false) {
    if (modal.hidden) return;
    modal.hidden = true;
    input.setAttribute('aria-expanded', 'false');
    setBackgroundInert(false);
    if (restoreFocus) {
      const target = (opener && opener.isConnected && opener !== document.body) ? opener : btn;
      if (target && typeof target.focus === 'function') target.focus({ preventScroll: true });
      else focusReturn?.();
    } else {
      input.blur();
    }
    opener = null;
  }

  function pick(idx) {
    const hit = shown[idx];
    if (!hit) return;
    close(false);
    go(hit.el);
    if (typeof hit.el.focus === 'function') hit.el.focus({ preventScroll: true });
  }

  btn.onclick = open;
  if (closeBtn) closeBtn.onclick = () => close(true);
  modal.addEventListener('click', e => { if (e.target === modal) close(true); });
  input.addEventListener('input', () => { sel = 0; render(); syncSelection(false); });

  function handleModalKey(e) {
    if (modal.hidden) return;
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      e.stopPropagation();
      close(true);
      return;
    }
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === 'Tab') {
      // Keep focus trapped inside the modal dialog while allowing Tab / Shift+Tab to cycle
      // between the search input and the close button.
      e.preventDefault();
      e.stopPropagation();
      const focusables = [input, closeBtn].filter(el => el && !el.hidden && !el.disabled);
      if (focusables.length <= 1) {
        input.focus();
      } else {
        const idx = focusables.indexOf(document.activeElement);
        const next = idx === -1
          ? (e.shiftKey ? focusables.length - 1 : 0)
          : (idx + (e.shiftKey ? -1 : 1) + focusables.length) % focusables.length;
        focusables[next].focus();
      }
    } else if (e.key === 'ArrowDown') {
      e.preventDefault();
      e.stopPropagation();
      if (shown.length) { sel = (sel + 1) % shown.length; syncSelection(true); }
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      e.stopPropagation();
      if (shown.length) { sel = (sel - 1 + shown.length) % shown.length; syncSelection(true); }
    } else if (e.key === 'Enter') {
      e.preventDefault();
      e.stopPropagation();
      pick(sel);
    }
  }

  addEventListener('keydown', e => {
    if (!modal.hidden) {
      handleModalKey(e);
      return;
    }
    const tag = document.activeElement?.tagName;
    const typing = tag === 'INPUT' || tag === 'TEXTAREA';
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      open();
      return;
    }
    if (!typing && !e.metaKey && !e.ctrlKey && !e.altKey && e.key === '/') {
      e.preventDefault();
      open();
    }
  }, true);
}
