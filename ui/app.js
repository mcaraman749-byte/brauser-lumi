'use strict';

// Интерфейс только рисует. Всё состояние живёт в Rust и приходит в lumi.receive().

const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const send = (message) => window.ipc?.postMessage(JSON.stringify(message));
const command = (name) => send({ type: 'command', name });

const EASE = 'cubic-bezier(.2, .8, .2, 1)';
const PANEL_WIDTH = 320;
const PRESETS = ['aurora', 'dawn', 'ocean', 'forest', 'dusk', 'graphite'];
const MODE_NAMES = { minimum: 'Минимум', balance: 'Баланс', maximum: 'Максимум' };
const MODE_ABOUT = {
  minimum: 'Фоновые вкладки засыпают через 30 секунд и выгружаются через 10 минут. В памяти не больше 3 вкладок, а ссылки, открытые в фоне, не грузятся, пока вы на них не перейдёте.',
  balance: 'Фоновые вкладки засыпают через 5 минут и выгружаются через час. В памяти до 10 вкладок.',
  maximum: 'Ничего не засыпает и не выгружается: переключение мгновенное, но памяти уходит больше всего.',
};

// Значки нарисованы здесь же: интерфейс ничего не грузит из сети.
const ICONS = {
  plus: 'M8 3v10M3 8h10',
  cross: 'M4 4l8 8M12 4l-8 8',
  minimize: 'M3 8h10',
  maximize: 'M3.5 3.5h9v9h-9z',
  restore: 'M3 5.5h7.5V13H3zM5.5 5.5V3H13v7.5h-2.5',
  back: 'M13 8H3.5M7.5 4l-4 4 4 4',
  forward: 'M3 8h9.5M8.5 4l4 4-4 4',
  reload: 'M12.8 8a4.8 4.8 0 1 1-1.5-3.5M11.8 2.2v2.7H9.1',
  star: 'M8 2.2l1.8 3.7 4 .6-2.9 2.8.7 4L8 11.4l-3.6 1.9.7-4-2.9-2.8 4-.6z',
  menu: 'M8 3.4v.2M8 7.9v.2M8 12.4v.2',
  search: 'M7 2.7a4.3 4.3 0 1 1 0 8.6 4.3 4.3 0 0 1 0-8.6zM10.2 10.2l3.3 3.3',
  lock: 'M3.5 7h9v6.5h-9zM5.5 7V5.2a2.5 2.5 0 0 1 5 0V7',
  warning: 'M8 2.5L14 13H2zM8 6.5v3M8 11.4v.1',
  speaker: 'M3 6h2.5L9 3.2v9.6L5.5 10H3zM11 5.8a3 3 0 0 1 0 4.4',
  muted: 'M3 6h2.5L9 3.2v9.6L5.5 10H3zM11 6.2l3.4 3.6M14.4 6.2L11 9.8',
  mask: 'M2 5.2c2-1.4 4-.8 6 0 2-.8 4-1.4 6 0 0 4.2-1.6 6.3-3.4 6.3-1.4 0-1.6-1.5-2.6-1.5s-1.2 1.5-2.6 1.5C3.6 11.5 2 9.4 2 5.2zM4.7 7.4h1.5M9.8 7.4h1.5',
  gear: 'M8 5.6a2.4 2.4 0 1 1 0 4.8 2.4 2.4 0 0 1 0-4.8zM8 2v1.8M8 12.2V14M2 8h1.8M12.2 8H14M3.8 3.8L5 5M11 11l1.2 1.2M12.2 3.8L11 5M5 11l-1.2 1.2',
  clock: 'M8 2.5a5.5 5.5 0 1 1 0 11 5.5 5.5 0 0 1 0-11zM8 5v3.2l2.2 1.3',
  image: 'M2.5 3h11v10h-11zM5.8 5.8v.2M3 12l3.4-3.4L9 11.2l2-2 2.5 2.5',
};

function icon(name) {
  const span = document.createElement('span');
  span.className = 'svg';
  // Только строки из таблицы выше — данные сайтов сюда не попадают.
  span.innerHTML = `<svg viewBox="0 0 16 16" aria-hidden="true"><path d="${ICONS[name]}"/></svg>`;
  return span;
}

function make(tag, className, text) {
  const element = document.createElement(tag);
  if (className) element.className = className;
  if (text !== undefined) element.textContent = text;
  return element;
}

const hostOf = (url) => {
  try {
    return new URL(url).hostname.replace(/^www\./, '');
  } catch {
    return url;
  }
};

const hue = (text) => [...text].reduce((h, c) => (h * 31 + c.codePointAt(0)) % 360, 7);

function letterTile(text, className) {
  // "ru.wikipedia.org": буква от названия сайта, а не от кода языка.
  const name = text.replace(/^[a-z]{2}\.(?=[^.]+\.[^.]+$)/, '');
  const tile = make('span', className, ([...name][0] || '?').toUpperCase());
  tile.style.background = `hsl(${hue(text)} 52% 44%)`;
  return tile;
}

const speed = () => {
  const value = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--speed'));
  return Number.isNaN(value) ? 1 : value;
};
const duration = (ms) => ms * speed();

const formatMemory = (mb) =>
  mb >= 1024
    ? `${(mb / 1024).toLocaleString('ru-RU', { maximumFractionDigits: 1 })} ГБ`
    : `${mb} МБ`;

let state = null;
const activeTab = () => state?.tabs.find((t) => t.id === state.active);
const isWeb = (tab) => !!tab && !tab.url.startsWith('lumi://');

/* ───────────── Вкладки ───────────── */

const strip = $('#strip');
const tabNodes = new Map();
let tabsRendered = false;
let drag = null;
let dragPending = false;

