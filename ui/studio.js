import { message } from './messages.js'
import { esc, icon } from './render.js'
import { orbit } from './orbit.js'
const $ = (s) => document.querySelector(s)
const item = (op, ic, title, text = '') =>
  `<button type="button" data-web="${op}" title="${title}" aria-label="${title}">${icon(ic, 16)}${text}</button>`
const titleOf = (t) => t.title || t.url || 'Вкладка'
function destination(value) {
  let text = value.trim()
  if (!text) return ''
  if (/^https?:\/\//i.test(text)) return text
  if (/^(localhost|127\.0\.0\.1|\[::1\])(:\d+)?(\/|$)/i.test(text)) return 'http://' + text
  if (/^[a-z][\w+.-]*:/i.test(text) && !/^[\w.-]+:\d+/.test(text))
    throw Error('Поддерживаются только сайты HTTP и HTTPS')
  if (/^[^\s/]+\.[^\s/]+(\/.*)?$/.test(text)) return 'https://' + text
  return 'https://duckduckgo.com/?q=' + encodeURIComponent(text)
}
export function studio({
  api,
  remote,
  copy,
  compact,
  fit,
  showChat,
  panel,
  side,
  mobilePane,
  confirmAction,
  getMode,
  getAuto,
  isBusy,
  insert,
}) {
  const deck = $('#webDeck'),
    modes = $('#surfaceMode'),
    divider = $('#webDivider')
  if (remote) {
    modes.hidden = true
    return {
      resetView() {
        side.dataset.surface = 'code'
      },
      mode() {},
      syncMode() {},
      consume: () => ({ browser: false }),
      refresh() {},
      review() {},
      clearReview() {},
      revealCode() {},
      closeFocused: () => false,
    }
  }
  deck.innerHTML = `
  <div class="webTabsRow">
    <div id="webTabs"></div>${item('new', 'Plus', 'Новая вкладка (⌘T)')}
    <div class="spacer"></div>
    ${item('pick', 'MousePointer2', 'Выбрать элемент для запроса')}
    ${item('size', 'Monitor', 'Размер страницы')}
    ${item('capture', 'Camera', 'Запомнить вид страницы')}
    ${item('compare', 'SplitSquareHorizontal', 'Сравнить с сохранённым снимком')}
    <span class="rule"></span>
    ${item('permit', 'Scan', 'Доступ агента к браузеру', 'Агент')}
    ${item('reset', 'Trash2', 'Завершить сеанс и очистить вкладки')}
  </div>
  <form id="webNav" hidden>
    ${item('back', 'ArrowLeft', 'Назад')}${item('forward', 'ArrowRight', 'Вперёд')}${item('reload', 'RefreshCw', 'Обновить страницу')}
    <div class="webField">${icon('Globe', 13)}<input id="addressBar" aria-label="Адрес страницы" autocomplete="off" spellcheck="false" placeholder="Адрес сайта или поиск в интернете"><button title="Перейти">${icon('ArrowRight', 13)}</button></div>
    <button type="button" id="pageZoom" data-web="zoom" title="Масштаб страницы" aria-expanded="false" aria-controls="zoomMenu">100%</button>
    ${item('find', 'Search', 'Найти на странице (⌘F)')}
  </form>
  <div id="webBody">
    <div id="zoomMenu" hidden>
      ${item('smaller', 'Minus', 'Уменьшить масштаб')}
      <button data-web="defaultZoom" title="Сбросить масштаб">100%</button>
      ${item('larger', 'Plus', 'Увеличить масштаб')}
    </div>
    <div id="webHome">
      <div class="orbitZone"><canvas id="orbit" aria-hidden="true"></canvas></div>
      <form id="launchPage">
        <div class="webField">${icon('Globe', 17)}<input id="launchUrl" autocomplete="off" spellcheck="false" placeholder="Адрес сайта или поиск в интернете" aria-label="Открыть сайт или искать в DuckDuckGo"><button title="Открыть адрес или искать в DuckDuckGo">${icon('ArrowUpRight', 17)}</button></div>
        <div id="recentSites"></div>
      </form>
      <div class="homeFoot">${icon('Shield', 13)} Временный сеанс<span></span><kbd>⌘ L</kbd><span class="addressNote">Адресная строка</span></div>
    </div>
    <div id="viewport" hidden>
      <div id="screen">
        <img id="livePage" draggable="false" alt="Страница в Chromium"/>
        <textarea id="webKeys" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Ввод на странице"></textarea>
        <div id="targetBox" hidden></div>
        <div id="agentTarget" hidden><span></span></div>
        <div id="comparison" hidden><img alt="Снимок до изменения"><div class="sliderLine"></div><span>До</span><span>Сейчас</span>
        <input id="beforeAfter" aria-label="Сравнение до и после" min="0" max="100" value="50" type="range"></div>
      </div>
    </div>
    <div id="inspectBar" hidden></div>
    <form id="webFind" hidden>
      <input id="webQuery" placeholder="Найти на странице" aria-label="Найти на странице" autocomplete="off" maxlength="180">
      ${item('previousMatch', 'ChevronUp', 'Предыдущее совпадение')}${item('nextMatch', 'ChevronDown', 'Следующее совпадение')}${item('endFind', 'X', 'Закрыть поиск')}
    </form>
    <div id="webNavigationStatus" hidden role="status"></div>
    <div id="webNote" hidden role="status"></div>
  </div>`
  orbit($('#orbit'))
  const control = (op) => deck.querySelector('[data-web="' + op + '"]')
  const home = $('#webHome'),
    nav = $('#webNav'),
    findBar = $('#webFind'),
    query = $('#webQuery'),
    viewport = $('#viewport'),
    screen = $('#screen'),
    keys = $('#webKeys'),
    live = $('#livePage'),
    address = $('#addressBar'),
    launch = $('#launchUrl'),
    compare = $('#comparison'),
    marker = $('#targetBox'),
    target = $('#agentTarget'),
    bar = $('#inspectBar'),
    note = $('#webNote'),
    navigationStatus = $('#webNavigationStatus'),
    launchForm = $('#launchPage')
  let navigation = null, addressDraft = null, foregroundWork = 0
  let tab = null,
    tabs = [],
    browserDocument = null,
    blank = true,
    stamp = '',
    serial = 0,
    permit = false,
    permitScope = null,
    permitPending = false,
    permitEpoch = 0,
    record = null,
    measure = null,
    size = 'fit',
    rect,
    waiting = 0,
    reading = false,
    timer = 0,
    recent = [],
    lastInput = 0,
    frameId = 0,
    lastFrame = 0,
    pollTimer = 0,
    ticket = null
  let feed = null,
    feedAt = 0,
    retryAt = 0
  let chain = Promise.resolve()
  const active = () => tabs.find((t) => t.id === tab)
  const visible = () => !!deck.clientWidth && !document.hidden
  const urlField = () => (blank ? launch : address)
  const clearSelection = () => {
    measure = null
    bar.hidden = marker.hidden = true
  }
  function hint(msg) {
    clearTimeout(timer)
    note.textContent = msg
    note.hidden = false
    timer = setTimeout(() => (note.hidden = true), 3700)
  }
  function setNavigationStatus(text, pending = false) {
    navigationStatus.textContent = text
    navigationStatus.hidden = !text
    for (const form of [nav, launchForm]) {
      form.setAttribute('aria-busy', String(pending))
      form.querySelector('button:not([type="button"])').disabled = pending
    }
  }
  function navigationError(error) {
    const raw = error.message
    if (/ERR_CERT_|ERR_SSL_/.test(raw)) return 'Не удалось подтвердить защищённое подключение к сайту'
    if (/ERR_NAME_NOT_RESOLVED|ERR_CONNECTION_REFUSED|ERR_INTERNET_DISCONNECTED/.test(raw))
      return 'Сайт недоступен. Проверьте адрес и подключение к интернету'
    if (/timeout|ERR_TIMED_OUT/i.test(raw))
      return 'Сайт не ответил вовремя. Попробуйте ещё раз'
    return 'Не удалось открыть страницу. Проверьте адрес и попробуйте ещё раз'
  }
  function switchPermit(enabled, scope = null) {
    ++permitEpoch
    permitPending = false
    permit = enabled
    permitScope = scope
    $('#webAccess').hidden = !enabled
    control('permit').setAttribute('aria-busy', 'false')
    control('permit').setAttribute('aria-pressed', String(enabled))
    control('permit').title = enabled
      ? 'Отключить доступ агента'
      : 'Разрешить чтение открытой страницы на один запрос'
    fit()
  }
  $('#webAccess').onclick = () => switchPermit(false)
  function syncMode(m) {
    if (m !== 'agent') switchPermit(false)
  }
  function mode(which, user = true) {
    if (which === 'canvas' && innerWidth <= 960) which = 'web'
    side.dataset.surface = which
    if (user) {
      mobilePane(true)
      if (which !== 'code' && compact()) side.classList.add('collapsed')
      if (which === 'canvas' && $('#bench').clientWidth <= 760 && !side.classList.contains('code-only'))
        panel()
      if (which === 'canvas' && $('#bench').clientWidth <= 760) side.classList.add('collapsed')
    }
    for (const b of modes.children) b.setAttribute('aria-pressed', String(b.dataset.surface === which))
    const selectedMode = modes.querySelector('[aria-pressed="true"] span')
    if (selectedMode) $('#editorViewChoice span').textContent = selectedMode.textContent
    if (user && which === 'web' && blank && !compact()) launch.focus()
    if (which !== 'code') {
      requestAnimationFrame(() => {
        resize()
        refresh()
      })
    }
    fit()
  }
  function resetView() {
    ++serial
    pendingFrame = null
    stopFeed()
    scrolling = null
    frameId = 0
    clearReview()
    deck.classList.remove('loading')
    navigation = addressDraft = null
    foregroundWork = 0
    setNavigationStatus('')
    tabs = []
    browserDocument = null
    tab = null
    stamp = ''
    release(live.src)
    release(record?.src)
    zoom = 100
    zoomMenu(false)
    record = null
    recent = []
    launch.value = ''
    address.value = ''
    keys.value = ''
    query.value = ''
    findBar.hidden = true
    live.removeAttribute('src')
    compare.querySelector('img').removeAttribute('src')
    note.hidden = true
    size = 'fit'
    rect = null
    waiting = 0
    switchPermit(false)
    blank = true
    drawChrome()
    mode('code', false)
  }
  function revealCode() {
    if (
      side.dataset.surface === 'web' ||
      (side.dataset.surface === 'canvas' && $('#bench').clientWidth < 770)
    )
      mode('code', false)
  }
  function clearReview() {
    ticket = null
    target.hidden = true
  }
  function review(id) {
    clearSelection()
    comparison(false)
    setPick(false)
    ticket = id
    showChat()
    if (side.dataset.surface === 'code' || $('#bench').clientWidth <= 760) mode('web', false)
    if (compact()) mobilePane(false)
    refresh(true)
  }
  function consume(m) {
    const enabled = m === 'agent' && permit
    const scope = enabled ? permitScope : null
    if (enabled) note.hidden = true
    switchPermit(false)
    return { browser: enabled, browser_scope: scope || undefined }
  }
  function onMode(event) {
    const target = event.target.closest('[data-surface]')
    if (target?.tagName === 'BUTTON') mode(target.dataset.surface)
  }
  modes.onclick = onMode
  // Switching surface changes the size of the observed bench. Apply the
  // switch after the current resize delivery and recheck the latest width.
  let benchFrame = 0
  new ResizeObserver(() => {
    if (benchFrame || side.dataset.surface !== 'canvas') return
    benchFrame = requestAnimationFrame(() => {
      benchFrame = 0
      const w = $('#bench').clientWidth
      if (side.dataset.surface === 'canvas' && w > 0 && w <= 760) mode(ticket ? 'web' : 'code', false)
    })
  }).observe($('#bench'))
  let lastWidth = innerWidth
  window.addEventListener('resize', () => {
    if (innerWidth <= 960 && lastWidth > 960 && side.dataset.surface === 'canvas') mode('code', false)
    lastWidth = innerWidth
  })
  function split(value) {
    const percent = Math.max(31, Math.min(69, value))
    side.style.setProperty('--webWidth', percent + '%')
    divider.setAttribute('aria-valuenow', Math.round(percent))
  }
  divider.onpointerdown = (e) => {
    if (!e.button) divider.setPointerCapture(e.pointerId)
  }
  divider.onpointermove = (e) => {
    if (!divider.hasPointerCapture(e.pointerId)) return
    const bounds = $('#bench').getBoundingClientRect()
    split((100 * (bounds.right - e.clientX)) / bounds.width)
  }
  divider.ondblclick = () => split(48)
  divider.onkeydown = (e) => {
    if (['ArrowLeft', 'ArrowRight'].includes(e.key)) {
      e.preventDefault()
      split((deck.clientWidth / $('#bench').clientWidth) * 100 + (e.key === 'ArrowLeft' ? 3 : -3))
    }
  }
  function comparable() {
    return !blank && record?.tab === tab && record.w === rect?.width && record.h === rect?.height
  }
  function drawChrome() {
    const html =
      tabs
        .map(
          (t) =>
            `<div class="webTab ${!blank && t.id === tab ? 'showing' : ''}"><button data-web="switch" data-tab="${t.id}" title="${esc(t.url)}">${icon('Globe', 14)}<span class="truncate">${esc(titleOf(t))}</span></button><button data-web="close" data-tab="${t.id}" title="Закрыть вкладку">${icon('X', 12)}</button></div>`,
        )
        .join('') +
      (blank
        ? `<div class="webTab showing"><button data-web="focus">${icon('Globe', 14)}<span class="truncate">Новая вкладка</span></button>${tabs.length ? item('cancel', 'X', 'Закрыть новую вкладку') : ''}</div>`
        : '')
    if (stamp !== html) {
      stamp = html
      $('#webTabs').innerHTML = html
      $('#webTabs .showing')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    }
    nav.hidden = viewport.hidden = blank
    if (blank) zoomMenu(false)
    control('zoom').textContent = size === 'fit' ? zoom + '%' : (size === 'phone' ? '390' : '1440') + 'px'
    home.hidden = !blank
    if (document.activeElement !== address)
      address.value = addressDraft && addressDraft.tab === tab ? addressDraft.value : active()?.url || ''
    for (const op of ['size', 'pick', 'capture', 'compare']) control(op).hidden = blank
    control('compare').disabled = !comparable()
    control('capture').classList.toggle('saved', !!record)
    control('reset').hidden = !tabs.length && !recent.length
    const sizing = control('size')
    if (sizing.dataset.size !== size) {
      sizing.dataset.size = size
      sizing.innerHTML = icon(size === 'phone' ? 'Smartphone' : size === 'wide' ? 'Monitor' : 'PanelTop', 15)
    }
    if (!comparable()) comparison(false)
    if (blank) {
      findBar.hidden = true
      clearSelection()
      setPick(false)
      $('#recentSites').innerHTML = recent
        .slice(0, 3)
        .map(
          (url, i) =>
            `<button type="button" data-web="recent" data-index="${i}">${icon('History', 13)}<span class="truncate">${esc(new URL(url).host)}</span></button>`,
        )
        .join('')
    }
  }
  function stopFeed() {
    feed?.abort()
    feed = null
    feedAt = 0
  }
  async function streamFrames() {
    if (feed || Date.now() < retryAt || !visible() || blank || !tab) return
    const controller = (feed = new AbortController())
    try {
      const res = await api('frames', {}, true, controller.signal)
      const reader = res.body.getReader(),
        decoder = new TextDecoder()
      // Headers and payloads may be split at any byte, or several frames
      // can arrive together. Keep at most the latest complete image.
      const header = new Uint8Array(96)
      let used = 0,
        packet = null
      while (feed === controller) {
        const { done, value } = await reader.read()
        if (done) break
        let cursor = 0,
          latest
        while (cursor < value.length) {
          if (!packet) {
            const end = value.indexOf(10, cursor)
            const chunk = value.subarray(cursor, end < 0 ? value.length : end)
            if (used + chunk.length > header.length) return
            header.set(chunk, used)
            used += chunk.length
            if (end < 0) break
            const fields = /^@(\d+),(\d+),(\d+),(\d+),(\d+)$/.exec(decoder.decode(header.subarray(0, used)))
            if (!fields) return
            const [page, n, w, h, len] = fields.slice(1).map(Number)
            if (len < 1 || len > 12 * 1024 * 1024) return
            packet = { page, n, w, h, len, parts: [] }
            used = 0
            cursor = end + 1
            if (cursor === value.length) break
          }
          const end = Math.min(value.length, cursor + packet.len)
          packet.parts.push(value.subarray(cursor, end))
          packet.len -= end - cursor
          cursor = end
          if (!packet.len) {
            latest = packet
            packet = null
          }
        }
        if (!latest || feed !== controller || !visible() || blank) continue
        if (latest.page !== tab || latest.w !== rect?.width || latest.h !== rect?.height) continue
        feedAt = performance.now()
        if (latest.n > frameId)
          paint({
            tab,
            frameId: latest.n,
            blob: new Blob(latest.parts, { type: latest.parts[0][0] === 137 ? 'image/png' : 'image/jpeg' }),
          })
      }
    } catch {
    } finally {
      controller.abort()
      if (feed === controller) {
        feed = null
        feedAt = 0
        retryAt = Date.now() + 1000
      }
    }
  }
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) stopFeed()
    else scheduleFrame(0)
  })
  function release(src) {
    if (src?.startsWith('blob:')) URL.revokeObjectURL(src)
  }
  // Decode at most one image per display tick. Until then only retain
  // the newest complete frame, including across poll/stream races.
  let pendingFrame, paintTick
  function paint(data) {
    if ((!data.frame && !data.blob) || blank || data.tab !== tab || data.frameId <= frameId) return
    if (pendingFrame?.tab === tab && pendingFrame.frameId >= data.frameId) return
    pendingFrame = data
    if (!paintTick) paintTick = requestAnimationFrame(paintLatest)
  }
  function paintLatest() {
    paintTick = 0
    const data = pendingFrame
    pendingFrame = null
    if (!data || blank || data.tab !== tab || data.frameId <= frameId) return
    frameId = data.frameId || 0
    lastFrame = performance.now()
    const previous = live.src
    live.src = data.blob
      ? URL.createObjectURL(data.blob)
      : (data.frame.startsWith('iVBOR') ? 'data:image/png;base64,' : 'data:image/jpeg;base64,') + data.frame
    if (previous !== record?.src) release(previous)
  }
  function show(data, foreground = false) {
    if (data?.patch) {
      // A frame-only response cannot bind a replacement document to the displayed URL.
      if (data.tab === tab && Object.hasOwn(data, 'document') && data.document !== browserDocument) {
        browserDocument = null
        if (permit || permitPending) switchPermit(false)
      }
      paint(data)
      return
    }
    if (!data?.tabs) return
    const nextDocument = data.document ?? null
    if (data.tab !== tab || active()?.url !== data.tabs.find((t) => t.id === data.tab)?.url ||
        nextDocument !== browserDocument) {
      if (permit || permitPending) switchPermit(false)
      clearSelection()
      findBar.hidden = true
    }
    tabs = data.tabs
    if (tab !== data.tab) frameId = 0
    tab = data.tab
    browserDocument = nextDocument
    if (!tab) blank = true
    else if (foreground) blank = false
    if (data.viewport) rect = data.viewport
    const m = data.target
    target.hidden = !ticket || ticket !== m?.ticket
    if (!target.hidden) {
      positionBox(target, m)
      target.classList.toggle('below', m.y < 42)
      target.classList.toggle('right', m.x + 175 > rect.width)
      target.firstChild.textContent = message(m.action)
    }
    if (data.frame && !blank) {
      paint(data)
      const url = active()?.url
      if (url && /^https?:/.test(url) && recent[0] !== url)
        recent = [url, ...recent.filter((x) => new URL(x).origin !== new URL(url).origin)].slice(0, 6)
    }
    drawChrome()
    layout()
  }
  function positionBox(el, m) {
    Object.assign(el.style, {
      top: (m.y / rect.height) * 100 + '%',
      left: (m.x / rect.width) * 100 + '%',
      width: (m.w / rect.width) * 100 + '%',
      height: (m.h / rect.height) * 100 + '%',
    })
  }
  function command(action, args = {}, foreground = false, handlers = {}) {
    if ((permit || permitPending) && ['open', 'new', 'switch', 'closeTab', 'back', 'forward', 'reload', 'reset'].includes(action))
      switchPermit(false)
    const id = serial
    const fast = ['scroll', 'move', 'type', 'key'].includes(action)
    if (!fast) ++waiting
    lastInput = Date.now()
    if (fast && !reading && !feedAt) scheduleFrame(0)
    if (foreground) {
      ++foregroundWork
      deck.classList.add('loading')
    }
    const perform = async () => {
      if (id !== serial) return
      try {
        const data = await api('browser', { action, density: window.devicePixelRatio, ...args })
        if (id === serial) {
          handlers.beforeShow?.()
          show(data, foreground)
        }
        return data
      } catch (e) {
        if (id === serial) (handlers.error || ((err) => hint(err.message)))(e)
      } finally {
        if (id === serial) {
          if (!fast) waiting = Math.max(0, waiting - 1)
          if (action === 'size') feedAt = 0
          if (foreground && --foregroundWork === 0) deck.classList.remove('loading')
          lastInput = Date.now()
          if (!waiting && !blank && !reading && action !== 'move' && (!fast || !feedAt)) scheduleFrame(1)
        }
      }
    }
    chain = chain.then(perform, perform)
    return chain
  }
  async function refresh(force = false) {
    if (force) return command('frame', {}, true)
    if (!visible() || reading || waiting || blank || !tab) return
    const id = serial
    reading = true
    try {
      streamFrames()
      const data = await api('browser', {
        action: 'frame',
        since: frameId,
        fast: true,
        tab,
        push: !!feed,
        live: !!feedAt && performance.now() - feedAt < 310,
      })
      if (id === serial && !waiting && !blank) show(data)
    } catch {
      // A frame may be unavailable during navigation. Poll will retry.
    } finally {
      reading = false
    }
  }
  function scheduleFrame(delay) {
    clearTimeout(pollTimer)
    pollTimer = setTimeout(poll, delay)
  }
  async function poll() {
    if (!visible() || blank) {
      stopFeed()
      return scheduleFrame(300)
    }
    if (!waiting && !reading) await refresh()
    if (feed && feedAt && performance.now() - feedAt < 310) return scheduleFrame(180)
    scheduleFrame(
      Date.now() - lastInput < 360 || performance.now() - lastFrame < 110
        ? 6
        : Date.now() - lastInput < 1700
          ? 65
          : 600,
    )
  }
  poll()
  function layout() {
    if (!rect || !viewport.clientWidth || !viewport.clientHeight) return
    const k = Math.min(
      viewport.clientWidth / rect.width,
      viewport.clientHeight / rect.height,
      size === 'phone' ? 1 : 4,
    )
    screen.style.width = rect.width * k + 'px'
    screen.style.height = rect.height * k + 'px'
  }
  let zoom = 100
  const steps = [75, 90, 100, 110, 125, 150, 175, 200]
  function zoomMenu(open) {
    $('#zoomMenu').hidden = !open
    control('zoom').setAttribute('aria-expanded', String(open))
    control('smaller').disabled = zoom === steps[0]
    control('larger').disabled = zoom === steps.at(-1)
  }
  document.addEventListener('pointerdown', (e) => {
    if (!$('#zoomMenu').hidden && !e.target.closest('#zoomMenu,#pageZoom')) zoomMenu(false)
  })
  function changeZoom(dir) {
    zoom = dir === 0 ? 100 : (steps[steps.indexOf(zoom) + dir] ?? zoom)
    size = 'fit'
    zoomMenu(!$('#zoomMenu').hidden)
    drawChrome()
    resize()
  }
  let resizeTimer
  function resize() {
    layout()
    clearTimeout(resizeTimer)
    if (!visible() || blank || !tab || !viewport.clientWidth || !viewport.clientHeight) return
    const [width, height] =
      size === 'phone'
        ? [390, 844]
        : size === 'wide'
          ? [1440, 900]
          : [
              Math.min(1920, Math.max(300, Math.round((viewport.clientWidth * 100) / zoom))),
              Math.min(1440, Math.max(250, Math.round((viewport.clientHeight * 100) / zoom))),
            ]
    if (width !== rect?.width || height !== rect?.height)
      resizeTimer = setTimeout(() => {
        clearSelection()
        command('size', { width, height })
      }, 165)
  }
  new ResizeObserver(resize).observe(viewport)
  async function navigate(value, newTab = blank) {
    if (navigation) return
    let url
    try {
      url = destination(value)
    } catch (e) {
      setNavigationStatus(e.message)
      return
    }
    if (!url) return
    const field = newTab ? launch : address
    const request = { field }
    navigation = request
    note.hidden = true
    setNavigationStatus('Открываю страницу…', true)
    clearSelection()
    comparison(false)
    let failure = null, restoreFocus = false
    const data = await command(newTab ? 'new' : 'open', { url }, true, {
      beforeShow: () => {
        restoreFocus = document.activeElement === field
        if (request.draft && restoreFocus) {
          request.draft.start = field.selectionStart
          request.draft.end = field.selectionEnd
        }
      },
      error: (err) => { failure = navigationError(err) },
    })
    if (navigation !== request) return
    navigation = null
    setNavigationStatus(failure || '')
    if (!data) {
      if (field === address) {
        addressDraft = { tab, value: request.draft?.value ?? value }
        address.value = addressDraft.value
      }
      return
    }
    launch.value = ''
    if (request.draft) {
      addressDraft = { tab, value: request.draft.value }
      if (restoreFocus) address.focus()
      address.value = addressDraft.value
      address.setSelectionRange(request.draft.start, request.draft.end)
    } else {
      addressDraft = null
      address.blur()
      address.value = active()?.url || ''
    }
    resize()
  }
  nav.onsubmit = (e) => {
    e.preventDefault()
    navigate(address.value, false)
  }
  launchForm.onsubmit = (e) => {
    e.preventDefault()
    navigate(launch.value, true)
  }
  for (const field of [address, launch]) {
    field.addEventListener('input', () => {
      if (navigation?.field === field)
        navigation.draft = { value: field.value, start: field.selectionStart, end: field.selectionEnd }
      else if (field === address && addressDraft && addressDraft.tab === tab) addressDraft.value = field.value
    })
  }
  address.onfocus = () => address.select()
  address.onkeydown = (e) => {
    if (e.key === 'Escape') {
      e.stopPropagation()
      addressDraft = null
      if (navigation?.field === address) navigation.draft = null
      address.value = active()?.url || ''
      address.blur()
    }
  }
  nav.querySelector('button[title="Перейти"]').onmousedown = (e) => e.preventDefault()
  let pick = false
  function openFind() {
    if (blank) return
    comparison(false)
    clearSelection()
    findBar.hidden = false
    query.focus()
    query.select()
  }
  function closeFind() {
    findBar.hidden = true
    if (!compact()) keys.focus({ preventScroll: true })
  }
  async function findText(back = false) {
    if (!query.value) return
    note.hidden = true
    const data = await command('find', { text: query.value, back, tab })
    if (data?.found === false) hint('На странице нет такого текста')
  }
  findBar.onsubmit = (e) => e.preventDefault()
  query.onkeydown = (e) => {
    if (e.key === 'Enter' && !e.isComposing) {
      e.preventDefault()
      findText(e.shiftKey)
    }
  }
  function setPick(v) {
    pick = v
    control('pick').setAttribute('aria-pressed', String(v))
    deck.classList.toggle('picking', v)
  }
  function comparison(on) {
    compare.hidden = !on
    control('compare').setAttribute('aria-pressed', String(on))
    if (on) {
      clearSelection()
      setPick(false)
      compare.querySelector('img').src = record.src
    }
  }
  $('#beforeAfter').oninput = (e) => compare.style.setProperty('--split', e.target.value + '%')
  deck.addEventListener('click', async (e) => {
    const b = e.target.closest('[data-web]')
    if (!b) return
    const op = b.dataset.web,
      id = Number(b.dataset.tab)
    if (op === 'new') {
      if (permit || permitPending) switchPermit(false)
      blank = true
      launch.value = ''
      drawChrome()
      launch.focus()
      return
    }
    if (op === 'focus') return urlField().focus()
    if (op === 'find') return openFind()
    if (op === 'endFind') return closeFind()
    if (op === 'previousMatch' || op === 'nextMatch') return findText(op === 'previousMatch')
    if (op === 'cancel' || op === 'switch') return command('switch', { id: id || tab }, true)
    if (op === 'close') {
      return command('closeTab', { id }, true)
    }
    if (op === 'recent') return navigate(recent[Number(b.dataset.index)], true)
    if (op === 'permit') {
      if (permit || permitPending) return switchPermit(false)
      if (isBusy()) return hint('Дождитесь ответа модели')
      if (getMode() !== 'agent') return hint('Выберите режим «Агент» под полем запроса')
      if (blank || !active()?.url) return hint('Сначала откройте страницу для агента')
      const selected = active()
      const url = new URL(selected.url)
      if (['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname)) {
        switchPermit(true)
        hint(getAuto()
          ? 'Авто действует на открытом локальном сайте один запрос. Остальные действия требуют подтверждения.'
          : 'Доступ на один запрос. Каждое действие требует подтверждения.')
      } else {
        const visibleDocument = browserDocument
        if (!visibleDocument) return hint('Не удалось подтвердить страницу для агента')
        const epoch = ++permitEpoch
        permitPending = true
        control('permit').setAttribute('aria-busy', 'true')
        let scope
        try {
          const data = await api('browser', { action: 'task_scope', document: visibleDocument })
          if (typeof data?.scope === 'string') scope = data.scope
        } catch {}
        if (epoch !== permitEpoch) return
        if (blank || tab !== selected.id || active()?.url !== selected.url ||
            browserDocument !== visibleDocument || getMode() !== 'agent' || isBusy())
          return switchPermit(false)
        if (!scope) {
          switchPermit(false)
          return hint('Не удалось подтвердить страницу для агента')
        }
        switchPermit(true, scope)
        hint('На один запрос: чтение, поиск и прокрутка этой страницы. Остальные действия требуют подтверждения.')
      }
      if (compact()) showChat()
      return
    }
    if (op === 'reset')
      return confirmAction(
        'Закрыть все вкладки?',
        'История сеанса, снимок и данные сайтов будут удалены.',
        'Завершить сеанс',
        async () => {
          const data = await command('reset')
          if (data) {
            const view = side.dataset.surface
            resetView()
            mode(view, false)
          }
        },
        true,
      )
    if (op === 'zoom') return zoomMenu($('#zoomMenu').hidden)
    if (op === 'larger' || op === 'smaller' || op === 'defaultZoom')
      return changeZoom(op === 'larger' ? 1 : op === 'smaller' ? -1 : 0)
    if (op === 'size') {
      zoom = 100
      size = { fit: 'phone', phone: 'wide', wide: 'fit' }[size]
      hint({ fit: 'По ширине панели', wide: 'Компьютер · 1440 × 900', phone: 'Телефон · 390 × 844' }[size])
      resize()
      drawChrome()
      return
    }
    if (op === 'capture') {
      if (record?.src !== live.src) release(record?.src)
      record = { src: live.src, tab, w: rect.width, h: rect.height }
      comparison(false)
      drawChrome()
      hint('Снимок сохранён. Нажмите сравнение после изменения страницы.')
      return
    }
    if (op === 'compare') return comparison(compare.hidden && comparable())
    if (op === 'pick') {
      clearSelection()
      comparison(false)
      setPick(!pick)
      if (pick) hint('Нажмите на элемент, чтобы добавить его в запрос')
      return
    }
    if (op === 'dismiss') {
      clearSelection()
      return
    }
    if (op === 'attach' && measure) {
      try {
        const u = new URL(active().url),
          m = measure
        insert(
          `[${u.origin}${u.pathname} • ${m.role} «${m.text}», ${Math.round(m.w)} × ${Math.round(m.h)} px, ${m.style}]`,
        )
        clearSelection()
      } catch (e) {
        hint(e.message)
      }
      return
    }
    if (['back', 'forward', 'reload'].includes(op)) command(op, { tab }, true)
  })
  function coords(e) {
    const box = screen.getBoundingClientRect()
    return {
      x: Math.round(((e.clientX - box.left) * rect.width) / box.width),
      y: Math.round(((e.clientY - box.top) * rect.height) / box.height),
    }
  }
  let start,
    hoverTime = 0
  live.onpointerdown = (e) => {
    if (e.button !== 0) return
    e.preventDefault()
    live.setPointerCapture(e.pointerId)
    start = { ...coords(e), tab, touch: e.pointerType === 'touch' }
  }
  live.onpointercancel = () => {
    start = null
  }
  live.onpointermove = (e) => {
    if (start?.touch && !pick && start.tab === tab) {
      const point = coords(e)
      if (start.scrolled || Math.hypot(point.x - start.x, point.y - start.y) > 6) {
        queueWheel(point, start.x - point.x, start.y - point.y)
        start = { ...start, ...point, scrolled: true }
      }
      return
    }
    if (start || pick || waiting || e.pointerType === 'touch' || Date.now() - hoverTime < 125) return
    hoverTime = Date.now()
    command('move', { ...coords(e), tab })
  }
  live.onpointerup = async (e) => {
    if (!start || start.tab !== tab) return
    const point = coords(e),
      down = start
    start = null
    if (down.scrolled) return
    clearSelection()
    if (Math.hypot(point.x - down.x, point.y - down.y) > 6) {
      if (down.touch) return command('scroll', { ...down, dy: down.y - point.y, dx: down.x - point.x })
      keys.focus({ preventScroll: true })
      const data = await command('drag', { ...down, toX: point.x, toY: point.y })
      if (data?.selectionText) {
        const selection = data.selectionText
        bar.innerHTML = `<span class="truncate">${esc(selection.slice(0, 65))}</span>${item('copySelected', 'Copy', 'Копировать текст')}${item('quoteSelected', 'Plus', 'Добавить выделение в запрос', 'В запрос')}${item('dismiss', 'X', 'Убрать выделение')}`
        bar.hidden = false
        control('copySelected').onclick = () => copy(selection).catch((e) => hint(e.message))
        control('quoteSelected').onclick = () => {
          try {
            insert(selection)
            clearSelection()
          } catch (e) {
            hint(e.message)
          }
        }
      }
      return
    }
    if (pick) {
      setPick(false)
      note.hidden = true
      const data = await command('pick', { ...point, tab })
      if (!data?.selection) return
      const m = (measure = data.selection)
      positionBox(marker, m)
      bar.innerHTML = `<span class="truncate">${esc(m.role)} · ${Math.round(m.w)} × ${Math.round(m.h)}   ${esc(m.text)}</span>${item('attach', 'Plus', 'Добавить в запрос', 'В запрос')}${item('dismiss', 'X', 'Убрать выделение')}`
      marker.hidden = bar.hidden = false
      return
    }
    keys.focus({ preventScroll: true })
    const data = await command('click', { ...point, tab }, true)
    if (down.touch && !data?.typing) keys.blur()
  }
  let scrolling = null,
    wheelBusy = false
  // One in-flight wheel, one accumulated delta. Never queue one RPC per tick.
  async function sendWheel() {
    if (wheelBusy || !scrolling) return
    const batch = scrolling
    scrolling = null
    if (batch.tab !== tab || blank) return
    wheelBusy = true
    try {
      await command('scroll', batch)
    } finally {
      wheelBusy = false
      if (scrolling) requestAnimationFrame(sendWheel)
    }
  }
  function queueWheel(point, dx, dy) {
    lastInput = Date.now()
    if (!scrolling || scrolling.tab !== tab) {
      scrolling = { ...point, tab, dx, dy }
      if (!wheelBusy) requestAnimationFrame(sendWheel)
    } else {
      scrolling.x = point.x
      scrolling.y = point.y
      scrolling.dx += dx
      scrolling.dy += dy
    }
  }
  live.onwheel = (e) => {
    e.preventDefault()
    clearSelection()
    const scale = e.deltaMode === 1 ? 16 : e.deltaMode === 2 ? rect.height : 1
    queueWheel(coords(e), e.deltaX * scale, e.deltaY * scale)
  }
  keys.oninput = (e) => {
    if (!e.isComposing && keys.value) {
      command('type', { text: keys.value, tab })
      keys.value = ''
    }
  }
  keys.onkeydown = (e) => {
    if (e.isComposing) return
    const mod = e.metaKey || e.ctrlKey
    if (mod && !['a', 'z', 'y'].includes(e.key.toLowerCase())) return
    if (
      !mod &&
      ![
        'Tab',
        'Backspace',
        'Enter',
        'Escape',
        'Delete',
        'ArrowLeft',
        'ArrowRight',
        'ArrowUp',
        'ArrowDown',
        'End',
        'Home',
        'PageDown',
        'PageUp',
      ].includes(e.key)
    )
      return
    e.preventDefault()
    e.stopPropagation()
    command('key', { key: (mod ? 'ControlOrMeta+' : '') + (e.shiftKey ? 'Shift+' : '') + e.key, tab })
  }
  function closeFocused() {
    if (!visible() || (!deck.contains(document.activeElement) && side.dataset.surface !== 'web')) return false
    if (!blank) command('close', { tab }, true)
    else if (tab) command('switch', { id: tab }, true)
    else mode('code', false)
    return true
  }
  document.addEventListener(
    'keydown',
    (e) => {
      if (!visible() || $('#modal').open || e.isComposing) return
      if (e.key === 'Escape' && !$('#zoomMenu').hidden) {
        e.preventDefault()
        e.stopPropagation()
        zoomMenu(false)
        return control('zoom').focus()
      }
      if (e.key === 'Escape' && !findBar.hidden) {
        e.preventDefault()
        e.stopPropagation()
        return closeFind()
      }
      if (e.key === 'Escape' && (pick || !compare.hidden || !bar.hidden)) {
        e.preventDefault()
        clearSelection()
        comparison(false)
        setPick(false)
        note.hidden = true
        return
      }
      if (!(e.metaKey || e.ctrlKey) || e.altKey) return
      if (e.code === 'KeyT') {
        e.preventDefault()
        control('new').click()
      }
      if (!deck.contains(e.target) && side.dataset.surface !== 'web') return
      if (
        !blank &&
        e.target !== $('#prompt') &&
        ['Equal', 'Minus', 'Digit0', 'NumpadAdd', 'NumpadSubtract', 'Numpad0'].includes(e.code)
      ) {
        e.preventDefault()
        e.stopPropagation()
        return changeZoom(e.code.endsWith('0') ? 0 : ['Equal', 'NumpadAdd'].includes(e.code) ? 1 : -1)
      }
      if (e.code === 'KeyF' && e.target !== $('#prompt') && !blank) {
        e.preventDefault()
        return openFind()
      }
      if (e.code === 'KeyC' && e.target === keys && !bar.hidden && control('copySelected')) {
        e.preventDefault()
        control('copySelected').click()
      }
      if (e.code === 'KeyL' && e.target !== $('#prompt')) {
        e.preventDefault()
        urlField().focus()
        urlField().select()
      }
      if (e.code === 'KeyR' && tab) {
        e.preventDefault()
        command('reload', { tab }, true)
      }
    },
    true,
  )
  return {
    mode,
    resetView,
    syncMode,
    consume,
    review,
    clearReview,
    refresh() {
      clearReview()
      return refresh(true)
    },
    revealCode,
    closeFocused,
  }
}