function createTab(id) {
  const element = make('div', 'tab');
  element.dataset.id = id;
  element.setAttribute('role', 'tab');
  element.tabIndex = 0;
  const audio = make('button', 'audio');
  audio.type = 'button';
  const close = make('button', 'close');
  close.type = 'button';
  close.title = 'Закрыть вкладку (Ctrl+W)';
  close.setAttribute('aria-label', 'Закрыть вкладку');
  close.append(icon('cross'));
  element.append(make('span', 'favicon'), make('span', 'title'), audio, close);
  return element;
}

function faviconFor(tab) {
  if (tab.loading) return make('span', 'spinner');
  if (tab.private) return icon('mask');
  if (tab.url === 'lumi://settings') return icon('gear');
  if (tab.url === 'lumi://history') return icon('clock');
  if (tab.url === 'lumi://bookmarks') return icon('star');
  if (!isWeb(tab)) return make('span', 'bulb');
  if (!tab.favicon) return letterTile(hostOf(tab.url), 'letter');
  const image = make('img');
  image.alt = '';
  image.referrerPolicy = 'no-referrer';
  image.onerror = () => image.replaceWith(letterTile(hostOf(tab.url), 'letter'));
  image.src = tab.favicon;
  return image;
}

function updateTab(element, tab) {
  const active = tab.id === state.active;
  element.classList.toggle('active', active);
  element.classList.toggle('pinned', tab.pinned);
  element.setAttribute('aria-selected', String(active));
  element.dataset.sleep = tab.sleep;

  const title = $('.title', element);
  if (title.textContent !== tab.title) title.textContent = tab.title;
  const note = { suspended: ', спит', unloaded: ', выгружена из памяти' }[tab.sleep] || '';
  element.title = tab.title + note;

  const look = [tab.loading, tab.private, tab.favicon, isWeb(tab) ? hostOf(tab.url) : tab.url].join('|');
  if (element.dataset.look !== look) {
    element.dataset.look = look;
    $('.favicon', element).replaceChildren(faviconFor(tab), make('span', 'moon'));
  }

  const audio = $('.audio', element);
  audio.hidden = !(tab.audible || tab.muted);
  const sound = tab.muted ? 'muted' : 'speaker';
  if (audio.dataset.sound !== sound) {
    audio.dataset.sound = sound;
    audio.title = tab.muted ? 'Включить звук' : 'Выключить звук';
    audio.setAttribute('aria-label', audio.title);
    audio.replaceChildren(icon(sound));
  }
}

const tabPositions = () =>
  new Map([...tabNodes].map(([id, el]) => [id, el.getBoundingClientRect().left]));

// Плавный переезд из старого места в новое.
function slideFrom(before) {
  for (const [id, element] of tabNodes) {
    if (!before.has(id)) continue;
    const delta = before.get(id) - element.getBoundingClientRect().left;
    if (Math.abs(delta) < 1) continue;
    element.animate([{ transform: `translateX(${delta}px)` }, { transform: 'none' }], {
      duration: duration(240),
      easing: EASE,
    });
  }
}

function animateIn(element) {
  const style = getComputedStyle(element);
  const pinned = element.classList.contains('pinned');
  const animation = element.animate(
    [
      { width: '0px', minWidth: '0px', paddingLeft: '0px', paddingRight: '0px', opacity: 0, transform: 'translateY(9px)' },
      { width: pinned ? '40px' : '224px', minWidth: '40px', paddingLeft: style.paddingLeft, paddingRight: style.paddingRight, opacity: 1, transform: 'none' },
    ],
    { duration: duration(260), easing: EASE },
  );
  // Пока вкладка росла, прокрутить до неё было нельзя.
  animation.finished.then(revealActive, () => {});
}

function revealActive() {
  tabNodes.get(state?.active)?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  followLamp();
}

function animateOut(element) {
  const width = `${element.getBoundingClientRect().width}px`;
  element.classList.add('closing');
  element.classList.remove('active');
  const animation = element.animate(
    [
      { width, minWidth: width, flexShrink: 0, opacity: 1 },
      { width: '0px', minWidth: '0px', flexShrink: 0, paddingLeft: '0px', paddingRight: '0px', marginRight: '-3px', opacity: 0, transform: 'translateY(9px)' },
    ],
    { duration: duration(200), easing: EASE, fill: 'forwards' },
  );
  const remove = () => {
    element.remove();
    followLamp();
  };
  animation.finished.then(remove, remove);
}

function renderTabs() {
  if (drag?.sorting) {
    dragPending = true;
    return;
  }
  const wanted = new Set(state.tabs.map((t) => t.id));
  const oldOrder = [...tabNodes.keys()].filter((id) => wanted.has(id));
  const newOrder = state.tabs.map((t) => t.id).filter((id) => tabNodes.has(id));
  const domOrder = $$('.tab:not(.closing)', strip)
    .map((el) => Number(el.dataset.id))
    .filter((id) => wanted.has(id));
  const reordered = oldOrder.length > 1 && domOrder.join() !== newOrder.join();
  const before = reordered ? tabPositions() : null;

  for (const [id, element] of tabNodes) {
    if (!wanted.has(id)) {
      tabNodes.delete(id);
      animateOut(element);
    }
  }

  const fresh = [];
  let cursor = strip.firstElementChild;
  for (const tab of state.tabs) {
    let element = tabNodes.get(tab.id);
    if (!element) {
      element = createTab(tab.id);
      tabNodes.set(tab.id, element);
      fresh.push(element);
    }
    updateTab(element, tab);
    while (cursor?.classList.contains('closing')) cursor = cursor.nextElementSibling;
    if (element === cursor) cursor = cursor.nextElementSibling;
    else strip.insertBefore(element, cursor);
  }

  if (before) slideFrom(before);
  if (tabsRendered) fresh.forEach(animateIn);
  tabsRendered = true;
  followLamp();
}

/*
 * Лампа под активной вкладкой. При переключении плавно переезжает, а пока
 * вкладки сдвигаются или меняют ширину, держится ровно под своей.
 */
const lamp = $('#lamp');
let lampFrame = 0;
let lampUntil = 0;
let lampId = null;
let lampX = null;
let lampWidth = 0;
let lampLag = 0; // насколько лампа ещё не доехала
let lampStretch = 0;

function followLamp() {
  lampUntil = performance.now() + 600;
  if (!lampFrame) lampFrame = requestAnimationFrame(moveLamp);
}

function moveLamp(now) {
  lampFrame = 0;
  const active = tabNodes.get(state?.active);
  if (!active) {
    lamp.style.width = '0';
    return;
  }
  const wrap = $('#stripWrap').getBoundingClientRect();
  const rect = active.getBoundingClientRect();
  const inset = Math.min(16, rect.width * 0.22);
  const x = rect.left - wrap.left + inset;
  const width = Math.max(0, rect.width - inset * 2);

  if (lampId !== state.active) {
    if (lampX !== null) {
      lampLag = lampX - x;
      lampStretch = lampWidth - width;
    }
    lampId = state.active;
  }
  const keep = speed() === 0 ? 0 : 1 - Math.min(1, 0.2 / speed());
  lampLag *= keep;
  lampStretch *= keep;
  lampX = x + lampLag;
  lampWidth = Math.max(0, width + lampStretch);
  lamp.style.transform = `translateX(${lampX}px)`;
  lamp.style.width = `${lampWidth}px`;

  const settled = Math.abs(lampLag) < 0.5 && Math.abs(lampStretch) < 0.5;
  if (!settled || now < lampUntil) lampFrame = requestAnimationFrame(moveLamp);
}

/* Перетаскивание вкладок */

function beginSort() {
  const items = state.tabs.map((tab) => {
    const element = tabNodes.get(tab.id);
    const rect = element.getBoundingClientRect();
    return { element, id: tab.id, pinned: tab.pinned, left: rect.left, width: rect.width };
  });
  const from = items.findIndex((item) => item.id === drag.id);
  if (from < 0) return false;
  const zone = items.filter((item) => item.pinned === items[from].pinned);
  Object.assign(drag, {
    sorting: true,
    items,
    from,
    to: from,
    first: items.indexOf(zone[0]),
    last: items.indexOf(zone[zone.length - 1]),
  });
  drag.element.classList.add('dragging');
  strip.classList.add('sorting');
  return true;
}

function updateSort(shift) {
  const { items, from, first, last } = drag;
  const self = items[from];
  const min = items[first].left - self.left;
  const max = items[last].left + items[last].width - self.left - self.width;
  const dx = Math.max(min, Math.min(shift, max));
  self.element.style.transform = `translateX(${dx}px)`;

  const center = self.left + self.width / 2 + dx;
  let to = from;
  for (let i = first; i <= last; i += 1) {
    const middle = items[i].left + items[i].width / 2;
    if (i < from && center <= middle + 1) to = Math.min(to, i);
    if (i > from && center >= middle - 1) to = Math.max(to, i);
  }
  drag.to = to;

  const room = self.width + 3;
  items.forEach((item, i) => {
    if (i === from) return;
    let offset = 0;
    if (i > from && i <= to) offset = -room;
    if (i < from && i >= to) offset = room;
    item.element.style.transform = offset ? `translateX(${offset}px)` : '';
  });
  followLamp();
}

function endDrag(cancelled) {
  const finished = drag;
  drag = null;
  if (!finished?.sorting) return;
  const { items, from, to, id, element } = finished;
  const visual = tabPositions();
  strip.classList.remove('sorting');
  element.classList.remove('dragging');
  items.forEach((item) => { item.element.style.transform = ''; });

  if (!cancelled && to !== from) {
    const order = items.map((item) => item.element);
    order.splice(to, 0, ...order.splice(from, 1));
    order.forEach((el) => strip.append(el));
    if (state.tabs[from]?.id === id) state.tabs.splice(to, 0, ...state.tabs.splice(from, 1));
    send({ type: 'move', id, index: to });
  }
  slideFrom(visual);
  if (dragPending) {
    dragPending = false;
    renderTabs();
  }
  followLamp();
}

const tabFrom = (event) => event.target.closest('.tab:not(.closing)');

strip.addEventListener('pointerdown', (event) => {
  const element = tabFrom(event);
  if (!element) return;
  if (event.button === 1) event.preventDefault();
  if (event.button !== 0 || event.target.closest('button')) return;
  const id = Number(element.dataset.id);
  if (id !== state.active) send({ type: 'activate', id });
  drag = { id, element, startX: event.clientX, sorting: false };
  element.setPointerCapture(event.pointerId);
});
window.addEventListener('pointermove', (event) => {
  if (!drag) return;
  const shift = event.clientX - drag.startX;
  if (!drag.sorting && (Math.abs(shift) < 6 || !beginSort())) return;
  updateSort(shift);
});
window.addEventListener('pointerup', () => endDrag(false));
window.addEventListener('pointercancel', () => endDrag(true));

strip.addEventListener('click', (event) => {
  const element = tabFrom(event);
  if (!element) return;
  const id = Number(element.dataset.id);
  if (event.target.closest('.close')) send({ type: 'close', id });
  else if (event.target.closest('.audio')) send({ type: 'mute', id });
});
strip.addEventListener('auxclick', (event) => {
  const element = tabFrom(event);
  if (element && event.button === 1) send({ type: 'close', id: Number(element.dataset.id) });
});
strip.addEventListener('contextmenu', (event) => {
  event.preventDefault();
  const element = tabFrom(event);
  if (element) send({ type: 'tabMenu', id: Number(element.dataset.id) });
});
strip.addEventListener('keydown', (event) => {
  const element = tabFrom(event);
  if (element && event.target === element && (event.key === 'Enter' || event.key === ' ')) {
    event.preventDefault();
    send({ type: 'activate', id: Number(element.dataset.id) });
  }
});
strip.addEventListener('scroll', followLamp);
// Когда вкладок слишком много, полоса листается колесом.
strip.addEventListener('wheel', (event) => {
  if (!event.ctrlKey) strip.scrollLeft += event.deltaY || event.deltaX;
}, { passive: true });
window.addEventListener('resize', followLamp);

/* ───────────── Окно ───────────── */

document.addEventListener('mousedown', (event) => {
  if (event.button !== 0 || !event.target.hasAttribute?.('data-drag')) return;
  event.preventDefault();
  send({ type: 'window', action: event.detail === 2 ? 'maximize' : 'drag' });
});
$$('[data-window]').forEach((button) => {
  button.addEventListener('click', () => send({ type: 'window', action: button.dataset.window }));
});
$$('#resizers [data-edge]').forEach((handle) => {
  handle.addEventListener('mousedown', (event) => {
    if (event.button !== 0) return;
    event.preventDefault();
    send({ type: 'window', action: 'resize', edge: handle.dataset.edge });
  });
});

/* ───────────── Адресная строка ───────────── */

const address = $('#address');
let editing = false;
let keepValue = false;
let selectOnMouseUp = false;

const fullAddress = () => {
  const tab = activeTab();
  return !tab || tab.url === 'lumi://newtab' ? '' : tab.url;
};
// Русские буквы в адресе показываем буквами. Пробелы и невидимые знаки не раскодируем.
const readable = (url) => url.replace(/(?:%[89A-F][0-9A-F])+/gi, (run) => {
  try {
    const text = decodeURIComponent(run);
    return /^[\p{L}\p{M}\p{N}]+$/u.test(text) ? text : run;
  } catch {
    return run;
  }
});
const shortAddress = (url) =>
  readable(url.replace(/^https:\/\/([^/]+)\/$/, '$1').replace(/^https:\/\//, ''));

address.addEventListener('focus', () => {
  if (!editing) address.value = fullAddress();
  address.select();
  selectOnMouseUp = true;
});
address.addEventListener('mouseup', (event) => {
  if (selectOnMouseUp) event.preventDefault();
  selectOnMouseUp = false;
});
address.addEventListener('blur', () => {
  selectOnMouseUp = false;
  // Окно потеряло фокус, а поле всё ещё выбрано: набранное не трогаем.
  if (document.activeElement === address) return;
  editing = false;
  if (!keepValue) address.value = shortAddress(fullAddress());
});
address.addEventListener('input', (event) => {
  editing = true;
  // Дописываем знакомый сайт прямо в строке.
  if (event.inputType?.startsWith('delete') || event.isComposing) return;
  const typed = address.value;
  if (!typed || /\s/.test(typed) || address.selectionStart !== typed.length) return;
  const lower = typed.toLowerCase();
  const match = state.completions.find((site) => site.length > typed.length && site.startsWith(lower));
  if (!match) return;
  address.value = typed + match.slice(typed.length);
  address.setSelectionRange(typed.length, address.value.length);
});
address.addEventListener('keydown', (event) => {
  if (event.key !== 'Escape') return;
  event.stopPropagation();
  editing = false;
  address.value = fullAddress();
  address.select();
});
$('#omnibox').addEventListener('submit', (event) => {
  event.preventDefault();
  const input = address.value.trim();
  if (!input) return;
  send({ type: 'navigate', input });
  editing = false;
  keepValue = true;
  address.blur();
  keepValue = false;
});

$('#homeSearch').addEventListener('submit', (event) => {
  event.preventDefault();
  const field = $('#homeInput');
  if (field.value.trim()) send({ type: 'navigate', input: field.value });
  field.value = '';
});

$('#reload').addEventListener('click', () => command(activeTab()?.loading ? 'stop' : 'reload'));
$$('#toolbar [data-command], #tabbar [data-command], #homeCustomize').forEach((button) => {
  button.addEventListener('click', () => command(button.dataset.command));
});

function renderToolbar(switched) {
  const tab = activeTab();
  const web = isWeb(tab);
  $('#back').disabled = !state.canBack;
  $('#forward').disabled = !state.canForward;

  const reload = $('#reload');
  reload.disabled = !web;
  const reloadIcon = tab?.loading ? 'cross' : 'reload';
  if (reload.dataset.shown !== reloadIcon) {
    reload.dataset.shown = reloadIcon;
    reload.replaceChildren(icon(reloadIcon));
    reload.title = tab?.loading ? 'Остановить' : 'Обновить (F5)';
  }

  document.body.classList.toggle('loading', !!tab?.loading);
  document.body.classList.toggle('private', !!tab?.private);

  if (switched) editing = false;
  if (!editing) {
    const url = fullAddress();
    address.value = document.activeElement === address && !switched ? url : shortAddress(url);
  }

  let look = 'search';
  if (web && tab.url.startsWith('https://')) look = 'lock';
  if (web && tab.url.startsWith('http://')) look = 'warning';
  const info = $('#siteInfo');
  const label = tab?.private ? 'Приватно' : look === 'warning' ? 'Не защищено' : '';
  info.classList.toggle('insecure', look === 'warning');
  info.replaceChildren(icon(tab?.private ? 'mask' : look), ...(label ? [make('span', '', label)] : []));

  const star = $('#star');
  star.hidden = !web;
  star.classList.toggle('on', state.bookmarked);
  star.title = state.bookmarked ? 'Убрать из закладок (Ctrl+D)' : 'В закладки (Ctrl+D)';

  const { memory, settings } = state;
  $('#memoryText').textContent =
    settings.showMemory && memory.used != null ? formatMemory(memory.used) : MODE_NAMES[settings.memoryMode];
}

let bookmarksKey = '';
function renderBookmarksBar() {
  const bar = $('#bookmarksBar');
  bar.hidden = !state.settings.bookmarksBar;
  const key = JSON.stringify(state.bookmarks);
  if (bar.hidden || key === bookmarksKey) return;
  bookmarksKey = key;
  if (!state.bookmarks.length) {
    bar.replaceChildren(make('span', 'empty', 'Нажмите звёздочку в адресной строке, и сайт появится здесь.'));
    return;
  }
  bar.replaceChildren(...state.bookmarks.map((site) => {
    const button = linkButton(site.url, '');
    button.title = `${site.title}\n${site.url}`;
    button.append(letterTile(hostOf(site.url), 'tab-letter'), make('span', '', site.title || hostOf(site.url)));
    return button;
  }));
}

// Щелчок открывает здесь, Ctrl или средняя кнопка — в новой вкладке.
function linkButton(url, className) {
  const button = make('button', className);
  button.type = 'button';
  button.addEventListener('click', (event) => {
    send({ type: 'open', url, newTab: event.ctrlKey || event.shiftKey, background: event.ctrlKey });
  });
  button.addEventListener('auxclick', (event) => {
    if (event.button === 1) send({ type: 'open', url, newTab: true, background: true });
  });
  button.addEventListener('mousedown', (event) => {
    if (event.button === 1) event.preventDefault();
  });
  return button;
}

/* ───────────── Страницы ───────────── */

let currentPage = '';

function renderPage(switched) {
  const tab = activeTab();
  const page = !tab || isWeb(tab) ? 'web' : tab.url.slice('lumi://'.length);
  const changed = page !== currentPage || switched;
  currentPage = page;
  for (const section of $$('#pages > .page')) section.hidden = section.id !== `page-${page}`;

  const section = $(`#page-${page}`);
  if (changed && section && page !== 'web') {
    section.classList.remove('enter');
    void section.offsetWidth; // перезапуск анимации
    section.classList.add('enter');
  }
  if (page === 'newtab') renderNewTab();
  if (page === 'history' && changed) requestHistory();
  if (page === 'bookmarks') renderBookmarkList();
  if (page === 'settings') renderThumbs();
}

let wallpaperKey = '';

function currentWallpaper() {
  const s = state.settings;
  if (!s.slideshow) return s.wallpaper;
  const list = s.wallpaperRev ? [...PRESETS, 'custom'] : PRESETS;
  return list[Math.floor(Date.now() / (s.slideshowMinutes * 60000)) % list.length];
}

function renderWallpaper() {
  const s = state.settings;
  const dim = s.wallpaperDim / 100;
  $('#wallpaperShade').style.background =
    `linear-gradient(rgba(6, 8, 20, ${Math.min(0.9, 0.14 + dim)}), rgba(6, 8, 20, ${Math.min(0.94, 0.32 + dim)}))`;

  const name = currentWallpaper();
  const key = [name, s.solidColor, s.wallpaperRev].join('|');
  if (key === wallpaperKey) return;
  wallpaperKey = key;

  const layer = make('div');
  if (name === 'solid') layer.style.backgroundColor = s.solidColor;
  else if (name === 'custom') layer.style.backgroundImage = `url("wallpaper?rev=${s.wallpaperRev}")`;
  else if (name === 'windows') {
    layer.style.backgroundColor = '#2b4a7a';
    layer.style.backgroundImage = 'url("windows-wallpaper")';
  } else layer.className = `wp-${name}`;

  $('#wallpaper').append(layer);
  layer.animate([{ opacity: 0 }, { opacity: 1 }], { duration: duration(700) }).finished.then(() => {
    while (layer.isConnected && layer.previousElementSibling) layer.previousElementSibling.remove();
  }, () => {});
}

function renderClock() {
  const now = new Date();
  $('#clock').textContent = now.toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' });
  $('#date').textContent = now.toLocaleDateString('ru-RU', { weekday: 'long', day: 'numeric', month: 'long' });
}

let shortcutsKey = '';

function renderNewTab() {
  const { settings, memory } = state;
  const tab = activeTab();
  renderWallpaper();
  renderClock();
  $('#clockBlock').hidden = !settings.showClock || tab.private;
  $('#privateNote').hidden = !tab.private;

  const box = $('#shortcuts');
  box.hidden = !settings.showShortcuts || tab.private;
  const known = new Set(state.bookmarks.map((b) => hostOf(b.url)));
  const sites = [...state.bookmarks, ...state.topSites.filter((s) => !known.has(hostOf(s.url)))].slice(0, 10);
  const key = JSON.stringify(sites);
  if (key !== shortcutsKey) {
    shortcutsKey = key;
    box.replaceChildren(...sites.map((site) => {
      const button = linkButton(site.url, '');
      button.title = site.url;
      button.append(letterTile(hostOf(site.url), 'tile'), make('span', 'name', site.title || hostOf(site.url)));
      return button;
    }));
    if (!sites.length) {
      box.append(make('p', 'empty', 'Добавляйте сайты звёздочкой в адресной строке — они появятся здесь.'));
    }
  }

  const used = settings.showMemory && memory.used != null ? `, ${formatMemory(memory.used)}` : '';
  $('#homeMemory').replaceChildren(
    make('span', 'bulb'),
    make('span', '', `${MODE_NAMES[settings.memoryMode]}${used}. Работают: ${memory.live}, спят: ${memory.suspended}, выгружены: ${memory.unloaded}`),
  );
}

setInterval(() => {
  if (state && currentPage === 'newtab') {
    renderClock();
    renderWallpaper();
  }
}, 5000);

/* История и закладки */

function requestHistory() {
  send({ type: 'getHistory', query: $('#historySearch').value });
}

let searchTimer = 0;
$('#historySearch').addEventListener('input', () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(requestHistory, 150);
});

function dayLabel(date) {
  const today = new Date();
  const yesterday = new Date(today);
  yesterday.setDate(today.getDate() - 1);
  if (date.toDateString() === today.toDateString()) return 'Сегодня';
  if (date.toDateString() === yesterday.toDateString()) return 'Вчера';
  const year = date.getFullYear() === today.getFullYear() ? undefined : 'numeric';
  return date.toLocaleDateString('ru-RU', { weekday: 'long', day: 'numeric', month: 'long', year });
}

function listRow(url, title, time, onRemove) {
  const row = make('div', 'item');
  const open = linkButton(url, 'open');
  if (time) open.append(make('time', '', time));
  open.append(make('span', 'name', title || url), make('span', 'host', hostOf(url)));
  open.title = url;
  const remove = make('button', 'icon-btn');
  remove.type = 'button';
  remove.title = 'Удалить';
  remove.setAttribute('aria-label', 'Удалить');
  remove.append(icon('cross'));
  remove.addEventListener('click', () => onRemove(row));
  row.append(open, remove);
  return row;
}

function renderHistory(visits) {
  const list = $('#historyList');
  list.replaceChildren();
  if (!visits.length) {
    const text = $('#historySearch').value
      ? 'Ничего не найдено. Попробуйте другое слово.'
      : 'История пуста. Открытые сайты появятся здесь.';
    list.append(make('p', 'empty-state', text));
    return;
  }
  let day = '';
  for (const visit of visits) {
    const date = new Date(visit.time * 1000);
    const label = dayLabel(date);
    if (label !== day) {
      day = label;
      list.append(make('h2', 'day', label));
    }
    const time = date.toLocaleTimeString('ru-RU', { hour: '2-digit', minute: '2-digit' });
    list.append(listRow(visit.url, visit.title, time, (row) => {
      send({ type: 'removeHistory', url: visit.url, time: visit.time });
      row.remove();
    }));
  }
}

function renderBookmarkList() {
  const list = $('#bookmarkList');
  list.replaceChildren(...state.bookmarks.map((site) =>
    listRow(site.url, site.title, '', () => send({ type: 'removeBookmark', url: site.url }))));
  if (!state.bookmarks.length) {
    list.append(make('p', 'empty-state', 'Закладок пока нет. Откройте сайт и нажмите Ctrl+D.'));
  }
}

/* ───────────── Настройки ───────────── */

function renderThumbs() {
  const s = state.settings;
  $('#solidThumb').style.backgroundColor = s.solidColor;
  $('#windowsThumb').style.backgroundImage = 'url("windows-wallpaper")';
  $('#customThumb').style.backgroundImage = s.wallpaperRev ? `url("wallpaper?rev=${s.wallpaperRev}")` : '';
  $('input[name="wallpaper"][value="custom"]').disabled = !s.wallpaperRev;
}

function syncControls() {
  const s = state.settings;
  for (const control of $$('[data-key]')) {
    const value = s[control.dataset.key];
    if (control.tagName === 'FIELDSET') {
      for (const radio of $$('input', control)) radio.checked = radio.value === String(value);
    } else if (control.type === 'checkbox') {
      control.checked = value;
    } else if (control !== document.activeElement) {
      control.value = Array.isArray(value) ? value.join('\n') : value;
    }
  }
  const manual = s.suspendMinutes || s.discardMinutes || s.maxLoadedTabs;
  const about = MODE_ABOUT[s.memoryMode] + (manual ? ' Сейчас часть правил заменена вашими числами из настроек.' : '');
  $$('.mode-description').forEach((p) => { p.textContent = about; });
}

document.addEventListener('change', (event) => {
  const control = event.target.closest('[data-key]');
  if (!control) return;
  const key = control.dataset.key;
  let value = event.target.value;
  if (control.dataset.type === 'bool') value = value === 'true';
  else if (control.type === 'checkbox') value = control.checked;
  else if (control.type === 'number' || control.type === 'range') {
    const min = Number(control.min);
    const max = Number(control.max);
    value = Math.min(max, Math.max(min, Math.round(Number(control.value) || 0)));
    control.value = value;
  } else if (key === 'neverSleep') {
    value = control.value.split(/[\s,;]+/).filter(Boolean);
  }
  send({ type: 'setSetting', key, value });
});

$$('[data-goto]').forEach((button) => {
  button.addEventListener('click', () => {
    document.getElementById(button.dataset.goto)
      .scrollIntoView({ behavior: speed() ? 'smooth' : 'auto', block: 'start' });
  });
});
$$('.side [data-command]').forEach((button) => {
  button.addEventListener('click', () => command(button.dataset.command));
});

// Удаление данных — в два нажатия, без всплывающих окон.
$$('[data-clear]').forEach((button) => {
  const label = button.textContent;
  let timer = 0;
  const reset = () => {
    button.classList.remove('confirming');
    button.textContent = label;
  };
  button.addEventListener('click', () => {
    clearTimeout(timer);
    if (!button.classList.contains('confirming')) {
      button.classList.add('confirming');
      button.textContent = 'Нажмите ещё раз';
      timer = setTimeout(reset, 4000);
      return;
    }
    send({ type: 'clearData', [button.dataset.clear]: true });
    button.classList.remove('confirming');
    button.textContent = button.dataset.done;
    timer = setTimeout(reset, 2500);
  });
});

$('#pickWallpaper').addEventListener('click', () => $('#wallpaperFile').click());
$('#wallpaperFile').addEventListener('change', async (event) => {
  const file = event.target.files[0];
  event.target.value = '';
  if (!file) return;
  const error = $('#wallpaperError');
  error.hidden = true;
  try {
    const picture = await createImageBitmap(file);
    // Больше экрана хранить незачем: лишние пиксели только едят память.
    const scale = Math.min(1, Math.max(
      (screen.width * devicePixelRatio) / picture.width,
      (screen.height * devicePixelRatio) / picture.height,
    ));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(picture.width * scale));
    canvas.height = Math.max(1, Math.round(picture.height * scale));
    canvas.getContext('2d').drawImage(picture, 0, 0, canvas.width, canvas.height);
    picture.close();
    send({ type: 'uploadWallpaper', data: canvas.toDataURL('image/jpeg', 0.88) });
  } catch {
    error.textContent = 'Не получилось открыть картинку. Выберите файл JPG, PNG или WebP.';
    error.hidden = false;
  }
});

/* ───────────── Боковая панель ───────────── */

const panel = $('#panel');
let panelOpen = false;

function setPanel(open) {
  if (open === panelOpen) return;
  panelOpen = open;
  $('#menuButton').setAttribute('aria-expanded', String(open));
  panel.getAnimations().forEach((a) => a.cancel());
  if (open) {
    panel.hidden = false;
    document.body.classList.add('panel-open');
    reportLayout(); // сначала страница уступает место
    renderPanel();
    panel.animate([{ transform: 'translateX(100%)' }, { transform: 'none' }], { duration: duration(260), easing: EASE });
    return;
  }
  const slide = panel.animate([{ transform: 'none' }, { transform: 'translateX(100%)' }], {
    duration: duration(190),
    easing: EASE,
    fill: 'forwards',
  });
  slide.finished.then(() => {
    panel.hidden = true;
    slide.cancel();
    document.body.classList.remove('panel-open');
    reportLayout();
  }, () => {});
}

let lightsKey = '';

function renderPanel() {
  if (panel.hidden) return;
  const { memory } = state;
  $('#panelUsed').textContent = memory.used == null ? 'Считаю…' : formatMemory(memory.used);
  $('#panelCounts').textContent =
    `Работают: ${memory.live}, спят: ${memory.suspended}, выгружены: ${memory.unloaded}`;

  const tabs = state.tabs.filter(isWeb);
  const key = JSON.stringify(tabs.map((t) => [t.id, t.sleep, t.title, t.id === state.active]));
  if (key !== lightsKey) {
    lightsKey = key;
    $('#lights').replaceChildren(...tabs.map((tab) => {
      const light = make('button', tab.id === state.active ? 'active' : '');
      light.type = 'button';
      light.dataset.sleep = tab.sleep;
      light.title = tab.title;
      light.setAttribute('aria-label', tab.title);
      light.addEventListener('click', () => send({ type: 'activate', id: tab.id }));
      return light;
    }));
  }
  $('#menuReopen').disabled = !state.canReopen;
  $$('[data-needs-page]').forEach((button) => { button.disabled = !isWeb(activeTab()); });
}

$('#menuButton').addEventListener('click', () => setPanel(!panelOpen));
$('#memoryChip').addEventListener('click', () => setPanel(!panelOpen));
$('#homeMemory').addEventListener('click', () => setPanel(true));
$('#panelClose').addEventListener('click', () => setPanel(false));
$$('#panel [data-command]').forEach((button) => {
  button.addEventListener('click', () => {
    if (button.dataset.command !== 'freeMemory') setPanel(false);
    command(button.dataset.command);
  });
});

/* ───────────── Обновление ───────────── */

function updateStatus(update, repo) {
  if (update.error && update.state !== 'available') return update.error;
  switch (update.state) {
    case 'checking': return 'Проверяю…';
    case 'uptodate': return 'У вас последняя версия.';
    case 'available': return `Доступна версия ${update.latest}.`;
    case 'installing': return 'Скачиваю и устанавливаю…';
    default: return repo ? 'Проверка ещё не выполнялась.' : 'Источник обновлений не задан. Укажите его в настройках.';
  }
}

let updateShown = false;

function renderUpdate() {
  const { update, settings } = state;
  const busy = update.state === 'checking' || update.state === 'installing';
  const offered = update.state === 'available' || update.state === 'installing';

  // Кнопка рядом с меню: видна, только когда есть что ставить.
  const button = $('#updateButton');
  button.hidden = !offered;
  if (offered) {
    button.textContent = update.state === 'installing' ? 'Обновляю…' : 'Обновить';
    button.title = `Версия ${update.latest}. Нажмите, чтобы посмотреть, что нового`;
    button.toggleAttribute('data-busy', update.state === 'installing');
    if (!updateShown) {
      button.classList.remove('arriving');
      void button.offsetWidth;
      button.classList.add('arriving');
    }
  }
  updateShown = offered;

  // Карточка в боковой панели.
  const card = $('#updateCard');
  card.hidden = !offered;
  if (offered) {
    const installing = update.state === 'installing';
    $('#updateTitle').textContent = installing
      ? `Ставлю версию ${update.latest}…`
      : `Доступна версия ${update.latest} (у вас ${update.current})`;
    $('#updateNotes').textContent = update.notes || '';
    $('#updateNote').hidden = installing;
    $('#updateError').hidden = !update.error;
    $('#updateError').textContent = update.error ? `Не получилось: ${update.error}` : '';
    const install = $('#updateInstall');
    install.disabled = installing;
    install.textContent = installing ? 'Скачиваю…' : update.error ? 'Попробовать ещё раз' : 'Обновить и перезапустить';
  }

  // Страница «О Lumi» и настройки.
  $$('.current-version').forEach((el) => { el.textContent = `Lumi ${update.current}`; });
  $$('.current-version-number').forEach((el) => { el.textContent = update.current; });
  $$('.update-status').forEach((el) => { el.textContent = updateStatus(update, settings.updateRepo); });
  $$('.check-update').forEach((el) => { el.disabled = busy; });

  // Неверный адрес, который не отправили, не должен висеть после ухода из поля.
  if ($('#updateRepo') !== document.activeElement) {
    $('#updateRepo').classList.remove('bad');
    $('#updateRepoError').hidden = true;
  }
}

$$('.check-update').forEach((button) => button.addEventListener('click', () => command('checkUpdate')));
$('#updateInstall').addEventListener('click', () => command('installUpdate'));
$('#updateButton').addEventListener('click', () => {
  setPanel(true);
  $('#updateCard').scrollIntoView({ block: 'nearest' });
});

// Неверный адрес репозитория не отправляем: Rust его всё равно отклонит.
const REPO_PATTERN = /^(?:https?:\/\/(?:www\.)?github\.com\/)?[A-Za-z0-9-]+\/[A-Za-z0-9._-]+(?:\.git)?(?:[/?#].*)?$/i;
$('#updateRepo').addEventListener('input', (event) => {
  const text = event.target.value.trim();
  const bad = text !== '' && !REPO_PATTERN.test(text);
  event.target.classList.toggle('bad', bad);
  $('#updateRepoError').hidden = !bad;
});
$('#updateRepo').addEventListener('change', (event) => {
  const text = event.target.value.trim();
  if (text !== '' && !REPO_PATTERN.test(text)) event.stopImmediatePropagation();
}, true);

/* ───────────── Клавиши и общее ───────────── */

const SHORTCUTS = {
  'ctrl+KeyT': 'newTab', 'ctrl+KeyN': 'newTab',
  'ctrl+shift+KeyT': 'reopen', 'ctrl+shift+KeyN': 'newPrivate',
  'ctrl+KeyW': 'closeTab', 'ctrl+F4': 'closeTab',
  'ctrl+Tab': 'nextTab', 'ctrl+PageDown': 'nextTab',
  'ctrl+shift+Tab': 'prevTab', 'ctrl+PageUp': 'prevTab',
  'ctrl+Digit1': 'tab1', 'ctrl+Digit2': 'tab2', 'ctrl+Digit3': 'tab3', 'ctrl+Digit4': 'tab4',
  'ctrl+Digit5': 'tab5', 'ctrl+Digit6': 'tab6', 'ctrl+Digit7': 'tab7', 'ctrl+Digit8': 'tab8',
  'ctrl+Digit9': 'lastTab',
  'ctrl+KeyL': 'focusAddress', 'alt+KeyD': 'focusAddress', F6: 'focusAddress',
  'ctrl+KeyD': 'bookmark', 'ctrl+KeyH': 'history',
  'ctrl+shift+KeyO': 'bookmarks', 'ctrl+shift+KeyB': 'bookmarksBar',
  'ctrl+KeyJ': 'downloads', 'ctrl+Comma': 'settings',
  'alt+ArrowLeft': 'back', 'alt+ArrowRight': 'forward',
  F5: 'reload', 'ctrl+KeyR': 'reload', F11: 'fullscreen',
};

window.addEventListener('keydown', (event) => {
  if (event.key === 'Escape') {
    setPanel(false);
    return;
  }
  // По коду клавиши, чтобы сочетания работали и в русской раскладке.
  const combo = `${event.ctrlKey ? 'ctrl+' : ''}${event.altKey ? 'alt+' : ''}${event.shiftKey ? 'shift+' : ''}${event.code}`;
  const name = SHORTCUTS[combo];
  if (!name) return;
  event.preventDefault();
  command(name);
});

document.addEventListener('contextmenu', (event) => {
  if (!event.target.closest('input, textarea')) event.preventDefault();
});
window.addEventListener('wheel', (event) => { if (event.ctrlKey) event.preventDefault(); }, { passive: false });
['dragover', 'drop'].forEach((type) => window.addEventListener(type, (event) => event.preventDefault()));

/* Сообщаем Rust, где должна стоять страница сайта. */
let layoutKey = '';

function reportLayout() {
  const fullscreen = !!state?.window.fullscreen;
  const top = $('#header').offsetHeight;
  document.documentElement.style.setProperty('--header-height', `${top}px`);
  if (fullscreen) return;
  const right = panel.hidden ? 0 : PANEL_WIDTH;
  const key = `${top}:${right}`;
  if (key === layoutKey) return;
  layoutKey = key;
  send({ type: 'layout', top, right });
}

new ResizeObserver(reportLayout).observe($('#header'));

function applyAppearance() {
  const { settings } = state;
  const root = document.documentElement;
  if (settings.theme === 'system') delete root.dataset.theme;
  else root.dataset.theme = settings.theme;
  root.dataset.accent = settings.accent;
  root.dataset.anim = settings.animations;
  document.body.classList.toggle('compact', settings.compact);
  document.body.classList.toggle('maximized', state.window.maximized);
  document.body.classList.toggle('fullscreen', state.window.fullscreen);

  const maximize = $('[data-window="maximize"]');
  const shape = state.window.maximized ? 'restore' : 'maximize';
  if (maximize.dataset.shown !== shape) {
    maximize.dataset.shown = shape;
    maximize.replaceChildren(icon(shape));
  }
}

window.lumi = {
  receive(next) {
    const switched = state?.active !== next.active;
    const previous = activeTab()?.url;
    state = next;
    // Другая вкладка или внутренняя страница: адресная строка отпускает фокус.
    const url = activeTab()?.url;
    const opened = url !== previous && url?.startsWith('lumi://') && url !== 'lumi://newtab';
    if ((switched || opened) && document.activeElement === address) {
      editing = false;
      address.blur();
    }
    applyAppearance();
    renderTabs();
    renderBookmarksBar();
    renderToolbar(switched);
    syncControls();
    renderPage(switched);
    renderPanel();
    renderUpdate();
    reportLayout();
    if (switched) revealActive();
  },
  focusAddress() {
    address.focus();
    address.select();
    selectOnMouseUp = false;
  },
  history: renderHistory,
  // Человек щёлкнул по странице сайта: адресная строка больше не активна.
  blurAddress() {
    if (document.activeElement !== address) return;
    address.blur();
    editing = false;
    address.value = shortAddress(fullAddress());
  },
};

$$('[data-icon]').forEach((element) => element.prepend(icon(element.dataset.icon)));
send({ type: 'ready' });
