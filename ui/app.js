import { message } from './messages.js'
import languageLogos from './language-logos.js'
import { cloudExpression } from './cloud-expression.js'
import earIdle from './earcode-cloud.svg'
import earThinking from './earcode-cloud-thinking.svg'
import earThinkingStill from './earcode-cloud-thinking-still.svg'
import earChecking from './earcode-cloud-checking.svg'
import earCheckingStill from './earcode-cloud-checking-still.svg'
import earRelief from './earcode-cloud-relief.svg'
import { taskLifecycle } from './task-lifecycle.js'
import { doctor, introduction } from './start.js'
import { openLab, guide } from './lab.js'
import { visibleTheme, themeOptions, preferences, cloud, provider, applyFont, supportsEffort } from './settings.js'
let autonomous = false
let browserDraft = "draft:" + crypto.randomUUID()
let updateProbedAt = 0
let updateTag = ''
let updateProbing = false
let team = 0
function desktopEligible() {
  return !remote && state.desktop && !state.private && !shareNext && state.settings.mode === 'agent' &&
    /^https?:\/\/(127\.0\.0\.1|\[::1\])(:\d+)?\//.test(state.settings.endpoint)
}
import { desktopAccessWatch } from './desktop-access-watch.js'
let desktopNext = null
const desktopScope = () => JSON.stringify([state.root, chat?.id || '', state.settings.endpoint, state.settings.model, chatRequest])
function desktopChooser() {
  idle()
  if (!desktopEligible()) return
  const scope = desktopScope()
  if (!state.window_picker) return desktopUnavailable()
  dialog('Компьютер', `<section id="desktopChoice">
    <p>Выберите одно окно для следующего запроса. Агент попросит подтвердить каждый просмотр и действие.</p>
    <div id="desktopGuide" role="status">Проверяю доступ…</div>
    <div id="desktopWindows"></div>
    <div class="line bottom">
      <button type="button" class="secondary" data-do="close">Отмена</button>
      <button type="button" class="solid" id="desktopRequest" hidden>Запросить доступ</button>
      <button type="button" class="secondary" id="desktopRefresh">Проверить снова</button>
    </div>
  </section>`)
  const panel = $('#desktopChoice'), guide = $('#desktopGuide'), list = $('#desktopWindows')
  const ask = $('#desktopRequest'), refresh = $('#desktopRefresh')
  const valid = () => modal.open && panel.isConnected && !busy && desktopEligible() && scope === desktopScope()
  const access = (action, signal) => api('desktop_access', {action, id:chat?.id || ''}, false, signal)
  const failed = () => {
    guide.textContent = 'Не удалось проверить доступ. Попробуйте ещё раз.'
    refresh.disabled = false
  }
  async function windows() {
    if (!valid()) return
    ask.hidden = true
    refresh.disabled = true
    list.replaceChildren()
    guide.textContent = 'Ищу окна…'
    try {
      const result = await access('list')
      if (!valid()) return
      if (!result.trusted) return desktopChooser()
      guide.textContent = result.ambiguous
        ? 'Окна с одинаковыми заголовками скрыты. Переименуйте документ или сверните лишнее окно.'
        : result.windows.length ? 'Доступ на один запрос · Только на этом Mac'
        : 'Откройте видимое окно Калькулятора, TextEdit или Просмотра и обновите список.'
      refresh.textContent = 'Обновить список'
      for (const row of result.windows) {
        const button = document.createElement('button')
        button.type = 'button'
        button.className = 'menuitem'
        const name = [row.app, row.title === row.app ? '' : row.title].filter(Boolean).join(' · ')
        button.innerHTML = icon('Monitor',16) + '<bdi></bdi>'
        button.querySelector('bdi').textContent = name
        button.onclick = () => {
          if (!valid()) return
          if (Date.now() >= expiry) return windows()
          desktopNext = {name, id:row.id, scope, expiry}
          $('#startAfter').value = ''
          tags()
          modal.close()
        }
        list.append(button)
      }
      const expiry = Date.now() + 295000
    } catch { if (valid()) failed() }
    finally { refresh.disabled = false }
  }
  const watch = desktopAccessWatch({
    scope:valid, modal, page:document, win:window, read:signal => access('status',signal),
    show(info) {
      guide.textContent = 'В настройках macOS откройте Конфиденциальность и безопасность → Универсальный доступ. Включите доступ для этой копии приложения.' + '\n' + (info.path || info.app_name)
      ask.hidden = false
    },
    ready() { refresh.onclick = windows; void windows() },
    failed,
  })
  ask.onclick = async () => {
    if (!valid()) return
    ask.disabled = true
    try {
      await access('request')
      await watch.interact()
    } catch { if (valid()) failed() }
    finally { ask.disabled = false }
  }
  refresh.onclick = watch.interact
  modal.addEventListener('close', () => {
    watch.stop()
    if (!modal.open && scope === desktopScope()) input.focus({preventScroll:true})
  }, {once:true})
  watch.start()
}
function desktopUnavailable() {
  idle()
  if (!desktopEligible()) return
  const ownerChat = chat, root = state.root, view = chatRequest
  dialog('Компьютер', `<div id="desktopUnavailable" role="note">
    <p>Управление компьютером пока недоступно: в этой версии нельзя выбрать конкретное окно.</p>
    <p>Менять разрешения macOS или перезапускать EarCode не нужно.</p>
    <div class="line bottom"><button class="solid" type="submit">Вернуться к сообщению</button></div>
  </div>`, () => modal.close())
  const content = $('#desktopUnavailable')
  modal.addEventListener('close', () => {
    if (!modal.open && modal.contains(content) && ownerChat === chat && root === state.root && view === chatRequest)
      input.focus({preventScroll:true})
  }, {once:true})
  content.querySelector('button').focus()
}
let liveView = null, activeJobs = [], shareNext = false, jobRequest = 0
applyFont()
import { studio } from './studio.js'
import { symbolRow } from './navigator.js'
import { mountEditor, languageFor } from './editor.js'
import { devices, remote, connect, locked, watchAccess } from './devices.js'
import {
  icon,
  esc,
  btn,
  modes,
  modelName,
  modelIcon,
  stepCard,
  reviewCard,
  prose,
  fileIcon,
  treeFileKind,
  nameOf,
} from './render.js'
document.body.insertAdjacentHTML('beforeend', languageLogos)
const $ = (s) => document.querySelector(s),
  $$ = (s) => [...document.querySelectorAll(s)]
const popup = $('#popup'),
  modal = $('#modal'),
  input = $('#prompt'),
  messages = $('#messages'),
  side = $('#shell'),
  drawer = $('#drawer')
const native = window.webkit?.messageHandlers?.earai
const launchLab = location.search === '?lab'
const previewQuery = new URLSearchParams(location.search)
// The owner has one Editor workspace. Paired devices retain their restricted shell.
const editorWorkspace = !remote
const earEnabled = previewQuery.get('avatar') !== 'off'

const editorPreview = () => editorWorkspace && innerWidth >= 1100
side.classList.toggle('editor-preview', editorWorkspace)
const token = remote ? 'paired' : location.hash.slice(1) || sessionStorage.getItem('earai')
if (token && !remote) {
  sessionStorage.setItem('earai', token)
  history.replaceState(null, '', earEnabled ? '/' : '/?avatar=off')
}
const local = 'http://127.0.0.1:8080/v1',
  narrow = () => innerWidth <= 960,
  compact = () => innerWidth <= 740
const state = { files: [], root: '', settings: {}, chats: [], recent: [], driver: false }
let waitingSince = 0,
  chat,
  attachments = [],
  folders = new Set(),
  busy = false,
  activeTurn = null,
  driverBusy = false,
  connection = { online: false, models: [] },
  currentFile = null,
  menuKind = '',
  toastTimer,
  driverError = '',
  cmdHistory = [],
  cmdIndex = 0
function toast(msg) {
  const t = $('#toast')
  t.textContent = msg
  t.hidden = false
  clearTimeout(toastTimer)
  toastTimer = setTimeout(() => (t.hidden = true), 3400)
}
function error(msg) {
  if (modal.open) {
    const el = $('#modalError')
    el.hidden = false
    el.textContent = msg
  } else toast(msg)
}
const safe =
  (fn) =>
  (...args) =>
    Promise.resolve()
      .then(() => fn(...args))
      .catch((e) => error(e.message))
async function api(op, args = {}, stream = false, signal) {
  const target = liveView?.background && ['review','stop','steer','compact'].includes(op) ? liveView : null
  // Never send an unscoped Stop while another chat is starting.
  if (op === 'stop' && target && !target.turn) {
    target.stopRequested = true
    return
  }
  const pausing = op === 'stop' && earEnabled && editorWorkspace ? liveView : null
  if (pausing) {
    pausing.avatarPausing = true
    updateReviewEntry()
  }
  const failedToStop = () => {
    if (pausing && liveView === pausing && !pausing.stopRequested) {
      pausing.avatarPausing = false
      updateReviewEntry()
    }
  }
  const timeout = remote && op === 'access' ? new AbortController() : null
  const timer = timeout && setTimeout(() => timeout.abort(), 6000)
  const res = await fetch('/api/' + op, {
    signal: signal || timeout?.signal,
    cache: 'no-store',
    method: 'POST',
    headers: { 'X-EARAI': token, 'Content-Type': 'application/json' },
    body: JSON.stringify({
      run_turn: target?.turn,
      run_chat: target?.id,
      browser_chat: !remote && ['browser','frames','send'].includes(op) ? (chat?.id || browserDraft) : undefined,
      root: state.root || undefined,
      private: state.private === true,
      session: remote ? state.session : undefined,
      ...args,
    }),
  }).catch((error) => {
    failedToStop()
    throw error
  }).finally(() => clearTimeout(timer))
  if (!res.ok) {
    failedToStop()
    if (remote && res.status === 403 && state.session && op !== 'pair') locked()
    const msg = await res.text()
    let parsed
    try {
      parsed = JSON.parse(msg)
    } catch {}
    throw Error(
      message(parsed?.error) ||
        (res.status === 403 ? 'Ссылка устарела. Откройте EarCode заново.' : msg || 'Ошибка соединения'),
    )
  }
  if (stream) return res
  const data = await res.json()
  if (op === 'status') data.message = message(data.message)
  return data
}
function idle() {
  if (busy || driverBusy) throw Error('Дождитесь завершения текущей операции')
}
let menuAnchor = null
const keyboardMenu = () => /^(project|workspaceTools|mode|model|editorViews|editorCommands|editorFileMore|editorChatMore|editorHistory|chatAction:.*)$/.test(menuKind) ? menuAnchor : null
const editorMenuAnchor = () => /^editor(Commands|Views|FileMore|ChatMore|History)$/.test(menuKind) ? menuAnchor : null
function closeMenu(restoreFocus = false) {
  const anchor = keyboardMenu()
  anchor?.setAttribute('aria-expanded', 'false')
  menuKind = ''
  menuAnchor = null
  popup.hidden = true
  if (restoreFocus) anchor?.focus({ preventScroll: true })
}
// A layout change may hide a menu's trigger. Restore focus only when
// dismissing an editor popup that actually owned it.
const focusedEditorMenuAnchor = () => popup.contains(document.activeElement) ? editorMenuAnchor() : null
function restoreEditorMenuFocus(anchor) {
  if (!anchor) return
  const alternate = anchor.closest('#room') ? $('#panelButton') :
    drawer.contains(anchor) ? drawer.querySelector('.cm-content') : $('#find')
  for (const target of [anchor, alternate, $('#panelButton')]) {
    if (!target?.getClientRects().length || target.matches(':disabled') ||
        getComputedStyle(target).visibility !== 'visible') continue
    target.focus({ preventScroll: true })
    if (document.activeElement === target) return
  }
}
function placeMenu(anchor) {
  const viewport = editorWorkspace && compact() ? window.visualViewport : null
  const r = anchor.getBoundingClientRect()
  if (!viewport) {
    popup.removeAttribute('data-visual-viewport')
    const w = popup.offsetWidth, h = popup.offsetHeight
    popup.style.left = Math.max(8, Math.min(r.left, innerWidth - w - 10)) + 'px'
    popup.style.top = Math.max(8, r.bottom + h + 12 <= innerHeight ? r.bottom + 5 : r.top - h - 5) + 'px'
    return
  }
  const { width, height, offsetLeft, offsetTop } = viewport
  const right = offsetLeft + width, bottom = offsetTop + height
  popup.style.setProperty('--preview-popup-width', Math.max(1, width - 16) + 'px')
  popup.style.setProperty('--preview-popup-height', Math.max(1, height - 16) + 'px')
  popup.setAttribute('data-visual-viewport', '')
  const w = popup.offsetWidth, h = popup.offsetHeight
  const y = r.bottom + h + 12 <= bottom ? r.bottom + 5 : r.top - h - 5
  popup.style.left = Math.max(offsetLeft + 8, Math.min(r.left, right - w - 8)) + 'px'
  popup.style.top = Math.max(offsetTop + 8, Math.min(y, bottom - h - 8)) + 'px'
}
function menu(anchor, html, kind = '', width = '') {
  if (menuKind === kind && !popup.hidden) return closeMenu(!!editorMenuAnchor())
  if (editorMenuAnchor()) closeMenu()
  else keyboardMenu()?.setAttribute('aria-expanded', 'false')
  menuKind = kind
  menuAnchor = anchor
  popup.className = width
  popup.dataset.menu = kind.split(':', 1)[0]
  popup.innerHTML = html
  if (kind === 'project') {
    for (const row of popup.querySelectorAll('button[data-do=open]')) {
      row.title = row.dataset.value
      if (row.querySelector('.tick')) row.setAttribute('aria-current', 'true')
    }
  }
  popup.hidden = false
  placeMenu(anchor)
  if (keyboardMenu() === anchor) {
    anchor.setAttribute('aria-expanded', 'true')
    if (kind !== 'model' && kind !== 'editorCommands') {
      const first = popup.querySelector('button:not(:disabled)')
      if (editorMenuAnchor()) (first || popup.querySelector('[tabindex="-1"]'))?.focus({ preventScroll: true })
      else first?.focus()
    }
  }
}
function projectParent(path) {
  const parts = path.split('/').filter(Boolean).slice(0, -1)
  return (parts.length > 2 ? '…/' : '/') + parts.slice(-2).join('/')
}
function item(op, label, ic, val = '', desc = '', chosen = false, id = '') {
  return `<button type="button" class="menuitem ${op === 'delete' ? 'danger' : ''}" data-do="${op}" data-value="${esc(val)}"${id ? ` id="${esc(id)}"` : ''}>${icon(ic, 16)}<span>${esc(label)}${desc ? `<small>${esc(desc)}</small>` : ''}</span>${chosen ? icon('Check', 15, 'tick') : ''}</button>`
}
function syncEditorCommandState() {
  if (menuKind !== 'editorCommands') return
  const share = $('#linkTasks')
  const query = $('#editorCommandQuery').value.trim().toLocaleLowerCase()
  for (const button of popup.querySelectorAll('button')) {
    const sharing = button.dataset.do === 'linkTasks'
    const hidden = (sharing && share.hidden) || !button.textContent.toLocaleLowerCase().includes(query)
    if (sharing) {
      if ((hidden || share.disabled) && document.activeElement === button) $('#editorCommandQuery').focus()
      button.disabled = share.disabled
      button.setAttribute('aria-pressed', share.getAttribute('aria-pressed'))
      button.querySelector('.tick').toggleAttribute('hidden', share.getAttribute('aria-pressed') !== 'true')
    }
    button.hidden = hidden
  }
  $('#editorCommandEmpty').hidden = !!popup.querySelector('button:not([hidden])')
}
function openEditorCommands(anchor = $('#editorCommands')) {
  if (!editorPreview()) return
  const entries = [
    ['search', 'Поиск файлов и чатов', 'Search', '⌘P'],
    ['changes', $('#changeButton').querySelector('span').textContent, 'GitCompare'],
    ['lab', 'Лаборатория', 'FlaskConical', '⌘4'],
    ['terminal', $('#terminal').hidden ? 'Терминал' : 'Скрыть терминал', 'SquareTerminal', '⌘J'],
    ['history', 'История чатов', 'History'],
    ['reviewers', 'Агенты', 'UsersRound'],
    ['recall', 'Память', 'History'],
    ['linkTasks', $('#linkTasks').title, 'MessageSquare'],
    ['status', 'Подключение модели', 'CircleDot'],
    ['doctor', 'Диагностика', 'ListChecks'],
    ['settings', 'Настройки', 'Settings', '⌘,'],
  ]
  if (!$('#back').disabled) entries.push(['back', 'Назад', 'ArrowLeft', '⌥←'])
  if (!$('#forward').disabled) entries.push(['forward', 'Вперёд', 'ArrowRight', '⌥→'])
  menu(anchor, '<input id="editorCommandQuery" type="search" autocomplete="off" aria-label="Поиск команды" placeholder="Поиск команды">' +
    entries.map(([op, label, ic, shortcut]) => item(op, label, ic, '', shortcut, op === 'linkTasks')).join('') +
    '<p id="editorCommandEmpty" class="empty-note" hidden>Ничего не найдено</p>', 'editorCommands')
  if (popup.hidden) return
  const search = $('#editorCommandQuery')
  search.oninput = syncEditorCommandState
  search.onkeydown = (e) => {
    if (e.key !== 'Enter' && e.key !== 'ArrowDown') return
    e.preventDefault()
    const first = popup.querySelector('button:not(:disabled):not([hidden])')
    if (e.key === 'Enter') first?.click()
    else first?.focus()
  }
  syncEditorCommandState()
  search.focus()
}
function dialog(title, html, onSubmit) {
  closeMenu()
  modal.innerHTML = `<div class="line"><h2>${esc(title)}</h2><div class="spacer"></div>${btn('close', 'X', 'Закрыть')}</div><form>${html}<div id="modalError" class="notice" hidden></div></form>`
  if (!modal.open) modal.showModal()
  modal.querySelector('form').onsubmit = safeSubmit(onSubmit)
}
function safeSubmit(fn) {
  return (e) => {
    e.preventDefault()
    if (fn) safe(fn)(e.target)
  }
}
const bottom = (label, red = false) =>
  `<div class="line bottom"><button type="button" data-do="close" class="secondary">Отмена</button><button class="solid ${red ? 'red' : ''}" type="submit">${esc(label)}</button></div>`
function confirmAction(title, text, label, fn, danger = false) {
  dialog(title, `<p>${esc(text)}</p>${bottom(label, danger)}`, async () => {
    modal.close()
    await fn()
  })
}
const isQwen = () => state.driver && state.settings.endpoint === local && state.settings.model === 'qwen4-35b'
function applyTheme() {
  const dark = visibleTheme(state.settings.theme) === 'dark'
  document.documentElement.classList.toggle('dark', dark)
  $('meta[name=theme-color]').content = dark ? '#000000' : '#f7f7f7'
  editor?.navigation.repaint()
  native?.postMessage(dark ? 'dark' : 'light')
  $('#theme').innerHTML = icon(dark ? 'Sun' : 'Moon', 18)
}
let appearanceSaving = false
async function saveAppearance(theme) {
  if (remote) {
    // A paired browser's preference is local, even while a task is active.
    localStorage.setItem('earai-theme', theme)
    state.settings.theme = theme
    applyTheme()
    return
  }
  if (appearanceSaving) throw Error('Оформление ещё сохраняется')
  appearanceSaving = true
  $('#theme').disabled = true
  try {
    const saved = await api('appearance', { theme })
    state.settings.theme = saved.theme
    applyTheme()
  } finally {
    appearanceSaving = false
    $('#theme').disabled = false
  }
}
function runningAppearance() {
  const currentTheme = visibleTheme(state.settings.theme)
  dialog('Настройки', `<section id="runAppearance">
    <p>Оформление можно менять во время работы. Чтобы изменить модель, контекст или разрешения, дождитесь завершения задачи.</p>
    <label for="runTheme">Оформление</label>
    <select id="runTheme">${themeOptions(currentTheme)}</select>
    <p id="runAppearanceState" role="status" aria-atomic="true"></p>
    <div class="line bottom"><button type="button" class="solid" data-do="close">Готово</button></div>
  </section>`)
  const form = $('#runAppearance'), choose = $('#runTheme'), status = $('#runAppearanceState')
  choose.onchange = safe(async () => {
    choose.disabled = true
    status.textContent = 'Сохранение…'
    try {
      await saveAppearance(choose.value)
      if (form.isConnected && modal.open) status.textContent = 'Оформление сохранено'
    } catch (error) {
      if (!form.isConnected || !modal.open) throw error
      choose.value = visibleTheme(state.settings.theme)
      status.textContent = error.message
    } finally {
      if (form.isConnected && modal.open) {
        choose.disabled = false
        if (document.activeElement === document.body) choose.focus({ preventScroll: true })
      }
    }
  })
}
async function saveSettings(change, credentials = {}) {
  idle()
  if (remote) {
    // Theme is a device-local UI pref; mode is session state sent with each message.
    if (change.theme) {
      try {
        localStorage.setItem('earai-theme', change.theme)
      } catch {}
    }
    Object.assign(state.settings, change)
    applyTheme()
    renderControls()
    return
  }
  const old = state.settings.endpoint
  const oldModel = state.settings.model
  const { profile, ...settings } = await api('settings', {
    settings: { ...state.settings, ...change },
    ...credentials,
  })
  if (state.settings.update_channel !== settings.update_channel) {
    updateTag = ''
    $('#updatePill').hidden = true
    updateProbedAt = 0
  }
  ++statusSequence
  state.settings = settings
  const { vault_warning: vaultWarning, ...profileState } = profile ?? {}
  Object.assign(state, profileState)
  if (old !== state.settings.endpoint || oldModel !== state.settings.model || state.settings.mode !== 'agent')
    autonomous = false
  if (old !== state.settings.endpoint || oldModel !== state.settings.model || credentials.api_key || credentials.forget_key)
    connection = { online: false, models: [] }

  applyTheme()
  renderControls()
  return { vaultWarning: Boolean(vaultWarning) }
}
function usageInfo() {
  const cfg = state.settings,
    lastTurn = chat?.turns.at(-1)
  const usage = lastTurn?.model === cfg.model ? lastTurn.usage : null
  const total = (busy && lastTurn?.context_window) || cfg.context_limit || 16384
  const prompt = usage?.prompt || 0,
    output = usage?.output || 0
  const count = prompt + output
  const pct = Math.min(100, (100 * count) / total)
  const label = (usage?.estimated ? '≈ ' : '') + (pct && pct < 1 ? '<1' : Math.round(pct)) + '%'
  return { cfg, usage, total, prompt, output, count, pct, label }
}
const level = (v) => (v >= 90 ? 'high' : v >= 70 ? 'medium' : 'low')
const pretty = (n) => Number(n).toLocaleString('ru-RU')
function meter() {
  const { pct, label, total, count, usage } = usageInfo()
  $('#context').innerHTML = `<span>Контекст</span>
    <span class="capacity ${level(pct)}"><i style="width:${pct}%"></i></span>
    <span class="tokens">${usage?.estimated ? '≈ ' : ''}${pretty(count)} / ${pretty(total)}</span>
    <span class="percent ${level(pct)}">${esc(label)}</span>`
  if (menuKind === 'context') popup.innerHTML = usageDetails()
}
function usageDetails() {
  const { cfg, usage, total, prompt, output, count, pct } = usageInfo()
  const task = chat?.turns.at(-1)
  const outPct = Math.min(100, (output * 100) / cfg.max_tokens)
  const bar = (v) => `<div class="measure ${level(v)}"><span style="width:${v}%"></span></div>`
  const amount = (a, b) => `<span>${pretty(a)} / ${pretty(b)}</span>`
  return `<div class="metrics">
    ${
      task?.calls
        ? `<div class="line"><b>За всю задачу</b><span>${task.totals.estimated ? '≈ ' : ''}${pretty(task.totals.prompt + task.totals.output)}</span></div>
      <small>Вызовов модели · ${task.calls} · ↑${pretty(task.totals.prompt)} ↓${pretty(task.totals.output)}</small>`
        : ''
    }
    ${task?.saved_tokens ? `<small>Сжато · ≈ ${pretty(task.saved_tokens)} токенов</small>` : ''}
    <div class="line"><b>Контекст</b>${amount(count, total)}</div>${bar(pct)}
    <small>Свободно ${pretty(Math.max(0, total - count))} токенов</small>
    <div class="line"><b>Ответ</b>${amount(output, cfg.max_tokens)}</div>${bar(outPct)}
    <small>Вход · ${pretty(prompt)} токенов</small>
    <p>${usage ? (usage.estimated ? 'Приблизительная оценка текущего шага.' : 'Данные сервера за последний шаг.') : 'Счётчик обновится при запросе к модели.'} ${cfg.context_auto !== false && connection.context === total ? (connection.source === 'estimate' ? 'Оценка по модели' : 'Размер окна получен от сервера.') : 'Размер окна указан в настройках.'}${connection.trained ? ` Обучение · ${pretty(connection.trained)}` : ''}</p>
    </div>${!remote && activeTurn?.accepting ? item('compactTask', 'Сжать на следующем шаге', 'History') : ''}
    ${remote || busy ? '' : item('settings', 'Изменить лимиты', 'SlidersHorizontal')}`
}
const disconnectedTask = () => !busy && chat?.turns.at(-1)?.disconnected === true
function renderControls() {
  if (desktopNext && (!desktopEligible() || desktopNext.scope !== desktopScope())) {
    desktopNext = null
    tags()
  }
  const automation = $('#autonomy')
  $('#waiver').hidden = busy || !autonomous || remote || state.settings.mode !== 'agent' || !!state.private
  if (!autonomous) $('#withoutTests').checked = false
  automation.hidden = remote || state.settings.mode !== 'agent'
  automation.setAttribute('aria-pressed', String(autonomous))
  automation.title = autonomous ? 'Остановить автономный режим' : 'Автономный режим'
  automation.setAttribute('aria-label', automation.title)
  $('#temporary').setAttribute('aria-pressed', String(!!state.private))
  $('#temporary').title = state.private ? 'Завершить временный сеанс' : 'Временный чат'
  $('#temporary').setAttribute('aria-label', $('#temporary').title)
  $('#privateNote').hidden = !state.private
  $('#taskTools [data-do=recall]').disabled = !!state.private
  $('#teamCount').textContent = String(team + 1)
  $('#versionLink').textContent = 'EarCode ' + state.version
  meter()
  const { mode, model } = state.settings,
    [ic, text] = modes[mode]
  $('#mode').innerHTML =
    icon(autonomous ? 'Zap' : ic, 17) +
    (autonomous ? 'Авто' : text) +
    (team && mode !== 'chat' ? ' +' + team : '') +
    icon('ChevronDown', 14)
  $('#model').innerHTML =
    modelIcon(model) + `<span class="truncate">${esc(modelName(model))}</span>` + icon('ChevronDown', 14)
  const effortQuick = $('#effortQuick')
  if (effortQuick) {
    effortQuick.hidden = remote || !supportsEffort(state.settings)
    effortQuick.value = ['off', 'low', 'medium', 'high', 'xhigh', 'max'].includes(state.settings.effort)
      ? state.settings.effort
      : 'off'
    if (!effortQuick.dataset.bound) {
      effortQuick.dataset.bound = '1'
      effortQuick.onchange = safe(async () => {
        const picked = effortQuick.value
        const label = effortQuick.options[effortQuick.selectedIndex].text
        await saveSettings({ effort: picked })
        toast('Режим размышления: ' + label)
      })
    }
  }
  $('#model').title = model
  if (!busy) taskStatus()
  web.syncMode(mode)
  const button = $('#send')
  $('#composer').classList.toggle('is-running', !!busy)
  button.innerHTML = icon(busy ? 'Square' : 'ArrowUp') +
    (busy ? '<span class="composeActionLabel">Остановить</span>' : '')
  button.title = busy ? 'Остановить (Esc)' : disconnectedTask() ? 'Сначала переподключитесь к задаче' : 'Отправить (Enter)'
  button.setAttribute('aria-label', button.title)
  const status = $('#status')
  status.className = driverBusy ? 'busy' : connection.online ? 'online' : ''
  const statusLabel = driverBusy ? 'Загрузка…' : connection.online ? (remote ? 'На связи' : cloud(state.settings) ? provider(state.settings) : 'Локально') : isQwen() ? 'Запустить Qwen' : 'Нет связи'
  status.innerHTML = `${driverBusy || connection.online || !isQwen() ? '<span class="point"></span>' : icon('Play', 12)}<span class="statusLabel">${esc(statusLabel)}</span>`
  status.setAttribute('aria-label', 'Подключение модели' + ' · ' + statusLabel)
  status.title = statusLabel + ' · ' + (connection.online ? state.settings.endpoint : connection.message || 'Настройки подключения')
  for (const id of ['#mode', '#model', '#new', '#project', '#plus', '#effortQuick'])
    $(id).disabled = busy || driverBusy
  if (liveView?.background && liveView.id) $('#new').disabled = false
  const share = $('#linkTasks')
  share.hidden = remote || state.private || mode !== 'agent'
  share.disabled = !!busy
  share.setAttribute('aria-pressed', String(liveView?.sharing ?? shareNext))
  syncEditorCommandState()
  $('#send').disabled = driverBusy || disconnectedTask()
  if (remote) $('#model').disabled = true
  if (remote || state.private) $('#project').disabled = true
}
let statusSequence = 0
async function probeUpdate() {
  if (updateProbing) return false
  updateProbing = true
  try {
    const r = await api('update_check')
    if (r?.error) return false
    const pill = $('#updatePill')
    if (r?.update && r.latest) {
      updateTag = r.latest
      if (pill) {
        pill.hidden = false
        pill.classList.add('hasUpdate')
        const span = pill.querySelector('span')
        if (span) span.textContent = 'Обновление ' + r.latest
      }
    } else {
      updateTag = ''
      if (pill) {
        pill.hidden = true
        pill.classList.remove('hasUpdate')
      }
    }
    return true
  } catch {
    return false
  } finally {
    updateProbing = false
  }
}
async function check() {
  const seq = ++statusSequence
  const {endpoint, model} = state.settings
  const result = await api('status')
  if (seq === statusSequence && endpoint === state.settings.endpoint && model === state.settings.model) {
    connection = result
    if (result.effective && state.settings.context_auto !== false) {
      state.settings.context_limit = result.effective.context_limit
      state.settings.max_tokens = result.effective.max_tokens
    }
    renderControls()
  }
  if (!remote && Date.now() - updateProbedAt > 30 * 60 * 1000) {
    updateProbedAt = Date.now()
    probeUpdate()
  }
  return result.online
}
async function driver(op, then) {
  idle()
  waitingSince = Date.now()
  driverBusy = true
  driverError = ''
  renderControls()
  try {
    await api(op)
    await check()
    if (op === 'up' && !connection.online)
      throw Error('Драйвер запущен, но сервер ещё не отвечает. Повторите проверку.')
  } catch (e) {
    driverError = e.message
    dialog(
      'Подключение Qwen4',
      `<p style="white-space:pre-wrap">${esc(driverError)}</p><div class="line bottom"><button type="button" class="secondary" data-do="settings">Настройки</button><button class="solid" type="button" data-do="up">Повторить</button></div>`,
    )
    return
  } finally {
    driverBusy = false
    renderControls()
  }
  toast(op === 'up' ? 'Qwen4 подключена' : 'Сервер остановлен')
  if (then) await then()
}
function canReload() {
  return !busy && !driverBusy && !dirtyFiles.size && !hasPromptDrafts()
}
function settings(initial = 0) {
  if (remote) return
  if (busy || driverBusy || chat?.turns.at(-1)?.disconnected) return runningAppearance()
  preferences({
    state,
    api,
    dialog,
    bottom,
    loadChat,
    copy,
    safe,
    check,
    save: saveSettings,
    team,
    setTeam: (n) => {
      team = n
      renderControls()
    },
    initial: typeof initial === 'number' ? initial : 0,
    canReload,
    onDraft: (dirty) => {
      settingsDraft = dirty
      reportNativeDrafts()
    },
  })
}
function renderChats() {
  const projectName = nameOf(state.root)
  $('#project .projectName').textContent = projectName
  $('#project').title = state.root
  $('#project').setAttribute('aria-label', (remote ? 'Текущий проект' : 'Сменить проект') + ' · ' + projectName)
  const crumb = $('#crumb')
  const initial = editorWorkspace ? chat?.turns?.[0] : null
  const autoTitle = initial?.prompt && [...initial.prompt.split(/\r?\n/, 1)[0]].slice(0, 64).join('')
  const agentTitle = editorWorkspace && initial?.mode === 'agent' && chat.title && chat.title === autoTitle
  crumb.textContent = agentTitle ? 'Ход работы' : chat?.title || 'Новый чат'
  crumb.title = chat && !remote ? 'Действия с чатом' : 'История чатов'
  if (editorWorkspace)
    crumb.setAttribute('aria-label', agentTitle ? 'Ход работы' + ' · ' + 'Действия с чатом' : crumb.textContent)
  const order = $('#startAfter'), selected = order.value
  const options = activeJobs.filter(j => j.id !== chat?.id && j.turn_id)
  order.hidden = busy || disconnectedTask() || remote || !!state.private || state.settings?.mode !== 'agent' || !options.length
  order.replaceChildren(new Option('Запустить сразу', ''), ...options.map(j => new Option('После задачи · ' + j.title, j.turn_id)))
  if (options.some(j => j.turn_id === selected)) order.value = selected
  const tabs = $('#runTabs')
  tabs.hidden = !activeJobs.some(r => r.id !== chat?.id) || remote || !!state.private
  tabs.innerHTML = tabs.hidden ? '' : activeJobs.map(r => {
    const status = r.waiting ? 'В очереди' : r.review ? 'Нужно решение' : 'В работе'
    return `<button data-do="chat" data-value="${esc(r.id)}" aria-current="${chat?.id === r.id}" title="${status} · ${esc(r.title)} ${esc((r.claims || []).join(", "))}">${icon(r.review ? 'MessageSquare' : 'LoaderCircle',13,r.review ? '' : 'spin')}<span class="truncate">${esc(r.title)}</span>${r.review && !r.waiting ? `<b>${status}</b>` : `<small>${status}</small>`}</button>`
  }).join('')
  $('#history').hidden = !state.chats.length
  $('#chats').innerHTML = state.chats
    .slice(0, 6)
    .map((c) => {
      const time = c.updated ? new Date(c.updated) : null
      const job = activeJobs.find((r) => r.id === c.id)
      const label = job ? (job.waiting ? 'В очереди' : job.review ? 'Нужно решение' : 'В работе') : time
        ? time.toDateString() === new Date().toDateString()
          ? time.toLocaleTimeString('ru', { hour: '2-digit', minute: '2-digit' })
          : time.toLocaleDateString('ru', { day: 'numeric', month: 'short' })
        : ''
      return `<div class="row" role="button" tabindex="0" data-do="chat" data-value="${esc(c.id)}">${job ? icon(job.review ? 'CircleDot' : 'LoaderCircle',15,job.review ? '' : 'spin') : icon('MessageSquare', 15)}<span title="${esc(c.title)}">${esc(c.title)}</span><time>${esc(label)}</time>${remote ? '' : btn('chatMenu', 'Ellipsis', 'Действия', c.id)}</div>`
    })
    .join('')
}
function formatPath(path) {
  const name = nameOf(path),
    dir = path.slice(0, -name.length - 1)
  return `${fileIcon(path)}<span class="truncate">${esc(name)}</span>${dir ? `<small class="truncate">${esc(dir)}</small>` : ''}`
}
function entryFile() {
  const candidates = [
    'src/main.rs',
    'src/lib.rs',
    'src/main.tsx',
    'src/app.tsx',
    'src/app/page.tsx',
    'src/app.jsx',
    'src/main.ts',
    'src/main.js',
    'src/index.ts',
    'src/index.js',
    'app/page.tsx',
    'main.py',
    'app.py',
    'index.ts',
    'index.js',
    'index.html',
    'main.go',
    'main.rs',
    'main.cpp',
    'readme.md',
  ]
  const names = new Map(state.files.map((p) => [p.toLowerCase(), p]))
  return (
    names.get(candidates.find((p) => names.has(p))) ||
    state.files.find((p) => languageFor(p)[1] !== 'Текст' && !p.endsWith('.min.js'))
  )
}
const tasks = [
  ['BookOpen', 'Объяснить код', 'Объясни, что делает этот код и как связаны его части.'],
  [
    'FileSearch',
    'Проверить на ошибки',
    'Проверь код на ошибки. Для каждой укажи строку и пример, на котором она проявится.',
  ],
  [
    'ListChecks',
    'Подобрать тесты',
    'Предложи тесты для этого кода. Включи граничные случаи и ожидаемые результаты.',
  ],
]
function renderShortcuts() {
  const parent = $('#shortcuts')
  const path = currentFile?.path
  const selected = editor?.selected()
  if (
    !path ||
    chat?.turns.length ||
    compact() ||
    side.classList.contains('chat-only') ||
    side.classList.contains('code-only') ||
    (dirtyFiles.has(path) && !selected?.text)
  ) {
    parent.replaceChildren()
    return
  }
  const range = selected?.text
    ? ` · ${selected.start}${selected.start === selected.end ? '' : '–' + selected.end}`
    : ''
  parent.innerHTML =
    `<div class="deskHead">${fileIcon(path)}<span class="truncate">${esc(nameOf(path))}${range}</span></div>` +
    tasks
      .map(
        ([ic, label], i) =>
          `<button class="row" data-do="task" data-value="${i}">${icon(ic, 15)}${label}${icon('ArrowRight', 14)}</button>`,
      )
      .join('')
}
function prepareTask(index) {
  const prompt = tasks[index][2]
  if (!currentFile || input.value) return
  if (editor?.selected().text) {
    quote()
    setPrompt(input.value + '\n' + prompt)
  } else {
    add(currentFile.path)
    setPrompt(prompt)
  }
}
function renderSources() {
  renderShortcuts()
  const first = currentFile?.path
  const inRequest = attachments.includes(first)
  $('#quickAttach').innerHTML =
    first && !inRequest && !dirtyFiles.has(first) && (!compact() || chat?.turns.length)
      ? `<button class="row" data-do="add" data-value="${esc(first)}" title="Прикрепить ${esc(first)}">${fileIcon(first)}<span>${esc(nameOf(first))}</span>${icon('Plus', 13)}</button>`
      : ''
  $('#sources').innerHTML = ''
  if (!compact() && !side.classList.contains('chat-only') && !drawer.hidden) return
  if (state.loadMessage && !state.files.length) {
    $('#sources').innerHTML = `<div class="empty-note">${esc(state.loadMessage)}</div>`
    return
  }
  const choices = [
    ...new Set(
      [
        first,
        ...[...tabs].reverse(),
        entryFile(),
        ...state.files.filter((p) => languageFor(p)[1] !== 'Текст'),
      ].filter(Boolean),
    ),
  ].slice(0, 5)
  if (!choices.length) return
  $('#sources').innerHTML =
    `<div class="deskHead">Файлы проекта${btn('search', 'Search', 'Найти файл')}</div>` +
    choices
      .map(
        (p) =>
          `<div class="row file" role="button" tabindex="0" data-do="file" data-value="${esc(p)}">${formatPath(p)}<div class="spacer"></div>${attachments.includes(p) ? btn('remove', 'Check', 'Убрать из запроса', p) : btn('add', 'Plus', 'Прикрепить файл', p)}</div>`,
      )
      .join('')
}
function toggleFolder(path) {
  folders.has(path) ? folders.delete(path) : folders.add(path)
  renderFiles()
}
function renderFiles() {
  const root = $('#tree')
  const focused = root.contains(document.activeElement) ? document.activeElement.dataset : null
  const focus = focused ? [focused.do, focused.value] : null
  renderSources()
  if (state.loadMessage && !state.files.length) {
    $('#filecount').textContent = ''
    root.innerHTML = `<div class="empty-note">${esc(state.loadMessage)}</div>`
    return
  }
  const n = state.files.length
  const noun =
    n % 100 >= 11 && n % 100 <= 14
      ? 'файлов'
      : n % 10 === 1
        ? 'файл'
        : n % 10 >= 2 && n % 10 <= 4
          ? 'файла'
          : 'файлов'
  $('#filecount').textContent = `${n}${n === 5000 ? '+' : ''} ${noun}`
  const tree = new Map()
  for (const path of state.files) {
    const parts = path.split('/')
    let node = tree
    parts.forEach((s, i) => {
      if (i === parts.length - 1) node.set(s, null)
      else {
        if (!node.has(s)) node.set(s, new Map())
        node = node.get(s)
      }
    })
  }
  const active = currentFile?.path
  const walk = (node, prefix = '', depth = 0) => {
    const entries = [...node]
      .sort((a, b) => Number(!!b[1]) - Number(!!a[1]))
      .map(([name, children]) => {
        const path = prefix + name
        const p = esc(path), label = esc(name), level = `--tree-depth:${Math.min(depth, 5)}`
        if (children) {
          const open = folders.has(path), activeBranch = active?.startsWith(path + '/')
          return `<li class="tree-node" style="${level}"><button type="button" tabindex="0" class="row tree-item tree-folder${activeBranch ? ' has-current' : ''}" aria-expanded="${open}" data-do="folder" data-value="${p}" title="${p}">${icon(open ? 'ChevronDown' : 'ChevronRight', 14, 'tree-arrow')}<span class="tree-glyph" aria-hidden="true">${icon(open ? 'FolderOpen' : 'Folder', 16, 'folder')}</span><span class="tree-name">${label}</span></button>${open ? walk(children, path + '/', depth + 1) : ''}</li>`
        }
        const selected = active === path
        const kind = treeFileKind(path)
        const fileType = kind.name ? ' · ' + esc(kind.name) : ''
        return `<li class="tree-node tree-file-row" style="${level}"><button type="button" tabindex="0" class="row file tree-item${selected ? ' selected' : ''}" ${selected ? 'aria-current="true"' : ''} data-do="file" data-value="${p}" title="${p}${fileType}" aria-label="${label}${fileType}"><span class="tree-glyph" aria-hidden="true">${kind.glyph}</span><span class="tree-name">${label}</span></button><button type="button" tabindex="0" class="attach tree-attach" data-do="add" data-value="${p}" title="Добавить в запрос" aria-label="Прикрепить ${label}">${icon('Plus', 14)}</button></li>`
      })
      .join('')
    return `<ul class="tree-list" role="list" ${depth === 0 ? 'aria-label="Файлы проекта"' : ''}>${entries}</ul>`
  }
  root.innerHTML = tree.size ? walk(tree) : '<div class="empty-note">В проекте пока нет файлов</div>'
  // Keep focus on the same disclosure, file, or attachment after a re-render.
  if (focus?.[0] && focus[1] && !side.classList.contains('collapsed')) {
    const [action, path] = focus
    const target = root.querySelector(`[data-do="${CSS.escape(action)}"][data-value="${CSS.escape(path)}"]`)
    // The secondary button becomes visible when its file row owns focus.
    if (action === 'add') target?.previousElementSibling?.focus({ preventScroll: true })
    target?.focus({ preventScroll: true })
  }
}
let scanID = 0
async function refresh(initial = false) {
  const id = ++scanID
  const before = readID
  const button = $('[data-do=refresh]')
  button.disabled = true
  button.querySelector('svg').classList.add('spin')
  state.loadMessage = 'Читаю файлы…'
  if (!state.files.length) renderFiles()
  const pending = setTimeout(() => {
    if (id !== scanID || state.files.length) return
    state.loadMessage = 'Ожидаю доступ к папке. Можно открыть другой проект.'
    renderFiles()
  }, 2100)
  try {
    const files = await api('files')
    if (id !== scanID) return false
    state.files = files
    state.loadMessage = ''
    renderFiles()
    if (initial && before === readID && !remote && !compact() && drawer.hidden) {
      const path = entryFile()
      if (path) openFile(path, true).catch(() => {})
    }
    return true
  } catch (e) {
    if (id !== scanID) return false
    state.loadMessage = e.message
    renderFiles()
    throw e
  } finally {
    clearTimeout(pending)
    if (id === scanID) {
      button.disabled = false
      button.querySelector('svg').classList.remove('spin')
    }
  }
}
function openSearch(onlyFiles = false, outline = false) {
  const title = outline ? 'Перейти к символу' : onlyFiles ? 'Прикрепить файл' : 'Быстрый переход'
  const placeholder = outline ? currentFile?.path : onlyFiles ? 'Имя файла' : 'Файлы и чаты проекта'
  dialog(
    title,
    `<div class="queryBar">${icon(outline ? 'ListTree' : 'Search', 18)}<input id="query" autofocus autocomplete="off" aria-label="${esc(title)}" placeholder="${esc(placeholder)}"><button type="button" data-do="close" title="Закрыть (Esc)"><kbd>esc</kbd>${icon('X', 16)}</button></div>
    <div id="results" class="scroll"></div>`,
    () => $('#results .picked')?.click(),
  )
  const field = $('#query')
  const results = $('#results')
  const filter = () => {
    const term = field.value.trim().toLowerCase()
    if (outline) {
      results.innerHTML = (editor?.navigation.items() || [])
        .filter((s) => s.name.toLowerCase().includes(term))
        .map(symbolRow)
        .join('')
    } else {
      const chats = onlyFiles
        ? []
        : state.chats.filter((c) => c.title.toLowerCase().includes(term)).slice(0, 8)
      const files = state.files.filter((p) => p.toLowerCase().includes(term))
      if (term)
        files.sort(
          (a, b) =>
            Number(nameOf(b).toLowerCase().startsWith(term)) -
            Number(nameOf(a).toLowerCase().startsWith(term)),
        )
      results.innerHTML =
        (chats.length
          ? '<div class="menuhead">Чаты</div>' +
            chats.map((c) => item('chat', c.title, 'MessageSquare', c.id)).join('')
          : '') +
        (files.length
          ? '<div class="menuhead">Файлы</div>' +
            files
              .slice(0, 80)
              .map(
                (p) =>
                  `<button type="button" class="menuitem" data-do="${onlyFiles ? 'add' : 'file'}" data-value="${esc(p)}">${formatPath(p)}${onlyFiles && attachments.includes(p) ? icon('Check', 15) : ''}</button>`,
              )
              .join('')
          : '')
    }
    if (!results.children.length) results.innerHTML = '<div class="empty-note">Ничего не найдено</div>'
    results.querySelector('button')?.classList.add('picked')
    results.scrollTop = 0
  }
  field.onkeydown = (e) => {
    if (!['ArrowUp', 'ArrowDown'].includes(e.key)) return
    e.preventDefault()
    const rows = [...results.querySelectorAll('button')]
    if (!rows.length) return
    const active = results.querySelector('.picked')
    const index = (rows.indexOf(active) + (e.key === 'ArrowUp' ? -1 : 1) + rows.length) % rows.length
    active?.classList.remove('picked')
    rows[index].classList.add('picked')
    rows[index].scrollIntoView({ block: 'nearest' })
  }
  field.oninput = filter
  filter()
  field.focus()
}
function tags() {
  renderSources()
  $('#attachments').innerHTML = attachments
    .map(
      (p) =>
        `<button type="button" data-do="remove" data-value="${esc(p)}" title="${esc(p)}" aria-label="Убрать из запроса ${esc(nameOf(p))}" class="tag">${fileIcon(p)}<span class="truncate">${esc(nameOf(p))}</span>${icon('X', 13)}</button>`,
    )
    .join('')
  if (desktopNext) {
    const name = esc(desktopNext.name)
    $('#attachments').insertAdjacentHTML('beforeend', `<button type="button" class="tag" data-do="detachDesktop" title="Отключить окно · ${name}">${icon('Monitor',14)}<bdi class="truncate">${name}</bdi>${icon('X',13)}</button>`)
  }
}
function add(path) {
  if (!attachments.includes(path)) {
    if (attachments.length >= 10) throw Error('Можно добавить до 10 файлов')
    attachments.push(path)
  }
  tags()
  fit()
  input.focus()
}
const defaultPlaceholder = input.placeholder
function fit() {
  const live = activeTurn?.accepting
  const followup = $('#steer')
  followup.hidden = !live || !input.value.trim()
  followup.disabled = !!activeTurn?.session.sending || !!attachments.length
  followup.title = attachments.length ? 'Уберите вложения, чтобы отправить уточнение' : 'Уточнить задачу (Enter)'
  input.placeholder = live ? 'Уточнить текущую задачу…' : disconnectedTask() ? 'Черновик для задачи…' : defaultPlaceholder
  $('#composer').classList.toggle('hasText', !!input.value.trim() || !!busy)
  $('#shortcuts').hidden = !!input.value || !!attachments.length
  input.style.height = '0px'
  input.style.height = input.scrollHeight + 'px'
  reportNativeDrafts()
}
let draftSequence = 0, draftVersion = 0
function setPrompt(text, version = ++draftSequence) {
  draftVersion = version
  input.value = text
  fit()
  if (text || (!narrow() && !remote)) input.focus()
  input.setSelectionRange(text.length, text.length)
}
// Drafts stay in memory, including in temporary sessions. The map only holds
// inactive composers; the current draft is the textarea and attachment list.
const pendingPrompts = new Map()
function hasPromptDrafts() {
  return !!(input.value || attachments.length || pendingPrompts.size)
}
// Keep the same follow-up identity when a chat is detached and watched again.
const steerSessions = new Map()
let chatRequest = 0
function switchChat(next) {
  desktopNext = null
  const key = chat?.id || ''
  if (input.value || attachments.length)
    pendingPrompts.set(key, { text: input.value, files: attachments.slice(), version: draftVersion })
  else pendingPrompts.delete(key)
  if (!remote && (chat?.id || "") !== (next?.id || "")) {
    if (!next) browserDraft = "draft:" + crypto.randomUUID()
    web.resetView()
  }
  $('#startAfter').value = ''
  $('#withoutTests').checked = false
  chat = next
  $('#taskStatus').open = false
  renderControls()
  const draftKey = chat?.id || ''
  const draft = pendingPrompts.get(draftKey)
  pendingPrompts.delete(draftKey)
  attachments = draft?.files || []
  showChat()
  tags()
  renderChats()
  renderMessages()
  setPrompt(draft?.text || '', draft?.version)
  if (!drawer.hidden && !currentFile) changes()
}
function leaveRun() {
  const view = liveView
  if (!view?.background || !view.id) return idle()
  liveView = activeTurn = null
  view.reader?.cancel().catch(() => {})
  busy = false
  web.clearReview()
  renderControls()
}
function newChat() {
  leaveRun()
  ++chatRequest
  switchChat(null)
}
let jobReads = 0
async function refreshJobs(background = false) {
  if (remote || state.private || (background && (document.hidden || switchingProject))) return []
  const n = ++jobRequest, root = state.root
  ++jobReads
  try {
    const jobs = await api('runs')
    if (n !== jobRequest || root !== state.root || state.private ||
        (background && (document.hidden || switchingProject))) return activeJobs
    if (JSON.stringify(activeJobs) !== JSON.stringify(jobs)) {
      activeJobs = jobs
      const ids = new Set(jobs.map(r => r.id))
      state.chats = [...jobs.map(r => state.chats.find(c => c.id === r.id) || r),
        ...state.chats.filter(c => !ids.has(c.id))]
      // Only these inbox containers are rebuilt. Leave editor/review focus alone.
      const focused = document.activeElement
      const inbox = focused?.closest('#runTabs, #chats')
      renderChats()
      if (inbox && !focused.isConnected && focused.dataset.do && focused.dataset.value) {
        inbox.querySelector(`[data-do="${CSS.escape(focused.dataset.do)}"][data-value="${CSS.escape(focused.dataset.value)}"]`)
          ?.focus({ preventScroll: true })
      }
    }
    return jobs
  } finally {
    --jobReads
  }
}
async function loadChat(id) {
  if (!id) return newChat()
  if (!liveView?.background || !liveView.id) idle()
  const req = ++chatRequest
  const jobs = await refreshJobs()
  const next = await api('chat', { id })
  if (req !== chatRequest || switchingProject) return
  leaveRun()
  const job = jobs.find(r => r.id === id)
  const turn = next.turns.at(-1)
  if (job && turn && !turn.outcome) {
    next.turns.pop()
    switchChat(next)
    return runView({ prompt: turn.prompt, source: turn, sharing: job.sharing })
  }
  switchChat(next)
}
const lastSaves = new Map()
function init(data) {
  desktopNext = null
  ++jobRequest
  steerSessions.clear()
  activeJobs = []
  shareNext = false
  lastSaves.clear()
  web.resetView()
  autonomous = false
  state.private = false
  Object.assign(state, data)
  if (remote && state.settings) {
    let theme
    try {
      theme = localStorage.getItem('earai-theme')
    } catch {}
    if (['light', 'dark', 'system'].includes(theme)) state.settings.theme = theme
    if (state.settings.theme === 'system') {
      state.settings.theme = visibleTheme('system')
      try { localStorage.setItem('earai-theme', state.settings.theme) } catch {}
    }
  }
  team = remote || cloud(state.settings) ? 0 : state.settings.reviewers || 0
  side.hidden = false
  $('#connected').textContent = ''
  setZoom(false)
  if (remote) {
    document.body.classList.add('paired-device')
    document.body.classList.toggle('readonly', !data.edit)
    $('#devices').innerHTML = icon('LogOut') + '<span id="connected"></span>'
    $('#devices').title = 'Завершить сеанс'
    $('#devices').dataset.do = 'logout'
    $('#model').disabled = true
    $('#project').disabled = true
    $('#project').dataset.do = 'noop'
  }
  ++readID
  unmount()
  tabs = []
  drawer.replaceChildren()
  folders.clear()
  currentFile = null
  drawer.hidden = true
  $('#terminal').hidden = true
  $('#termLog').textContent = ''
  $('#command').value = ''
  cmdHistory = []
  cmdIndex = 0
  $('#changeButton').classList.remove('active')
  chat = null
  input.value = ''
  attachments = []
  resetBuffers()
  applyTheme()
  renderFiles()
  renderControls()
  newChat()
  navigation = []
  historyIndex = -1
  updateNav()
  if (!compact()) side.classList.add('code-only')
  panelLabel()
  fit()
  safe(refresh)(true)
  safe(check)()
}
async function openFolder(path, discardPrompts = false) {
  idle()
  if (state.private) throw Error('Сначала завершите временный сеанс через значок замка в чате.')
  if (saving || switchingProject) return
  if (dirtyFiles.size) {
    const path = dirtyFiles.values().next().value
    await openFile(path)
    toast('Сохраните или отмените правки перед сменой проекта')
    return
  }
  if (!discardPrompts && hasPromptDrafts()) {
    return confirmAction(
      'Сменить проект?',
      'Черновики сообщений, включая списки вложений, будут сброшены.',
      'Сменить без сохранения',
      () => openFolder(path, true),
      true,
    )
  }
  switchingProject = side.inert = true
  try {
    const next = await api('open', { path, deferFiles: true })
    // Discard only after the server has committed the new project.
    if (modal.open) modal.close()
    side.inert = false
    init(next)
  } finally {
    switchingProject = side.inert = false
  }
}
window.earaiFolder = safe(openFolder)
function pick() {
  if (remote) return
  idle()
  if (native) return native.postMessage('folder')
  dialog(
    'Открыть проект',
    `<label for="path">Полный путь к папке</label><input id="path" autofocus value="${esc(state.root)}" required>${bottom('Открыть')}`,
    () => openFolder($('#path').value),
  )
  $('#path').select()
}

let editor = null,
  tabs = [],
  readID = 0,
  saving = false,
  switchingProject = false,
  wrap = compact()
const positions = new Map()
// Keep edited buffers in memory only, scoped to this project and device session.
const drafts = new Map()
const dirtyFiles = new Set()
let settingsDraft = false
let lastDraftSignal
function hasUnsavedDrafts() {
  return !!(dirtyFiles.size || settingsDraft || hasPromptDrafts())
}
function reportNativeDrafts() {
  if (!native) return
  const signal = hasUnsavedDrafts() ? 'dirty' : 'clean'
  if (signal !== lastDraftSignal) {
    native.postMessage(signal)
    lastDraftSignal = signal
  }
}
function markDirty(path, changed) {
  if (dirtyFiles.has(path) === changed) return
  if (changed) dirtyFiles.add(path)
  else {
    dirtyFiles.delete(path)
    drafts.delete(path)
  }
  reportNativeDrafts()
  if (currentFile?.path === path) {
    $('#tabs .current')?.classList.toggle('modified', changed)
    renderSources()
  }
}
function resetBuffers() {
  ++chatRequest
  pendingPrompts.clear()
  positions.clear()
  drafts.clear()
  dirtyFiles.clear()
  reportNativeDrafts()
}
window.addEventListener('beforeunload', (event) => {
  if (!native && hasUnsavedDrafts()) {
    event.preventDefault()
    event.returnValue = true
  }
})
function unmount() {
  $('#fileInfo').replaceChildren()
  if (!editor) return
  const { path, content } = currentFile
  positions.set(path, editor.position())
  if (dirtyFiles.has(path)) drafts.set(path, { content, state: editor.snapshot() })
  editor.close()
  editor = null
}
function setZoom(expanded) {
  side.classList.toggle('chat-only', expanded)
  const b = $('#zoom')
  b.title = expanded ? 'Вернуть редактор' : 'Развернуть чат'
  b.setAttribute('aria-label', b.title)
  b.innerHTML = icon(expanded ? 'Minimize2' : 'Maximize2', 16)
  renderSources()
  fit()
}
function mobilePane(code) {
  if (code) setZoom(false)
  side.classList.toggle('mobile-code', code)
  if (narrow()) side.classList.add('collapsed')
  panelLabel()
}
function panelLabel() {
  const code = side.classList.contains('mobile-code')
  const browser = side.dataset.surface === 'web'
  const text = compact()
    ? code
      ? 'К чату'
      : browser
        ? 'К браузеру'
        : 'К файлам'
    : side.classList.contains('code-only')
      ? 'Показать чат (⌘I)'
      : 'Скрыть чат (⌘I)'
  const toggle = $('#panelButton')
  toggle.title = text
  toggle.setAttribute('aria-label', text)
  toggle.innerHTML = icon('MessageSquare', 16) + '<span>Чат</span>'
  const visible = compact() ? !code : !side.classList.contains('code-only')
  toggle.classList.toggle('active', visible)
  toggle.setAttribute('aria-expanded', String(visible))
}
function currentFileReview() {
  if (!editorPreview() || !currentFile) return null
  const review = messages.querySelector('.progress .changeLedger')
  return review?.dataset.file === currentFile.path ? review : null
}
function editorFileProof() {
  const element = $('#editorFileProof')
  if (!element) return
  const review = currentFileReview()
  element.hidden = !review
  const evidence = review ? [...review.querySelectorAll('.ledgerResults > div')].map(row =>
    row.querySelector('dt').textContent + ': ' + row.querySelector('dd').textContent).join(' · ') : ''
  const status = element.querySelector('.editorFileEvidence')
  if (status.textContent !== evidence) status.textContent = evidence
}
let observedReview = null
const reviewVisibility = new IntersectionObserver(([entry]) => {
  if (entry.target === observedReview)
    $('#reviewNotice').classList.toggle('review-in-view', entry.intersectionRatio >= .99)
}, { root: messages, threshold: [0, .99, 1] })
function updateReviewEntry() {
  const review = messages.querySelector('.progress .review')
  const pending = !!review
  const lifecycle = taskLifecycle(chat?.turns.at(-1), liveView, pending)
  const status = $('#taskLifecycle')
  const stateLabel = $('#taskLifecycleLabel')
  status.hidden = !lifecycle?.label
  status.dataset.phase = lifecycle?.phase || ''
  if (stateLabel.textContent !== (lifecycle?.label || '')) stateLabel.textContent = lifecycle?.label || ''
  status.querySelector('[data-do=taskDetail]').hidden = !lifecycle?.details
  const notice = $('#reviewNotice')
  notice.hidden = !pending
  if (editorWorkspace) {
    // Keep the jump link if the reader has scrolled away from the decision.
    const target = review?.querySelector('[data-do=approve]') || null
    if (target !== observedReview) {
      reviewVisibility.disconnect()
      notice.classList.remove('review-in-view')
      observedReview = target
      if (target) reviewVisibility.observe(target)
    }
    if (liveView?.task) {
      const node = messages.lastElementChild
      if (node?.classList.contains('agentTurn')) paintTurnPhase(node, liveView.task, review)
    }
  }
  const button = $('#changeButton')
  button.querySelector('.reviewDot').hidden = !pending
  button.querySelector('span').textContent = pending ? 'Проверка' : 'Изменения'
  const label = pending ? 'Открыть действие на проверке' : 'Изменения в чате'
  button.title = label
  button.setAttribute('aria-label', label)
  editorFileProof()
}
function jumpToReview() {
  const card = messages.querySelector('.progress .review')
  if (!card) return
  showChat()
  card.focus({ preventScroll: true })
  card.scrollIntoView({ block: 'nearest' })
}
function showChat() {
  side.classList.remove('code-only')
  mobilePane(false)
  renderSources()
  fit()
}
function panel() {
  if (compact()) {
    if (side.classList.contains('mobile-code')) return showChat()
    if (side.dataset.surface === 'web') {
      mobilePane(true)
      return
    }
    if (drawer.hidden && $('#terminal').hidden) {
      const first = entryFile()
      if (first) return openFile(first)
      side.classList.remove('collapsed')
      return
    }
    mobilePane(true)
  } else {
    const focus = focusedEditorMenuAnchor()
    if (editorMenuAnchor()) closeMenu()
    setZoom(false)
    side.classList.toggle('code-only')
    panelLabel()
    renderSources()
    scrollEnd()
    restoreEditorMenuFocus(focus)
  }
  fit()
}
function hideDrawer() {
  if (saving || switchingProject) return
  ++readID
  unmount()
  currentFile = null
  drawer.hidden = true
  drawer.replaceChildren()
  $('#changeButton').classList.remove('active')
  showChat()
  renderFiles()
}
function renderTabs() {
  const strip = $('#tabs')
  if (!strip) return
  strip.innerHTML = tabs
    .map((path) => {
      const active = currentFile?.path === path
      const label = tabs.some((p) => p !== path && nameOf(p) === nameOf(path)) ? path : nameOf(path)
      return `<div class="fileTab ${active ? 'current' : ''} ${dirtyFiles.has(path) ? 'modified' : ''}"><button data-do="tab" data-value="${esc(path)}" aria-pressed="${active}" title="${esc(path)}">${treeFileKind(path).glyph}<span class="truncate">${esc(label)}</span></button>${btn('closeTab', 'X', 'Закрыть ' + nameOf(path), path)}</div>`
    })
    .join('')
  if (!currentFile)
    strip.insertAdjacentHTML(
      'beforeend',
      `<div class="fileTab current changesTab">${btn('hideDrawer', 'GitCompare', 'Вернуться к коду', '', 'Изменения')}${btn('hideDrawer', 'X', 'Закрыть изменения')}</div>`,
    )
  const active = strip.querySelector('.current')
  if (active) active.scrollIntoView({ inline: 'nearest', block: 'nearest' })
}
async function closeTab(path) {
  const index = tabs.indexOf(path)
  if (index < 0 || saving || switchingProject) return
  if (dirtyFiles.has(path)) {
    if (currentFile?.path !== path) await openFile(path)
    if (currentFile?.path !== path) return
    dialog(
      'Сохранить изменения?',
      `<p>${esc(path)}</p>
      <div class="line bottom">
      <button type="button" class="danger" id="discardTab">Не сохранять</button>
      <button type="button" data-do="close" class="secondary">Отмена</button>
      <button class="solid" type="submit">Сохранить</button></div>`,
      async () => {
        await saveFile()
        modal.close()
        if (!dirtyFiles.has(path)) await closeTab(path)
      },
    )
    $('#discardTab').onclick = safe(async () => {
      modal.close()
      markDirty(path, false)
      showFile(false)
      await closeTab(path)
    })
    return
  }
  if (currentFile?.path !== path) {
    tabs.splice(index, 1)
    positions.delete(path)
    renderTabs()
    renderSources()
    return
  }
  const next = tabs[index + 1] || tabs[index - 1]
  if (next) await openFile(next)
  else hideDrawer()
  if (currentFile?.path === path) return
  tabs = tabs.filter((p) => p !== path)
  positions.delete(path)
  renderTabs()
  renderSources()
}
function reveal(path) {
  let folder = ''
  for (const part of path.split('/').slice(0, -1)) {
    folder += (folder ? '/' : '') + part
    folders.add(folder)
  }
}
function showFile(edit = false, draft = null) {
  ++readID
  unmount()
  const { path, content } = currentFile
  const crumb = path.split('/').map(esc).join(icon('ChevronRight', 11))
  $('#changeButton').classList.remove('active')
  drawer.hidden = false
  drawer.innerHTML = `<div class="tabBar"><div id="tabs"></div>
    ${btn('search', 'Plus', 'Быстрый переход (⌘K)')}<div class="spacer"></div>
    ${btn('findCode', 'Search', 'Найти в файле (⌘F)')}
    ${btn('map', 'MapIcon', 'Миникарта')}
    ${btn('wrap', 'WrapText', 'Перенос строк')}
    <button id="editorFileMore" type="button" class="editorPreviewControl" data-do="editorFileMore" aria-controls="popup" aria-expanded="false" title="Действия редактора">${icon('Ellipsis', 16)}</button>
    ${!edit && lastSaves.get(path)?.after === content ? btn('restoreFile', 'Undo2', 'Отменить сохранение') : ''}
    ${edit ? btn('save', 'Save', 'Сохранить (⌘S)', '', 'Сохранить') + btn('cancelEdit', 'X', 'Отменить редактирование') : btn('edit', 'Pencil', 'Редактировать')}
    </div>
    <div class="trail">
      <div class="path" title="${esc(path)}"><button data-do="search" title="Быстрый переход (⌘K)">${crumb}</button><button data-do="symbols" title="Структура файла (⌘⇧O)" id="pathSymbol"></button></div>
      <div id="editorFileProof" hidden aria-label="Проверка правки" role="region">
        <button type="button" data-do="editorLab">${icon('FlaskConical', 15)}Открыть Lab</button>
        <span class="editorFilePending">Правка не применена</span>
        <span class="editorFileEvidence" role="status"></span>
        <button type="button" data-do="reviewJump">К предложению</button>
      </div>
      <div class="spacer"></div>
      ${btn('quote', 'TextSelect', 'Добавить выделение в запрос (⌘L)', '', 'В чат')}
      ${btn('add', 'Paperclip', 'Прикрепить файл', path)}
    </div>
    <div id="codePane"><div id="sourceCode"></div>
      <div id="mini" title="Перейти к строке" tabindex="0" role="navigation" aria-label="Миникарта файла"><canvas aria-hidden="true"></canvas><span></span></div>
    </div>`
  $('#fileInfo').innerHTML = `<button id="coordinates" data-do="line" title="Перейти к строке (⌃G)"></button>
    <div class="spacer"></div><span class="encoding">UTF-8</span><span class="encoding">${content.includes('\r\n') ? 'CRLF' : 'LF'}</span>
    <button data-do="symbols" title="Перейти к символу (⌘⇧O)">${treeFileKind(path).glyph}${languageFor(path)[1]}</button>`
  drawer
    .querySelector('[data-do=map]')
    .setAttribute('aria-pressed', String(!side.classList.contains('no-map')))
  renderTabs()
  drawer.querySelector('[data-do=wrap]').classList.toggle('active', wrap)
  const original = edit ? content.replace(/\r\n?/g, '\n') : ''
  editor = mountEditor(
    $('#sourceCode'),
    currentFile,
    edit,
    wrap,
    positions.get(path),
    (s, changed) => {
      const pos = s.selection.main
      const line = s.doc.lineAt(pos.head)
      $('#coordinates').textContent = `Стр. ${line.number}, столб. ${pos.head - line.from + 1}`
      if (changed) markDirty(path, edit && s.doc.toString() !== original)
      drawer.querySelector('[data-do=quote]').hidden = pos.empty
      if (!changed && !side.classList.contains('code-only')) renderShortcuts()
    },
    draft,
  )
  drafts.delete(path)
  editorFileProof()
  reveal(path)
  renderFiles()
  $('#tree .selected')?.scrollIntoView({ block: 'nearest' })
  fit()
}
let navigation = [],
  historyIndex = -1
function updateNav() {
  $('#back').disabled = historyIndex <= 0
  $('#forward').disabled = historyIndex >= navigation.length - 1
}
function visit(offset) {
  const index = historyIndex + offset
  if (navigation[index]) return openFile(navigation[index], false, index)
}
async function openFile(path, background = false, targetIndex = -1, isCurrent = () => true) {
  if (saving || switchingProject || !isCurrent()) return false
  const id = ++readID
  if (path === currentFile?.path && editor?.edit) {
    if (!background) mobilePane(true)
    return true
  }
  const draft = drafts.get(path)
  if (remote && draft) await api('access')
  const { content } = draft || (await api('read', { path }))
  if (id !== readID || saving || switchingProject || !isCurrent()) return false
  unmount()
  currentFile = { path, content }
  if (!tabs.includes(path)) tabs.push(path)
  if (targetIndex >= 0) historyIndex = targetIndex
  else if (navigation[historyIndex] !== path) {
    navigation.splice(historyIndex + 1)
    navigation.push(path)
    if (navigation.length > 80) navigation.shift()
    historyIndex = navigation.length - 1
  }
  updateNav()
  if (!background) {
    web.revealCode()
    mobilePane(true)
  }
  showFile(!!draft, draft?.state)
  return true
}
async function saveFile() {
  idle()
  if (!editor?.edit || saving || switchingProject) return
  const after = editor.text()
  saving = true
  try {
    if (after !== currentFile.content) {
      const change = { path: currentFile.path, before: currentFile.content, after }
      await api('save', change)
      lastSaves.delete(change.path)
      lastSaves.set(change.path, change)
      if (lastSaves.size > 12) lastSaves.delete(lastSaves.keys().next().value)
      currentFile.content = after
    }
    if (editor.text() === after) {
      markDirty(currentFile.path, false)
      showFile()
    } else {
      // Input that arrived while awaiting the write is still unsaved.
      const pending = editor.snapshot()
      markDirty(currentFile.path, true)
      showFile(true, pending)
    }
    toast('Файл сохранён')
  } finally {
    saving = false
  }
}
function quote() {
  const { text, start, end } = editor.selected()
  if (!text) return
  const fence = '`'.repeat(
    Math.max(3, 1 + (text.match(/`+/g) || []).reduce((a, s) => Math.max(a, s.length), 0)),
  )
  const block =
    currentFile.path +
    ' L' +
    start +
    (end === start ? '' : '–' + end) +
    '\n' +
    fence +
    currentFile.path.split('.').pop().replace(/\W/g, '') +
    '\n' +
    text +
    '\n' +
    fence +
    '\n'
  if (input.value.length + block.length + 1 > input.maxLength) throw Error('Выберите фрагмент поменьше')
  showChat()
  setPrompt(input.value + (input.value ? '\n' : '') + block)
}
function changes(foreground = false, turnIndex = -1) {
  if (saving || switchingProject) return
  ++readID
  unmount()
  currentFile = null
  if (foreground) {
    web.revealCode()
    mobilePane(true)
  }
  drawer.hidden = false
  $('#changeButton').classList.add('active')
  const turns = turnIndex >= 0 ? [chat.turns[turnIndex]] : chat?.turns || []
  const edits = turns.flatMap(editsOf)
  const reverted = turns.flatMap(t => t.steps.filter(s => s.diff && s.state === 'undone'))
  drawer.innerHTML = `<div class="tabBar"><div id="tabs"></div>${btn('search', 'Plus', 'Быстрый переход (⌘K)')}</div>
    <div class="changes scroll">
      <div class="changesHeading"><h2>Изменения в чате</h2><button type="button" data-do="focus">${icon('MessageSquare',15)}К чату</button></div>
      ${edits.length || reverted.length ? [...edits].reverse().map(stepCard).join('') : '<p class="empty-note">Здесь появятся применённые правки агента. Предложения на проверку приходят в чат.</p>'}
      ${reverted.length ? `<div class="activityFacts">Отменённые правки · ${reverted.length}</div>${reverted.reverse().map(stepCard).join('')}` : ''}</div>`
  renderTabs()
  renderFiles()
  fit()
}

async function updateChanged() {
  if (!(await refresh()) || drawer.hidden) return
  if (!currentFile) changes()
  else if (!editor?.edit) {
    if (state.files.includes(currentFile.path)) await openFile(currentFile.path, true)
    else {
      tabs = tabs.filter((p) => p !== currentFile.path)
      hideDrawer()
    }
  }
}
async function undo(step) {
  idle()
  chat = await api('undo', { id: chat.id, step })
  renderMessages()
  await updateChanged()
  toast('Правка отменена')
}
function showLab(id = '') {
  if (remote) return
  if (!id) idle()
  const runScope = id && liveView?.background ? { run_chat: liveView.id, run_turn: liveView.turn } : {}
  return openLab({ id, runScope, state, api, dialog, safe, saveSettings, modal, reviewChanged: editorWorkspace ? updateReviewEntry : editorFileProof })
}
function showTerminal() {
  if (remote) return
  const term = $('#terminal')
  term.hidden = !term.hidden
  if (term.hidden && drawer.hidden) showChat()
  if (!term.hidden) {
    web.revealCode()
    mobilePane(true)
    $('#command').focus()
    $('#termLog').scrollTop = $('#termLog').scrollHeight
  }
  fit()
  scrollEnd()
}
async function command() {
  if (busy === 'terminal') {
    await api('stop')
    return
  }
  idle()
  const field = $('#command'),
    log = $('#termLog'),
    line = field.value
  if (!line.trim()) return
  cmdHistory.push(line)
  cmdIndex = cmdHistory.length
  field.value = ''
  log.textContent += '❯ ' + line + '\n'
  log.scrollTop = log.scrollHeight
  busy = 'terminal'
  renderControls()
  $('#termForm button').innerHTML = icon('Square', 16)
  try {
    const { output } = await api('terminal', { command: line })
    log.textContent += output + '\n'
  } catch (e) {
    log.textContent += e.message + '\n'
  } finally {
    log.scrollTop = log.scrollHeight
    busy = false
    renderControls()
    $('#termForm button').innerHTML = icon('CornerDownLeft')
  }
  await updateChanged()
}
function scrollEnd() {
  messages.scrollTop = messages.scrollHeight
}
function isAtEnd() {
  return messages.scrollHeight - messages.scrollTop - messages.clientHeight < 110
}
function proof(t) {
  const lastWrite = t.steps.findLastIndex(s => s.diff && s.state === 'ok' && !s.blocked)
  const preview = t.steps[lastWrite]?.lab?.after
  const lastCheck = t.steps.slice(lastWrite + 1).findLast((s) => s.evidence) || preview
  const count = lastCheck?.evidence?.passed
  const rows = []
  if (t.memory) rows.push('Записей из памяти · ' + t.memory)
  if (lastWrite >= 0 || lastCheck)
    rows.push(
      !lastCheck
        ? 'После правки проверок нет'
        : lastCheck === preview
          ? 'Проверено на копии · ' + (count || 'exit 0')
          : lastCheck.evidence.exit !== 0
            ? 'Ошибка команды · ' + lastCheck.evidence.exit
            : count
              ? 'Пройдено по отчёту тестов · ' + count
              : 'Команда выполнена · количество тестов неизвестно',
    )
  return rows.length ? `<div class="proof">${icon('ListChecks', 15)}${esc(rows.join(' · '))}</div>` : ''
}
function compactInfo(t) {
  if (!t.saved_tokens) return ''
  return `<details><summary>${icon('History',13)}Контекст сжат <span>≈ ${pretty(t.saved_tokens)} токенов</span>${icon('ChevronDown',12)}</summary><div>Сокращены данные для модели. Полная переписка остаётся в чате.${t.compactions ? ` · ${t.compactions}×` : ''}</div></details>`
}

// Only report completion from a persisted, successful outcome. A missing
// stream, rejection or interrupted job is never painted as a finished result.
const turnActivityLabel = {
  model: 'Ждёт ответа модели',
  response: 'Модель отвечает',
  checking: 'Проверяет правку',
  browser: 'Работает со страницей',
  run: 'Выполняет команду',
  edit: 'Сохраняет файл',
  tool: 'Выполняет действие',
}
function agentTurnPhase(t, review, activity) {
  if (liveView?.task === t && busy === 'send') {
    if (review?.classList.contains('changeLedger')) {
      const blocked = review.querySelector('[data-do=approve]')?.disabled
      return ['decision', blocked
        ? review.querySelector('.ledgerResults') ? 'Применение заблокировано' : 'Правку нужно проверить'
        : 'Правка ждёт подтверждения']
    }
    if (review) return ['decision', {
      run: 'Команда ждёт разрешения',
      browser: 'Действие в браузере ждёт разрешения',
      computer: 'Действие на компьютере ждёт разрешения',
      show_file: 'Открытие файла ждёт разрешения',
      suggest_preference: 'Смена темы ждёт подтверждения',
    }[review.dataset.kind] || 'Действие ждёт подтверждения']
    return ['work', turnActivityLabel[activity] || 'В работе']
  }
  if (t.disconnected) return ['attention', 'Связь прервана']
  if (t.error) return ['attention', 'Нужно проверить']
  if (t.outcome === 'completed') return ['done', 'Готово']
  if (t.outcome === 'declined') return ['attention', 'Отклонено']
  if (t.outcome) return ['attention', 'Не завершено']
  return null
}
function paintTurnPhase(node, turn, review = null) {
  const status = node.querySelector('.turnState')
  if (!status) return
  const activity = node.querySelector('.progress .waiting')?.dataset.activity ||
    (liveView?.task === turn && liveView.responding ? 'response' : '')
  const [phase, label] = agentTurnPhase(turn, review, activity) || ['', '']
  if (status.dataset.phase !== phase) status.dataset.phase = phase
  if (status.textContent !== label) status.textContent = label
  const ear = node.querySelector('.agentCloud')
  if (ear) {
    const view = liveView?.task === turn ? liveView : null
    drawEar(ear, cloudExpression(phase, activity, view, turn))
  }
}
const earUri = svg => 'data:image/svg+xml;base64,' + svg
const earStyles = {
  idle: [earUri(earIdle)],
  thinking: [earUri(earThinkingStill), earUri(earThinking)],
  checking: [earUri(earCheckingStill), earUri(earChecking)],
  relief: [earUri(earRelief)],
}
function drawEar(portrait, expression) {
  if (portrait.dataset.expression === expression) return
  const [still, animated] = earStyles[expression]
  const source = portrait.querySelector('source')
  if (animated) {
    source.srcset = animated
    source.media = '(prefers-reduced-motion: no-preference)'
  } else {
    source.media = 'not all'
    source.removeAttribute('srcset')
  }
  portrait.querySelector('img').src = still
  portrait.dataset.expression = expression
}
const earPortrait = `<picture class="agentCloud" data-expression="idle" aria-hidden="true"><source media="not all"><img src="${earStyles.idle[0]}" width="22" height="22" alt="" draggable="false"></picture>`
// The shell identity is static. Only a real Agent turn drives an expression.
if (earEnabled) {
  for (const mark of document.querySelectorAll('.chatHead > .mark, #showThread > .mark')) {
    const portrait = document.createElement('img')
    portrait.className = 'earChatIdentity'
    portrait.src = earStyles.idle[0]
    portrait.width = portrait.height = 22
    portrait.alt = ''
    portrait.draggable = false
    portrait.setAttribute('aria-hidden', 'true')
    mark.replaceWith(portrait)
  }
}
// These are references to files in the project, not hosted attachments.
function messageFile(path, counts) {
  if (typeof path !== 'string' || /^[a-z][a-z0-9+.-]*:/i.test(path) ||
      /[\\\u0000-\u001f\u007f-\u009f\u202a-\u202e\u2066-\u2069]/u.test(path) ||
      path.split('/').some((part) => !part || part === '.' || part === '..')) {
    return `<span class="sentFile">${icon('File', 18)}Вложение недоступно</span>`
  }
  const filename = nameOf(path)
  const label = counts.get(filename) > 1 ? path : filename
  const suffix = filename.match(/\.([a-z0-9]{1,10})$/i)?.[1]?.toUpperCase() || ''
  const image = /^(PNG|JPE?G|GIF|WEBP|AVIF|HEIC|HEIF|TIFF?|BMP|ICO|SVG)$/.test(suffix)
  const binary = image || /^(PDF|DOCX?|XLSX?|PPTX?|ZIP|GZ|WOFF2?|TTF)$/.test(suffix)
  const type = suffix || 'Файл проекта'
  const glyph = binary ? icon(image ? 'Image' : 'FileText', 18) : fileIcon(path)
  const body = `<span class="sentGlyph" aria-hidden="true">${glyph}</span><span class="sentName"><bdi>${esc(label)}</bdi><small>${esc(type)}${binary ? ' · ' + 'Без предпросмотра' : ''}</small></span>`
  if (binary) return `<span class="sentFile">${body}</span>`
  return `<button type="button" class="sentFile" data-do="file" data-value="${esc(path)}" aria-label="Открыть файл проекта: ${esc(label)}">${body}</button>`
}
function userMessage(turn) {
  const files = Array.isArray(turn.files) ? turn.files : []
  const counts = new Map()
  for (const path of files) {
    if (typeof path !== 'string') continue
    const name = nameOf(path)
    counts.set(name, (counts.get(name) || 0) + 1)
  }
  const cards = files.length ? `<div class="sentFiles">${files.map((p) => messageFile(p, counts)).join('')}</div>` : ''
  const prompt = turn.prompt ? `<span class="userPrompt" dir="auto">${esc(turn.prompt)}</span>` : ''
  return `<div class="userBubble"><span class="turnAuthor">Вы</span>${cards}${prompt}</div>`
}
const pageSize = 16
let historyStart = 0
function olderPage() {
  const end = historyStart
  historyStart = Math.max(0, end - pageSize)
  const fragment = document.createDocumentFragment()
  if (historyStart) {
    const button = document.createElement('button')
    button.className = 'olderTurns'
    button.textContent = 'Показать предыдущие сообщения' + ' · ' + historyStart
    button.onclick = () => {
      const anchor = button.nextElementSibling
      const before = anchor.getBoundingClientRect().top
      button.remove()
      olderPage()
      messages.scrollTop += anchor.getBoundingClientRect().top - before
    }
    fragment.append(button)
  }
  for (let i = historyStart; i < end; i++) {
    const t = chat.turns[i]
    const groups = []
    const node = document.createElement('article')
    const interrupted = !busy && t.turn_id && t.mode === 'agent' && !t.outcome && i === chat.turns.length - 1
    const resume = t.mode === 'agent' && i === chat.turns.length - 1 && (interrupted || ['incomplete', 'failed', 'rolled_back'].includes(t.outcome))
    const agentTimeline = editorWorkspace && t.mode === 'agent'
    node.className = agentTimeline ? 'turn agentTurn' : 'turn'
    node.innerHTML = `<div class="user">${userMessage(t)}</div>
      <div class="byline line">${agentTimeline ? (earEnabled ? earPortrait : '') + '<span class="turnAuthor">EarCode</span><span class="turnState" role="status"></span>' : (earEnabled ? (t.mode === 'agent' ? earPortrait : '') : '<span class="mark"></span>') + 'EarCode'}<button data-do="responseInfo" data-value="${i}" title="Сведения о модели"${agentTimeline ? ' aria-label="Сведения о модели"' : ''}><span class="truncate">${esc(modelName(t.reported_model || t.model))}</span>${icon('ChevronDown', 12)}</button></div>
      <div class="compactInfo">${compactInfo(t)}</div><div class="steps">${stepHistory(t.steps, groups)}</div>${editLink(t)}${proof(t)}
      <div class="prose"></div><div class="progress"></div>
      ${!busy && t.disconnected ? `<div class="notice taskNotice" tabindex="-1">Задача может ещё выполняться. Переподключение не отправит запрос заново.${btn('reconnectRun', 'RotateCcw', 'Переподключиться к задаче', i, 'Переподключиться')}</div>` : t.error || interrupted ? `<div class="notice taskNotice" tabindex="-1">${interrupted && !t.error ? 'Задача прервана. Проверьте состояние файлов перед продолжением.' : esc(message(t.error))}${resume ? btn('resume', 'RotateCcw', 'Подготовить продолжение', i, 'Подготовить продолжение') + '<small class="continuationHint">Черновик откроется в поле ввода. Задача не запустится сама.</small>' : btn('retry', 'RotateCcw', 'Вернуть запрос в поле ввода', i, 'Повторить')}</div>` : ''}
      ${t.elapsed ? `<div class="turnActions line">${t.answer ? btn('copy', 'Copy', 'Скопировать ответ', i) : ''}${t.error ? '' : btn('retry', 'RotateCcw', 'Вернуть запрос в поле ввода', i)}<small>${(t.elapsed / 1000).toFixed(1)} с</small></div>` : ''}`
    prose(
      node.querySelector('.prose'),
      t.steps.some((s) => s.state === 'declined') ? message(t.answer) : t.answer,
    )
    if (agentTimeline) paintTurnPhase(node, t)
    node.querySelectorAll('.analysisGroup').forEach((el, n) => bindAnalysis(el, groups[n]))
    fragment.append(node)
  }
  messages.prepend(fragment)
}
function renderMessages(keepPosition = false) {
  meter()
  const top = messages.scrollTop
  const previous = historyStart
  $('#conversation').classList.toggle('empty', !chat?.turns.length)
  messages.replaceChildren()
  updateReviewEntry()
  historyStart = chat?.turns.length || 0
  if (historyStart) {
    olderPage()
    while (keepPosition && historyStart > previous) {
      messages.querySelector('.olderTurns')?.remove()
      olderPage()
    }
  }
  fit()
  if (keepPosition) messages.scrollTop = top
  else scrollEnd()
  updateJump()
}
function updateJump() {
  const atEnd = isAtEnd()
  if (liveView) liveView.reading = !atEnd
  $('#jumpLatest').hidden = !messages.childElementCount || atEnd
}
messages.addEventListener('scroll', updateJump, { passive: true })
$('#jumpLatest').onclick = scrollEnd
const last = (sel) => messages.lastElementChild.querySelector(sel)
// Join the lifecycle events in the projection only. Keep each raw event
// in the turn so retries, accounting and history still have the full log.
function timeline(steps) {
  const rows = []
  const jobs = new Map()
  const stop = () => {
    for (const index of jobs.values()) rows[index] = { ...rows[index], stopped: true }
    jobs.clear()
  }
  for (const step of steps) {
    if (step.kind === 'instruction') stop()
    if (step.kind === 'await_delegate' && jobs.has(step.job_id)) {
      const index = jobs.get(step.job_id)
      rows[index] = { ...step, task: rows[index].task }
      jobs.delete(step.job_id)
      continue
    }
    if (step.background) jobs.set(step.id, rows.length)
    rows.push(step)
  }
  stop()
  return rows
}
function observation(s) {
  return s.state === 'ok' && !s.blocked && ['read','search','list','consult','git','doctor'].includes(s.kind)
}
const observationsByGroup = new WeakMap()
function analysisGroupLabel(rows) {
  if (!editorWorkspace) return 'Анализ'
  return rows.length === 1 && rows[0].kind === 'read' ? 'Прочитан файл' : 'Изучение проекта'
}
function analysisGroup(group) {
  return `<details class="analysisGroup" data-count="${group.length}"><summary>${icon('ListTree',15)}<span class="observationLabel">${analysisGroupLabel(group)}</span><small>${group.length}</small><span class="truncate" title="${esc(group.at(-1).title || '')}">${esc(group.at(-1).title || '')}</span>${icon('ChevronDown',14)}</summary><div class="observations scroll"></div></details>`
}
function bindAnalysis(el, rows) {
  observationsByGroup.set(el, rows)
  el.ontoggle = () => {
    if (!el.open) return
    const body = el.lastElementChild
    const unseen = rows.slice(body.childElementCount)
    if (unseen.length) body.insertAdjacentHTML('beforeend', unseen.map(stepCard).join(''))
  }
}
function appendObservation(parent, step) {
  const group = parent.lastElementChild
  if (!group?.classList.contains('analysisGroup')) {
    parent.insertAdjacentHTML('beforeend',analysisGroup([step]))
    bindAnalysis(parent.lastElementChild, [step])
    return
  }
  const rows = observationsByGroup.get(group)
  rows.push(step)
  if (group.open) group.ontoggle()
  group.dataset.count = rows.length
  group.querySelector('small').textContent = rows.length
  group.querySelector('.observationLabel').textContent = analysisGroupLabel(rows)
  const title = group.querySelector('.truncate')
  title.textContent = title.title = step.title || ''
}
function stepHistory(events, groups) {
  const parts = [], group = []
  const flush = () => {
    if (!group.length) return
    groups.push(group.splice(0))
    parts.push(analysisGroup(groups.at(-1)))
  }
  for (const s of timeline(events)) {
    if (s.kind === 'plan' && s.items) continue
    if (observation(s)) group.push(s)
    else {
      flush()
      parts.push(stepCard(s))
    }
  }
  flush()
  return parts.join('')
}
function editsOf(turn) {
  return turn.steps.filter(s => s.diff && s.state === 'ok' && !s.blocked && ['write','edit'].includes(s.kind))
}
function editLink(turn) {
  const edits = editsOf(turn)
  if (!edits.length) return ''
  const count = new Set(edits.map(s => s.title)).size
  const label = turn.autonomous && !turn.outcome ? 'В рабочей копии' : 'Изменения'
  return `<button class="editLink" data-do="seeEdits" data-value="${chat.turns.indexOf(turn)}">${icon('FilePenLine',14)}${label} · ${count} ${icon('ChevronDown',13)}</button>`
}
function taskStatus(turn, pass) {
  const row = $('#taskStatus')
  const pending = $('#pendingInstruction')
  pending.hidden = !activeTurn?.session.pending.size
  pending.textContent = pending.hidden ? '' : 'Принято · на следующем шаге · ' + [...activeTurn.session.pending.values()].at(-1)
  const current = turn || chat?.turns.at(-1)
  const steps = current?.steps || []
  const recent = steps.slice(steps.findLastIndex(s => s.kind === 'instruction') + 1)
  const plan = recent.findLast(s => s.items && s.kind === 'plan' && s.state === 'ok')
  row.hidden = current?.mode !== 'agent' || (!turn && !plan)
  if (row.hidden) { row.open = false; return }
  if (pass) current.pass = pass
  const working = new Set()
  for (const s of recent) {
    if (s.background) working.add(s.id)
    if (s.job_id) working.delete(s.job_id)
  }
  $('#teamCount').textContent = String(team + 1 + (turn ? working.size : 0))
  const counter = [
    turn && working.size && `Помощники · ${working.size}`,
    plan && `${plan.done}/${plan.items.length}`,
    turn?.pass && `Шаг ${turn.pass}`,
  ].filter(Boolean).join(' · ')
  const latest = recent.findLast(s => !['plan','progress','peer'].includes(s.kind))
  const title = !turn ? 'План работы' : plan?.items[plan.done] || latest?.title || 'План и действия'
  row.firstElementChild.innerHTML = `${icon(working.size && turn ? 'UsersRound' : 'ListChecks',15)}<span class="truncate" title="${esc(title)}">${esc(title)}</span><small>${counter}</small>${icon('ChevronDown',14)}`
  row.classList.toggle('hasPlan', !!plan)
  row.style.setProperty('--done', plan?.items.length ? (100 * plan.done / plan.items.length) + '%' : '0%')
  const items = plan?.items.map((item,i) => `<div class="planItem ${i < plan.done ? 'done' : i === plan.done ? 'next' : ''}">${i < plan.done ? icon('Check',14) : i+1}<span>${esc(item)}</span></div>`).join('')
  const body = row.lastElementChild
  const observations = recent.filter(observation)
  const files = new Set(observations.filter(s => s.kind === 'read').map(s => s.title))
  const runs = recent.filter(s => s.kind === 'run' && s.evidence)
  const facts = [
    observations.length && 'Анализ · ' + observations.length,
    files.size && 'Файлов прочитано · ' + files.size,
    runs.length && 'Команд выполнено · ' + runs.length,
  ].filter(Boolean).join('  /  ')
  body.classList.toggle('step', !!plan)
  body.innerHTML = `<div class="goal">${esc(current.prompt)}</div>
    ${items || ''}
    ${facts ? `<div class="activityFacts">${esc(facts)}</div>` : !items ? '<small>Пока нет шагов плана</small>' : ''}
    ${latest ? `<div class="lastAction">${latest.state === 'ok' ? icon('Check',14) : icon('CircleDot',14)}${esc(latest.title || latest.kind)}</div>` : ''}
    ${editLink(current)}${proof(current)}`
}
function showAnalysis(text) {
  if (last('.progress .waiting')) last('.progress').replaceChildren()
  if (editorWorkspace && liveView && !liveView.responding) {
    liveView.responding = true
    updateReviewEntry()
  }
  let box = last('.thinking')
  if (!box) {
    last('.progress').insertAdjacentHTML('beforebegin', `<details class="thinking"><summary>${icon('LoaderCircle',14)}Размышления модели ${icon('ChevronDown',14)}</summary><pre class="scroll" tabindex="0"></pre></details>`)
    box = last('.thinking')
    box.open = !!liveView?.expanded
  }
  box.ontoggle = () => {
    if (box.open) box.lastElementChild.textContent = text
  }
  if (!box.open) return
  const pre = box.lastElementChild
  const follow = pre.scrollHeight - pre.scrollTop - pre.clientHeight < 24
  pre.textContent = text
  if (follow) pre.scrollTop = pre.scrollHeight
}
function waiting(text, provider = false, activity = provider ? 'model' : '') {
  waitingSince = Date.now()
  if (editorWorkspace && liveView) liveView.responding = false
  last('.progress').innerHTML =
    `<div class="line waiting"${editorWorkspace && activity ? ` data-activity="${activity}"` : ''}>${icon('LoaderCircle', 15, 'spin')}<span${provider ? ' data-phase' : ''}>${esc(text)}</span> <small id="waitTime"></small></div>`
  updateReviewEntry()
}
setInterval(() => {
  const sec = Math.floor((Date.now() - waitingSince) / 1000)
  const clock = $('#waitTime')
  if (clock && sec > 0) clock.textContent = sec + ' с'
  const modelStatus = $('#status .statusLabel')
  if (driverBusy && modelStatus) modelStatus.textContent = `Загрузка · ${sec} с`
}, 1000)
function isSteerDraft(run, { text, version }) {
  return chat?.id === run.chat && chat.turns.at(-1)?.turn_id === run.turn.turn_id &&
    draftVersion === version && input.value.trim() === text && !attachments.length
}
function clearSteerDraft(run, receipt) {
  const { text, version } = receipt
  if (chat?.id === run.chat) {
    if (isSteerDraft(run, receipt)) setPrompt('')
    return
  }
  const draft = pendingPrompts.get(run.chat)
  if (draft?.version === version && draft.text.trim() === text && !draft.files.length)
    pendingPrompts.delete(run.chat)
}
async function steer() {
  const text = input.value.trim()
  const run = activeTurn
  if (!text || run?.session.sending) return
  if (!run?.accepting) return toast('Сейчас нельзя уточнить задачу. Текст сохранён в поле ввода.')
  if (attachments.length) return toast('Уточнение принимает только текст. Уберите вложения.')
  const session = run.session
  const receipt = session.retry?.version === draftVersion && session.retry.text === text
    ? session.retry
    : { id: crypto.randomUUID(), text, version: draftVersion }
  session.sending = true
  session.retry = receipt
  fit()
  try {
    await api('steer', { id: run.chat, turn_id: run.turn.turn_id, message_id: receipt.id, text })
    if (session.retry === receipt) {
      session.retry = null
      session.pending.set(receipt.id, text)
    }
    clearSteerDraft(run, receipt)
    if (activeTurn?.session === session) taskStatus(activeTurn.turn)
  } catch (e) {
    if (activeTurn?.session === session && session.retry === receipt && isSteerDraft(run, receipt)) throw e
  } finally {
    session.sending = false
    fit()
  }
}
async function send(confirmed = '', remember = false) {
  if (disconnectedTask()) return toast('Сначала переподключитесь к задаче')
  if (busy) {
    await api('stop')
    return
  }
  idle()
  const prompt = input.value.trim()
  if (!prompt) {
    input.focus()
    toast('Сначала опишите задачу')
    return
  }
  if (attachments.some((path) => dirtyFiles.has(path))) {
    toast('Во вложениях есть несохранённый файл. Сохраните его или вставьте выделенный код.')
    return
  }
  // A slow model start must never send a draft the user changed in the meantime.
  const requestChat = chat,
    requestFiles = attachments.slice(),
    root = state.root
  const changed = () =>
    chat !== requestChat ||
    input.value.trim() !== prompt ||
    state.root !== root ||
    requestFiles.length !== attachments.length ||
    requestFiles.some((p, i) => p !== attachments[i] || dirtyFiles.has(p))
  if (!remote && !state.has_key && state.providers?.some((p) => p.endpoint === state.settings.endpoint && p.remember && !p.has_key)) {
    settings()
    $('#unlockProvider')?.focus()
    return
  }
  if (!connection.online && !(await check()) && !connection.manual) {
    if (changed()) return
    if (remote) {
      toast('Запустите модель на основном компьютере')
      return
    }
    if (isQwen())
      return driver('up', () =>
        changed() ? toast('Запрос изменился. Проверьте его перед отправкой.') : send(),
      )
    settings()
    $('#testResult').textContent = 'Сервер не отвечает. Запустите его или проверьте адрес.'
    return
  }
  idle()
  if (changed()) return
  const target = state.settings.endpoint
  if (cloud(state.settings) && confirmed !== target && state.cloudConfirmed !== target) {
    confirmAction(
      'Отправить в облако?',
      provider(state.settings) +
        ' · ' +
        target +
        ' · ' +
        state.settings.model +
        '\n' +
        'Провайдер получит текущий запрос, контекст чата, вложения и результаты инструментов. Возможна плата за использование.' +
        (state.settings.mode === 'agent' ? `\n\nВызовы помощников и повторы оплачиваются по тарифу провайдера.` : ''),
      'Отправить',
      () => {
        const remember = $('#rememberCloud')?.checked
        changed() ? toast('Запрос изменился. Проверьте его перед отправкой.') : send(target, remember)
      },
    )
    document
      .querySelector('#modal form')
      ?.insertAdjacentHTML(
        'beforeend',
        '<label class="optionRow"><span>Больше не спрашивать для этого провайдера</span><input type="checkbox" id="rememberCloud" role="switch"></label>',
      )
    return
  }
  const allowUntested = autonomous && !remote && $('#withoutTests').checked
  $('#withoutTests').checked = false
  const afterTurn = $('#startAfter').hidden ? undefined : $('#startAfter').value || undefined
  if (desktopNext && afterTurn) return toast('Для управления окном выберите запуск сразу')
  if (desktopNext && (!desktopEligible() || desktopNext.scope !== desktopScope() || Date.now() >= desktopNext.expiry)) {
    desktopNext = null
    tags()
    return toast('Выберите окно ещё раз')
  }
  const desktop = desktopNext?.id
  desktopNext = null
  return runView({prompt, confirmed, remember, target, sharing: shareNext, allowUntested, afterTurn, desktop})
}
async function runView({prompt, confirmed, remember, target, source, sharing, allowUntested, afterTurn, desktop}) {
  ++chatRequest
  const view = liveView = {
    background: !!source || (!remote && !state.private && state.settings.mode === 'agent'),
    id: source ? chat.id : '', turn: source?.turn_id, sharing,
    watchPending: !!source,
    queued: !!(source?.waiting || afterTurn),
  }
  if (!source) pendingPrompts.delete(chat?.id || '')
  showChat()
  taskStatus()
  busy = 'send'
  renderControls()
  closeMenu()
  const t = {
    prompt,
    files: source?.files || attachments,
    autonomous: source?.autonomous ?? autonomous,
    model: source?.model ?? state.settings.model,
    mode: source?.mode ?? state.settings.mode,
    turn_id: source?.turn_id,
    waiting: view.queued,
    steps: [],
    answer: '',
  }
  view.task = t
  if (!chat) chat = { id: '', title: 'Новый чат', turns: [] }
  chat.turns.push(t)
  if (!source) {
    attachments = []
    tags()
    setPrompt('')
  }
  renderMessages()
  waiting(source ? 'Открываю ход прежней задачи…' : 'Отправляю запрос…')
  let finished = false,
    partial = '',
    nextPaint = 0
  const snapshotCurrent = (snap) => {
    const lastTurn = snap?.turns?.[snap.turns.length - 1]
    return (
      snap?.turns?.length === chat?.turns.length &&
      (view.turn ? lastTurn?.turn_id === view.turn : lastTurn?.prompt === prompt) &&
      !!(lastTurn?.outcome || lastTurn?.error || lastTurn?.elapsed)
    )
  }
  try {
    const res = source ? await api('watch', {id: view.id, turn_id: view.turn}, true) : await api(
      'send',
      {
        desktop,
        background: view.background,
        sharing: view.background && sharing,
        after_turn: view.background ? afterTurn : undefined,
        allow_untested: allowUntested || undefined,
        id: chat.id,
        prompt,
        files: t.files,
        mode: t.mode,
        team: t.mode === 'chat' || remote || cloud(state.settings) ? 0 : team,
        autonomous: autonomous && !remote && t.mode === 'agent',
        confirm_endpoint: confirmed,
        remember_endpoint: remember || undefined,
        ...web.consume(t.mode),
      },
      true,
    )
    const reader = res.body.getReader(),
      decoder = new TextDecoder(),
      lastSeq = { v: 0 }
    view.reader = reader
    if (liveView !== view) return reader.cancel()
    while (true) {
      const { done, value } = await reader.read()
      if (liveView !== view) return
      if (done) break
      partial += decoder.decode(value, { stream: true })
      const lines = partial.split('\n')
      partial = lines.pop()
      for (const line of lines) {
        if (liveView !== view) return
        if (!line.trim()) continue
        const e = JSON.parse(line)
        // Do not force a layout per network token. The frame callback
        // checks the current view and respects scrolling during streaming.
        if (typeof e.seq === 'number') {
          // Gaps mean dropped telemetry; the end event resyncs chat.
          lastSeq.v = Math.max(lastSeq.v, e.seq)
        }
        switch (e.event) {
          case 'begin':
            if (remember && confirmed === target) state.cloudConfirmed = target
            $('#startAfter').value = ''
            view.turn = t.turn_id = e.turn_id
            view.id = chat.id = e.id
            view.watchPending = false
            if (t.mode === 'agent') {
              waiting(view.queued ? 'Жду результат предыдущей задачи…' : 'Жду следующего шага…')
            } else updateReviewEntry()
            if (view.stopRequested) safe(() => api('stop'))()
            renderControls()
            if (view.background) safe(refreshJobs)()
            chat.title = e.title
            state.chats = [
              { id: e.id, title: e.title, updated: Date.now() },
              ...state.chats.filter((c) => c.id !== e.id),
            ]
            renderChats()
            break
          case 'accepting': {
            const session = steerSessions.get(view.turn) || { pending: new Map() }
            steerSessions.set(view.turn, session)
            activeTurn = { turn: t, chat: chat.id, accepting: true, session }
            fit()
            break
          }
          case 'usage':
            if (e.context_window) {
              t.context_window = e.context_window
              if (e.manual_compaction && e.saved_tokens === (t.saved_tokens || 0))
                toast('Нет старых сообщений для сжатия')
              if (t.saved_tokens !== e.saved_tokens) {
                t.saved_tokens = e.saved_tokens
                t.compactions = e.compactions
                last('.compactInfo').innerHTML = compactInfo(t)
              }
            }
            t.usage = e.usage
            if (e.calls) {
              t.calls = e.calls
              t.totals = e.totals
            }
            meter()
            break
          case 'retry':
            t.answer = ''
            last('.prose').replaceChildren()
            waiting({
              connect: `Повтор подключения · ${e.attempt}/${e.budget} · ${e.delay} с`,
              http: `Сервер модели: HTTP ${e.status} · повтор ${e.attempt}/${e.budget} · ${e.delay} с`,
              'inspect-more': 'Сверяю задачу с результатами анализа…',
              context: 'Окно переполнено. Сокращаю историю…',
              stream: 'Связь прервалась. Повторяю запрос…',
              delegate: 'Собираю результаты помощников…',
              repeat: 'Пробую другой подход…',
              plan: 'Продолжаю по плану…',
              length: 'Запрашиваю короткую правку…',
              inspect: 'Проверяю файлы…',
            }[e.reason] || 'Уточняю формат действия…')
            break
          case 'timing':
            if (e.phase === 'provider_first_bytes' && last('.progress .waiting')) {
              const label = last('.progress .waiting span[data-phase]')
              if (label) {
                label.textContent = 'Модель отвечает…'
                if (editorWorkspace) {
                  label.parentElement.dataset.activity = 'response'
                  updateReviewEntry()
                }
              }
            }
            break
          case 'analysis':
            showAnalysis(e.text)
            break
          case 'thinking':
            view.queued = t.waiting = false
            if (e.pass) taskStatus(t, e.pass)
            const thinking = last('.thinking')
            if (thinking) {
              view.expanded = thinking.open
              thinking.remove()
            }
            waiting('Ожидаю ответа модели…', true)
            break
          case 'text': {
            const startedReply = editorWorkspace && !view.responding
            if (startedReply) view.responding = true
            if (last('.progress').hasChildNodes() || startedReply) {
              last('.progress').replaceChildren()
              updateReviewEntry()
            }
            t.answer += e.delta
            if (performance.now() > nextPaint) {
              prose(last('.prose'), t.answer)
              nextPaint = performance.now() + Math.min(320, 65 + t.answer.length / 120)
            }
            break
          }
          case 'show_file':
            if (!remote) {
              const isCurrent = () => liveView === view
              try {
                const opened = await openFile(e.path, false, -1, isCurrent)
                if (opened && isCurrent()) editor?.navigation.go(e.line)
              } catch (err) {
                if (isCurrent()) toast(err.message)
              }
            }
            break
          case 'review':
            if (e.step.kind === 'browser') web.review(e.ticket)
            if (side.classList.contains('code-only')) showChat()
            last('.prose').innerHTML = ''
            last('.progress').innerHTML = reviewCard(e.step, remote)
            if (editorWorkspace) last('.progress').firstElementChild.dataset.kind = e.step.kind
            updateReviewEntry()
            scrollEnd()
            break
          case 'checking':
            waiting('Проверяю правку в лаборатории…', false, 'checking')
            break
          case 'executing':
            web.clearReview()
            waiting(
              e.step.kind === 'browser'
                ? 'Работаю со страницей…'
                : e.step.kind === 'computer' ? 'Работаю с окном…'
                : e.step.kind === 'run'
                  ? 'Выполняю команду…'
                  : 'Сохраняю файл…',
              false,
              ['browser', 'run', 'edit'].includes(e.step.kind) ? e.step.kind : 'tool',
            )
            break
          case 'step':
            if (e.step.kind === 'dependency' && e.step.state === 'ok') view.queued = t.waiting = false
            if (editorWorkspace) view.responding = false
            if (!remote && e.step.kind === 'suggest_preference' && e.step.state === 'ok' &&
                ['light', 'dark'].includes(e.step.theme_applied)) {
              state.settings.theme = e.step.theme_applied
              applyTheme()
            }
            if (e.step.kind === 'browser') {
              web.clearReview()
              web.refresh()
            }
            t.steps.push(e.step)
            if (e.step.message_id && activeTurn) {
              const session = activeTurn.session
              session.pending.delete(e.step.message_id)
              if (session.retry?.id === e.step.message_id) {
                clearSteerDraft(activeTurn, session.retry)
                session.retry = null
              }
            }
            taskStatus(t)
            t.answer = ''
            last('.prose').innerHTML = ''
            last('.progress').innerHTML = ''
            updateReviewEntry()
            const steps = last('.steps')
            if (e.step.kind === 'plan' && e.step.items) break
            if (observation(e.step)) appendObservation(steps, e.step)
            else if (e.step.kind === 'await_delegate' && e.step.job_id) {
              const node = steps.querySelector(`[data-helper="${CSS.escape(e.step.job_id)}"]`)
              const start = t.steps.find((s) => s.id === e.step.job_id)
              const card = stepCard({ ...e.step, task: start?.task })
              if (node) {
                node.insertAdjacentHTML('afterend', card)
                node.nextElementSibling.open = node.open
                node.remove()
              } else steps.insertAdjacentHTML('beforeend', card)
            } else if (e.step.kind === 'instruction') {
              for (const node of steps.querySelectorAll('[data-helper]')) {
                if (!node.querySelector('.spin')) continue
                const start = t.steps.find((s) => s.id === node.dataset.helper)
                if (start) node.outerHTML = stepCard({ ...start, stopped: true })
              }
              steps.insertAdjacentHTML('beforeend', stepCard(e.step))
            } else steps.insertAdjacentHTML('beforeend', stepCard(e.step))
            if (e.step.diff || e.step.kind === 'run') safe(updateChanged)()
            break
          case 'error':
            throw Error(e.message)
          case 'end':
            chat = e.chat
            finished = true
            break
        }
        if (!view.frame && !view.reading) {
          view.frame = requestAnimationFrame(() => {
            view.frame = 0
            if (liveView === view && !view.reading) scrollEnd()
          })
        }
      }
    }
    if (!finished && chat?.id) {
      try {
        const snap = await api('chat', { id: chat.id })
        if (liveView === view && snapshotCurrent(snap)) {
          chat = snap
          finished = true
        }
      } catch {}
    }
    if (!finished) throw Error('Соединение прервано')
  } catch (e) {
    if (liveView !== view) return
    let resynced = false
    if (chat?.id) {
      try {
        const snap = await api('chat', { id: chat.id })
        if (liveView === view && snapshotCurrent(snap)) {
          chat = snap
          resynced = true
        }
      } catch {}
    }
    if (!resynced) {
      if (view.background && view.id && view.turn) t.disconnected = true
      else {
        t.error = e.message
        if (desktop && !view.turn && !input.value && !attachments.length) {
          attachments = t.files.slice()
          tags()
          setPrompt(prompt)
        }
      }
    } else finished = true
  } finally {
    if (liveView === view) {
      if (finished && view.turn) steerSessions.delete(view.turn)
      liveView = null
      $('#taskStatus').open = false
      web.clearReview()
      activeTurn = null
      const preserve = !isAtEnd()
      busy = false
      renderControls()
      renderMessages(preserve)
      renderChats()
      safe(check)()
      if (view.background) safe(refreshJobs)()
      if (!drawer.hidden && !currentFile) changes()
    }
  }
}
function nextChatMenu(anchor, id) {
  const c = state.chats.find((c) => c.id === id)
  if (!c || remote) return openSearch()
  menu(
    anchor,
    item('rename', 'Переименовать', 'Pencil', id) + item('delete', 'Удалить чат', 'Trash2', id),
    'chatAction:' + id,
    'narrow',
  )
}
async function chatAction(op, id) {
  idle()
  const c = state.chats.find((c) => c.id === id)
  if (op === 'rename') {
    dialog(
      'Название чата',
      `<input id="name" value="${esc(c.title)}" maxlength="90" required aria-label="Название чата">${bottom('Сохранить')}`,
      async () => {
        const updated = await api('rename', { id, title: $('#name').value })
        c.title = updated.title
        if (chat?.id === id) chat = updated
        renderChats()
        modal.close()
      },
    )
    $('#name').select()
  } else
    confirmAction(
      'Удалить чат?',
      `История «${c.title}» и возможность отменить правки будут удалены. Файлы проекта останутся на месте.`,
      'Удалить',
      async () => {
        await api('delete', { id })
        state.chats = state.chats.filter((x) => x.id !== id)
        if (chat?.id === id) newChat()
        else renderChats()
        pendingPrompts.delete(id)
        reportNativeDrafts()
      },
      true,
    )
}

async function copy(text) {
  try {
    await navigator.clipboard.writeText(text)
  } catch {
    const area = document.createElement('textarea')
    document.body.append(area)
    area.value = text
    area.select()
    const ok = document.execCommand('copy')
    area.remove()
    if (!ok) throw Error('Скопируйте текст вручную')
  }
  toast('Скопировано')
}
async function act(el) {
  const op = el.dataset.do,
    v = el.dataset.value ?? ''
  const invokingMenuAnchor = popup.contains(el) ? menuAnchor : null
  if (['chat', 'add', 'file', 'close', 'up', 'settings'].includes(op)) modal.close()
  if (popup.contains(el)) closeMenu(!!editorMenuAnchor())
  switch (op) {
    case 'detachDesktop':
      desktopNext = null
      tags()
      input.focus()
      return
    case 'desktop': return desktopChooser()
    case 'doctor':
      if (!remote) return doctor({ state, api, dialog, modal, online: connection.online, check })
      return
    case 'autonomy': {
      if (remote || state.settings.mode !== 'agent') return
      if (autonomous) {
        autonomous = false
        renderControls()
        if (busy) await api('stop')
        return
      }
      idle()
      return confirmAction(
        'Включить автономный режим?',
        nameOf(state.root) +
          ' · ' +
          (cloud(state.settings) ? 'Облачный агент работает без независимого рецензента. ' : '') +
          'Агент сможет изменять файлы проекта и выполнять разрешённые команды в изолированной среде без отдельных запросов. Проверки проекта сохраняются. Если вы подключите веб, автоматические действия доступны на открытой локальной странице. Только для доверенных проектов. С облачной моделью запросы, контекст и результаты инструментов отправляются провайдеру — как при обычном облачном чате. До смены проекта, модели или перезапуска.',
        'Включить',
        () => {
          autonomous = true
          renderControls()
          input.focus()
        },
      )
    }
    case 'private': {
      if (remote) return
      idle()
      if (hasPromptDrafts())
        throw Error('Сначала отправьте или очистите черновики сообщений.')
      const current = !!state.private
      return confirmAction(
        current ? 'Завершить временный сеанс?' : 'Временный чат',
        current
          ? 'Временные чаты и история их откатов будут удалены. Изменения файлов останутся.'
          : 'История и откаты хранятся в памяти до выхода. Прошлые чаты не используются. Файлы проекта и передача данных провайдеру работают как обычно.',
        current ? 'Завершить' : 'Начать',
        async () => {
          const result = await api('private', { enable: !current })
          autonomous = false
          state.private = result.active
          state.chats = result.chats
          chat = null
          renderControls()
          newChat()
          showChat()
        },
        current,
      )
    }
    case 'editorViews':
      if (!editorPreview()) return
      return menu(el,
        item('editorSurface', 'Код', 'CodeXml', 'code', '⌘1', side.dataset.surface === 'code') +
        item('editorSurface', 'Холст', 'Columns2', 'canvas', '⌘2', side.dataset.surface === 'canvas') +
        item('editorSurface', 'Веб', 'Globe', 'web', '⌘3', side.dataset.surface === 'web'),
        'editorViews', 'narrow')
    case 'editorSurface':
      if (editorPreview()) web.mode(v)
      return
    case 'editorCommands':
      return openEditorCommands(el)
    case 'editorFileMore':
      if (!editorPreview() || !currentFile) return
      return menu(el,
        item('findCode', 'Найти в файле', 'Search', '', '⌘F') +
        item('symbols', 'Структура файла', 'ListTree', '', '⌘⇧O') +
        item('map', 'Миникарта', 'MapIcon', '', '', !side.classList.contains('no-map')) +
        item('wrap', 'Перенос строк', 'WrapText', '', '', wrap),
        'editorFileMore', 'narrow')
    case 'editorChatMore':
      if (!editorWorkspace) return
      return menu(el,
        item('new', 'Новый чат', 'SquarePen', '', '⌘N') +
        item('history', 'История чатов', 'History') +
        (compact() ? '' : item('zoom', $('#zoom').title, 'Maximize2')) +
        ($('#autonomy').hidden ? '' : item('autonomy', $('#autonomy').title, 'Zap', '', '', autonomous)) +
        item('private', $('#temporary').title, 'LockKeyhole', '', '', !!state.private),
        'editorChatMore', 'narrow')
    case 'editorLab': {
      const id = currentFileReview()?.querySelector('.labCompare')?.dataset.value
      if (id) return showLab(id)
      return
    }
    case 'workspaceTools':
      if (remote) return
      return menu(
        el,
        item('lab', 'Лаборатория', 'FlaskConical', '', '⌘4', false, 'labButton') +
          item('terminal', $('#terminal').hidden ? 'Терминал' : 'Скрыть терминал', 'SquareTerminal', '', '⌘J', false, 'termButton') +
          '<hr>' + item('doctor', 'Диагностика', 'ListChecks'),
        'workspaceTools',
      )
    case 'lab':
      return showLab(v)
    case 'guide':
      if (!remote) guide({ dialog, state })
      return
    case 'linkTasks':
      idle()
      if (desktopNext) return toast('Сначала отключите окно')
      shareNext = !shareNext
      renderControls()
      toast(shareNext ? 'Новые задачи смогут обмениваться заметками до закрытия сеанса' : 'Обмен для новых задач выключен')
      return
    case 'reviewers':
    case 'recall':
    case 'integrations':
      if (modal.open) modal.close()
      return settings({ reviewers: 2, recall: 3, integrations: 5 }[op])
    case 'devices':
      return devices({ api, dialog, state, safe })
    case 'logout':
      return confirmAction(
        'Завершить сеанс?',
        'Для повторного подключения потребуется новый код.',
        'Выйти',
        async () => {
          await api('logout')
          locked()
        },
      )
    case 'close':
      return
    case 'back':
      return visit(-1)
    case 'forward':
      return visit(1)
    case 'foldAll':
      folders.clear()
      renderFiles()
      return
    case 'symbols':
      if (editor) return openSearch(false, true)
      return
    case 'map':
      el.setAttribute('aria-pressed', String(!side.classList.toggle('no-map')))
      return
    case 'outline':
      el.setAttribute('aria-expanded', String(!$('#outline').classList.toggle('folded')))
      return
    case 'jump':
      modal.close()
      mobilePane(true)
      web.revealCode()
      editor?.navigation.go(+v)
      return
    case 'line': {
      if (!editor) return
      const total = editor.navigation.lines()
      return dialog(
        'Перейти к строке',
        `<input id="lineNo" type="number" autofocus min="1" max="${total}" required aria-label="Перейти к строке" placeholder="1 – ${total}">${bottom('Перейти')}`,
        () => {
          const number = +$('#lineNo').value
          modal.close()
          mobilePane(true)
          web.revealCode()
          editor?.navigation.go(number)
        },
      )
    }
    case 'sidebar':
      side.classList.toggle('collapsed')
      fit()
      return
    case 'zoom':
      setZoom(!side.classList.contains('chat-only'))
      return
    case 'panel':
      return panel()
    case 'focus':
      showChat()
      input.focus()
      return
    case 'history': {
      const previewHistory = editorPreview() || invokingMenuAnchor?.id === 'editorChatMore'
      return menu(
        invokingMenuAnchor || el,
        state.chats
          .map((c) => item('chat', c.title, 'MessageSquare', c.id, '', chat?.id === c.id))
          .join('') || '<div class="empty-note"' + (previewHistory ? ' tabindex="-1"' : '') + '>Пока нет сохранённых чатов</div>',
        previewHistory ? 'editorHistory' : 'history',
      )
    }
    case 'findCode':
      return editor?.search()
    case 'quote':
      return quote()
    case 'wrap':
      manualWrap = true
      wrap = !wrap
      editor.wrap(wrap)
      el.classList.toggle('active', wrap)
      return
    case 'tab':
      if (v !== currentFile?.path) return openFile(v)
      return
    case 'closeTab':
      return closeTab(v)
    case 'new':
      return newChat()
    case 'chat':
      return loadChat(v)
    case 'taskDetail': {
      const detail = messages.lastElementChild?.querySelector('.taskNotice')
      if (!detail) return
      showChat()
      detail.focus({ preventScroll: true })
      detail.scrollIntoView({ block: 'nearest' })
      return
    }
    case 'reconnectRun': {
      const t = chat?.turns.at(-1)
      if (busy || remote || state.private || !t?.disconnected || !t.turn_id || chat.turns.length - 1 !== +v) return
      chat.turns.pop()
      return runView({prompt: t.prompt, source: t})
    }
    case 'chatMenu':
      if (!v && (remote || !chat?.id)) return act($('[data-do=history]'))
      return nextChatMenu(el, v || chat?.id)
    case 'rename':
    case 'delete':
      return chatAction(op, v)
    case 'search':
      return openSearch()
    case 'task':
      return prepareTask(+v)
    case 'attach':
      return openSearch(true)
    case 'project':
      if (remote || state.private) return
      menu(
        el,
        item('pick', 'Открыть папку…', 'FolderOpen') +
          '<hr><div class="menuhead">Недавние проекты</div>' +
          state.recent.map((p) => item('open', nameOf(p), 'Folder', p, projectParent(p), p === state.root)).join(''),
        'project',
      )
      return
    case 'pick':
      return pick()
    case 'open':
      return openFolder(v)
    case 'refresh':
      if (await refresh(drawer.hidden)) toast('Файлы обновлены')
      return
    case 'folder':
      toggleFolder(v)
      return
    case 'file':
      return openFile(v)
    case 'add':
      if (menuBefore === 'mention') removeMention()
      if (compact()) showChat()
      add(v)
      if (narrow()) side.classList.add('collapsed')
      return
    case 'remove': {
      const focusChip = el.closest('#attachments') && document.activeElement === el
      const index = attachments.indexOf(v)
      attachments = attachments.filter((x) => x !== v)
      tags()
      fit()
      if (focusChip) ($$('#attachments .tag')[Math.min(index, attachments.length - 1)] || input).focus()
      return
    }
    case 'edit':
      if (switchingProject) return
      idle()
      return showFile(true)
    case 'restoreFile': {
      idle()
      const change = lastSaves.get(currentFile.path)
      if (!change || change.after !== currentFile.content) return
      return confirmAction('Отменить сохранение?', change.path, 'Отменить сохранение', async () => {
        if (currentFile?.path !== change.path || editor?.edit || lastSaves.get(change.path) !== change) return
        await api('save', { path: change.path, before: change.after, after: change.before })
        lastSaves.delete(change.path)
        if (currentFile?.path === change.path && !editor?.edit) {
          currentFile.content = change.before
          showFile()
        }
      })
    }
    case 'cancelEdit':
      if (saving) return
      if (editor.text() !== currentFile.content)
        return confirmAction(
          'Отменить правки?',
          'Изменения в этом файле не сохранятся.',
          'Отменить правки',
          () => {
            markDirty(currentFile.path, false)
            showFile(false)
          },
          true,
        )
      return showFile(false)
    case 'save':
      return saveFile()
    case 'hideDrawer':
      return returnToTab()
    case 'terminal':
      return showTerminal()
    case 'clearTerm':
      $('#termLog').textContent = ''
      return
    case 'seeEdits':
      return changes(true, Number(v))
    case 'reviewJump':
      return jumpToReview()
    case 'changes':
      if (!$('#reviewNotice').hidden) return jumpToReview()
      return !drawer.hidden && !currentFile ? returnToTab() : changes(true)
    case 'settings':
      return settings()
    case 'theme':
      return saveAppearance(document.documentElement.classList.contains('dark') ? 'light' : 'dark')
    case 'mode':
      return menu(
        el,
        Object.entries(modes)
          .filter(([k]) => !remote || state.edit || k !== 'agent')
          .map(([k, [ic, l, d]]) => item('chooseMode', l, ic, k, d, k === state.settings.mode))
          .join('') +
          (desktopEligible() ? item('desktop', 'Компьютер', 'Monitor') : '') +
          ($('#autonomy').hidden
            ? ''
            : '<hr>' + item('autonomy', $('#autonomy').title, 'Zap', '', '', autonomous)),
        'mode',
      )
    case 'steer':
      return steer()
    case 'chooseMode':
      await saveSettings({ mode: v })
      input.focus()
      return
    case 'model': {
      menu(
        el,
        `<div class="menuhead">${cloud(state.settings) ? esc(state.settings.endpoint.replace(/^https?:\/\//, '')) : 'Локальные модели'}</div><input id="modelSearch" type="search" placeholder="Поиск модели" autocomplete="off" aria-label="Поиск модели">` +
          [...new Set([state.settings.model, ...connection.models])]
            .map((m) => item('chooseModel', modelName(m), 'Cpu', m, '', m === state.settings.model))
            .join('') +
          '<hr>' +
          item('settings', 'Настроить подключение', 'SlidersHorizontal'),
        'model',
      )
      if (popup.hidden) return
      const search = $('#modelSearch')
      if (search) {
        search.focus({ preventScroll: true })
        search.oninput = () => {
          const q = search.value.trim().toLowerCase()
          popup.querySelectorAll('[data-do="chooseModel"]').forEach((b) => {
            b.hidden = !!q && !(b.dataset.value + ' ' + b.textContent).toLowerCase().includes(q)
          })
        }
        search.onkeydown = (e) => {
          if (e.key !== 'Enter') return
          e.preventDefault()
          popup.querySelector('[data-do="chooseModel"]:not([hidden])')?.click()
        }
      }
      return
    }
    case 'chooseModel':
      await saveSettings({ model: v, context_auto: true })
      return check()
    case 'responseInfo': {
      const turn = chat.turns[v]
      const info = `<div class="metrics modelInfo">
        <b>Модель ответа</b>
        <p>Выбрана в EarCode</p><code>${esc(turn.model)}</code>
        <p>Идентификатор от сервера</p><code>${esc(turn.reported_model || 'Нет данных')}</code>
        <p>Сервер может использовать псевдоним модели. Проверить загруженные веса по этому имени нельзя.</p>
      </div>`
      return menu(el, info, 'responseInfo')
    }
    case 'compactTask': {
      const run = activeTurn
      if (!run?.accepting || remote) return
      closeMenu()
      const ack = await api('compact', {id:run.chat, turn_id:run.turn.turn_id})
      if (ack.queued && activeTurn === run) toast('Сжатие запланировано перед следующим запросом')
      return
    }
    case 'context':
      return menu(el, usageDetails(), 'context')
    case 'status':
      if (remote) {
        toast((await check()) ? 'Модель доступна' : 'Запустите модель на основном компьютере')
        return
      }
      if (driverBusy) return
      if (!connection.online && isQwen()) return driver('up')
      return menu(
        el,
        `<div class="menuhead">${esc(state.settings.endpoint)}</div>` +
          item('check', 'Проверить связь', 'RefreshCw') +
          item('settings', 'Настройки модели', 'SlidersHorizontal') +
          (isQwen() && connection.online ? item('down', 'Остановить Qwen4', 'Square') : ''),
        'status',
      )
    case 'installUpdate': {
      idle()
      if (!canReload()) throw Error('Сначала сохраните файлы и черновики.')
      if (!updateTag) {
        const ok = await probeUpdate()
        if (!updateTag) {
          toast(ok ? 'Установлена актуальная версия' : 'Не удалось проверить обновления')
          return
        }
      }
      return confirmAction(
        'Установить обновление?',
        `Доступна версия ${updateTag}. На Mac приложение перезапустится автоматически. На Linux откройте его снова после установки.`,
        'Установить',
        async () => {
          if (!canReload()) throw Error('Сначала сохраните файлы и черновики.')
          const r = await api('update_install', { latest: updateTag })
          const pill = $('#updatePill')
          updateTag = ''
          if (pill) {
            pill.classList.remove('hasUpdate')
            pill.hidden = true
          }
          toast(r.message || 'Обновлено')
        },
      )
    }
    case 'check':
      toast((await check()) ? 'Сервер доступен' : 'Сервер не отвечает')
      return
    case 'down':
      return confirmAction(
        'Остановить Qwen4?',
        'Другие клиенты этого локального сервера тоже потеряют соединение.',
        'Остановить',
        () => driver('down'),
      )
    case 'up':
      return driver('up')
    case 'send':
      return send()
    case 'approve':
    case 'deny':
    case 'revise': {
      const card = el.closest('.review')
      const view = liveView, turn = view?.turn, chatId = chat?.id
      if (!card?.isConnected || !view || el.disabled) return
      const buttons = Array.from(card.querySelectorAll('button'), (button) => [button, button.disabled])
      buttons.forEach(([button]) => (button.disabled = true))
      try {
        await api('review', { id: v, approve: op === 'approve', revise: op === 'revise' })
      } catch (e) {
        if (liveView !== view || view.turn !== turn || chat?.id !== chatId || !card.isConnected) return
        buttons.forEach(([button, disabled]) => (button.disabled = disabled))
        toast(e.message)
      }
      return
    }
    case 'undo':
      return confirmAction(
        'Отменить правку?',
        'Вернётся содержимое файла до этой правки. Созданный файл будет удалён.',
        'Отменить правку',
        () => undo(v),
      )
    case 'resume':
    case 'retry':
      idle()
      {
        const turn = chat.turns[v]
        const restore = () => {
          if (turn.manual_draft_incomplete)
            return toast('Не удалось прочитать сохранённые уточнения. Текущий черновик не изменён.')
          attachments = turn.files.slice()
          tags()
          const updates = turn.steps.filter((s) => s.kind === 'instruction').map((s) => s.result)
          const recovered = turn.manual_draft_tail || []
          const brief = [turn.prompt, ...updates, ...recovered].join('\n\n')
          setPrompt(op === 'resume' ? 'Продолжи задачу. Сначала проверь текущее состояние файлов и незавершённые шаги.\n\n' + brief : brief)
          if (recovered.length)
            toast('Сохранённые уточнения добавлены в черновик. Их доставку до прерывания нельзя подтвердить.')
          else if (turn.steps.some((s) => s.kind === 'instruction' && s.state === 'skipped'))
            toast('Уточнения, которые не были переданы модели, включены в черновик для вашей проверки.')
        }
        if (input.value || attachments.length)
          return confirmAction(
            'Заменить черновик?',
            'Текст и вложения в поле ввода заменятся предыдущим запросом.',
            'Заменить',
            restore,
          )
        return restore()
      }
    case 'copyCode':
      return copy(el.closest('.codeblock').querySelector('code').textContent)
    case 'copy':
      return copy(chat.turns[v].answer)
  }
}
function mention() {
  return input.value.slice(0, input.selectionStart).match(/(?:^|\s)@([^\s@]*)$/)
}
function removeMention() {
  const m = mention()
  if (m) {
    const i = input.selectionStart
    input.setRangeText('', i - m[1].length - 1, i, 'end')
    fit()
  }
}
function typing() {
  draftVersion = ++draftSequence
  fit()
  const m = mention()
  if (m) {
    const paths = state.files.filter((p) => p.toLowerCase().includes(m[1].toLowerCase())).slice(0, 6)
    closeMenu()
    menu(
      input,
      paths.map((p) => item('add', p, 'FileCode', p)).join('') ||
        '<div class="empty-note">Нет подходящих файлов</div>',
      'mention',
      'wide',
    )
    $('#popup button')?.classList.add('active')
  } else closeMenu()
}
let menuBefore = ''
document.addEventListener('mousedown', (e) => {
  // WebKit otherwise blurs a focused popup to body before the button's click.
  const anchor = editorMenuAnchor()
  if (anchor && e.button === 0 &&
      (anchor.contains(e.target) || popup.contains(e.target.closest('button')))) e.preventDefault()
})
popup.addEventListener('focusout', (e) => {
  const anchor = editorMenuAnchor()
  if (anchor && !popup.contains(e.relatedTarget) && !anchor.contains(e.relatedTarget)) closeMenu()
})
document.addEventListener('click', (e) => {
  const el = e.target.closest('[data-do]')
  menuBefore = menuKind
  if (!popup.contains(e.target) && (!el || el.dataset.do !== menuKind)) closeMenu()
  if (el && !el.disabled) safe(act)(el)
  if (e.target === modal) {
    const b = modal.getBoundingClientRect()
    if (e.clientX < b.left || e.clientX > b.right || e.clientY < b.top || e.clientY > b.bottom) modal.close()
  }
})
document.addEventListener('keydown', (e) => {
  if (e.isComposing || e.defaultPrevented || side.hidden || switchingProject) return
  const key =
    (e.ctrlKey || e.metaKey) && /^Key[A-Z]$/.test(e.code)
      ? e.code.slice(3).toLowerCase()
      : e.key.toLowerCase()
  if (!popup.hidden && key === 'escape') {
    e.preventDefault()
    const trigger = keyboardMenu()
    closeMenu()
    trigger?.focus()
    return
  }
  if (modal.open) return
  if (key === 'tab' && editorMenuAnchor() && popup.contains(e.target)) {
    const fields = [...popup.querySelectorAll('input:not(:disabled):not([hidden]), button:not(:disabled):not([hidden])')]
    const next = fields.indexOf(e.target) + (e.shiftKey ? -1 : 1)
    if (!fields.includes(e.target) || next < 0 || next >= fields.length) {
      // Continue the native Tab order beside the trigger, not at the end of the document.
      closeMenu(true)
      return
    }
  }
  if (!popup.hidden && keyboardMenu() && popup.contains(e.target) &&
      !e.target.matches('input, textarea, select') && ['arrowup', 'arrowdown', 'home', 'end'].includes(key)) {
    const items = [...popup.querySelectorAll('button:not(:disabled):not([hidden])')]
    const at = items.indexOf(document.activeElement)
    if (!items.length) return
    e.preventDefault()
    items[key === 'home' ? 0 : key === 'end' ? items.length - 1 : (at + (key === 'arrowup' ? -1 : 1) + items.length) % items.length]?.focus()
    return
  }
  if (!remote && (e.metaKey || e.ctrlKey) && key === '4') {
    e.preventDefault()
    safe(showLab)()
    return
  }
  if (!remote && (e.metaKey || e.ctrlKey) && ['1', '2', '3'].includes(key)) {
    e.preventDefault()
    web.mode(['code', 'canvas', 'web'][+key - 1])
    return
  }
  const treeRow = e.target.closest('#tree .tree-item')
  if (
    treeRow &&
    e.target === treeRow &&
    ['arrowup', 'arrowdown', 'arrowleft', 'arrowright', 'home', 'end', ' '].includes(key)
  ) {
    e.preventDefault()
    const rows = $$('#tree .tree-item')
    const index = rows.indexOf(treeRow)
    const path = treeRow.dataset.value
    const folder = treeRow.dataset.do === 'folder'
    if (key === ' ') return treeRow.click()
    if (
      folder &&
      ((key === 'arrowright' && !folders.has(path)) || (key === 'arrowleft' && folders.has(path)))
    ) {
      toggleFolder(path)
      return
    }
    const parent = path.slice(0, path.lastIndexOf('/'))
    const target =
      key === 'home'
        ? rows[0]
        : key === 'end'
          ? rows.at(-1)
          : key === 'arrowleft'
            ? rows.find((row) => row.dataset.value === parent && path.includes('/'))
            : key === 'arrowright'
              ? rows[index + 1]?.dataset.value.startsWith(path + '/') && rows[index + 1]
              : rows[index + (key === 'arrowup' ? -1 : 1)]
    if (target) target.focus()
    return
  }
  if (
    e.altKey &&
    ['arrowleft', 'arrowright'].includes(key) &&
    !e.target.closest('input,textarea,[contenteditable=true]')
  ) {
    e.preventDefault()
    safe(visit)(key === 'arrowleft' ? -1 : 1)
    return
  }
  if (e.ctrlKey && key === 'tab' && currentFile && tabs.length > 1) {
    e.preventDefault()
    const idx = tabs.indexOf(currentFile.path) + (e.shiftKey ? -1 : 1)
    safe(openFile)(tabs[(idx + tabs.length) % tabs.length])
    return
  }
  if (e.ctrlKey && key === 'g' && editor) {
    e.preventDefault()
    $('#coordinates').click()
    return
  }
  if (e.metaKey || e.ctrlKey) {
    const action = {
      n: newChat,
      k: () => editorPreview() ? openEditorCommands() : openSearch(),
      b: () => {
        side.classList.toggle('collapsed')
        fit()
      },
      j: showTerminal,
      o: e.shiftKey && editor ? () => openSearch(false, true) : pick,
      p: () => openSearch(),
      f: () => editor?.search(),
      ',': settings,
      s: () => editor?.edit && saveFile(),
      i: panel,
      l: () => {
        if (e.target !== input && editor?.selected().text) return quote()
        showChat()
        input.focus()
      },
    }[key]
    if (action) {
      e.preventDefault()
      safe(action)()
      return
    }
  }
  if (key === 'escape') {
    if (busy) safe(() => api('stop'))()
    else if (narrow() && !side.classList.contains('collapsed')) side.classList.add('collapsed')
    else if (side.classList.contains('chat-only')) setZoom(false)
    else if (!$('#terminal').hidden) showTerminal()
    else if (!drawer.hidden && !currentFile) safe(returnToTab)()
    else if (!editor?.edit && compact()) showChat()
    return
  }
  if (
    e.target === input &&
    menuKind === 'mention' &&
    ['arrowup', 'arrowdown', 'enter', 'tab'].includes(key)
  ) {
    const list = $$('#popup button')
    if (!list.length) return
    e.preventDefault()
    const ix = list.findIndex((b) => b.classList.contains('active'))
    if (key === 'enter' || key === 'tab') return list[ix]?.click()
    list[ix]?.classList.remove('active')
    list[(ix + (key === 'arrowup' ? -1 : 1) + list.length) % list.length].classList.add('active')
    return
  }
  if (
    e.target === input &&
    key === 'enter' &&
    !e.shiftKey &&
    (!matchMedia('(pointer: coarse)').matches || e.metaKey || e.ctrlKey)
  ) {
    e.preventDefault()
    if (busy) safe(steer)()
    else if (!driverBusy) safe(send)()
  }
  if (e.target.matches('[role=button]') && key === 'enter') e.target.click()
  if (e.target.id === 'command' && ['arrowup', 'arrowdown'].includes(key)) {
    e.preventDefault()
    cmdIndex = Math.min(cmdHistory.length, Math.max(0, cmdIndex + (key === 'arrowup' ? -1 : 1)))
    e.target.value = cmdHistory[cmdIndex] || ''
  }
})
input.addEventListener('input', typing)
$('#termForm').onsubmit = safeSubmit(command)
document.addEventListener('earai:locked', () => {
  ++chatRequest
  pendingPrompts.clear()
  state.session = undefined
  state.root = ''
  $('#popup').replaceChildren()
  $('#modal').replaceChildren()
  $('#toast').hidden = true
  $('#toast').textContent = ''
  $('#project .projectName').textContent = ''
  $('#project').title = ''
  $('#crumb').textContent = ''

  ++scanID
  ++readID
  navigation = []
  $('#quickAttach').replaceChildren()
  $('#shortcuts').replaceChildren()
  web?.resetView()
  unmount()
  currentFile = chat = null
  tabs = []
  state.files = []
  state.chats = []
  attachments = []
  input.value = ''
  resetBuffers()
  $('#sources').replaceChildren()
  $('#attachments').replaceChildren()
})
const separator = $('#split')
const room = $('#room')
const setWidth = (w) => {
  const width = Math.max(314, Math.min(w, $('#workspace').clientWidth - 332))
  side.style.setProperty('--chat-size', width + 'px')
  separator.setAttribute('aria-valuenow', String(Math.round(width)))
  fit()
}
separator.addEventListener('pointerdown', (e) => {
  if (e.button !== 0) return
  separator.setPointerCapture(e.pointerId)
})
separator.addEventListener('pointermove', (e) => {
  if (separator.hasPointerCapture(e.pointerId)) setWidth(room.getBoundingClientRect().right - e.clientX)
})
separator.addEventListener('dblclick', () => {
  side.style.removeProperty('--chat-size')
  fit()
})
separator.addEventListener('keydown', (e) => {
  if (!['ArrowLeft', 'ArrowRight'].includes(e.key)) return
  e.preventDefault()
  setWidth(room.clientWidth + (e.key === 'ArrowLeft' ? 24 : -24))
})
const rail = $('#resizeFiles')
function resizeRail(val) {
  const width = Math.min(Math.max(170, val), Math.min(410, innerWidth - 670))
  side.style.setProperty('--rail-size', width + 'px')
  rail.setAttribute('aria-valuenow', Math.round(width))
  fit()
}
rail.onpointerdown = (e) => {
  if (!e.button) rail.setPointerCapture(e.pointerId)
}
rail.onpointermove = (e) => {
  if (rail.hasPointerCapture(e.pointerId)) resizeRail(e.clientX)
}
rail.ondblclick = () => {
  side.style.removeProperty('--rail-size')
  fit()
}
rail.onkeydown = (e) => {
  if (!['ArrowLeft', 'ArrowRight'].includes(e.key)) return
  e.preventDefault()
  resizeRail($('#side').offsetWidth + (e.key === 'ArrowRight' ? 16 : -16))
}
let wasNarrow = narrow(),
  wasCompact = compact(),
  previousLayoutWidth = innerWidth,
  manualWrap = false
function returnToTab() {
  const path = navigation[historyIndex]
  return tabs.length ? openFile(tabs.includes(path) ? path : tabs.at(-1)) : hideDrawer()
}
// Follow the space left for code after opening chat or resizing the file tree.
// A manual wrap toggle overrides this for the rest of the session.
let deckFrame = 0
new ResizeObserver(() => {
  if (deckFrame) return
  deckFrame = requestAnimationFrame(() => {
    deckFrame = 0
    const width = $('#codeDeck').clientWidth
    if (!width) return
    drawer.classList.toggle('slim', width <= 560)
    const shouldWrap = width < 730
    if (manualWrap || wrap === shouldWrap) return
    wrap = shouldWrap
    editor?.wrap(wrap)
    drawer.querySelector('[data-do=wrap]')?.classList.toggle('active', wrap)
  })
}).observe($('#codeDeck'))
window.addEventListener('resize', () => {
  const widthChanged = previousLayoutWidth !== innerWidth
  previousLayoutWidth = innerWidth
  // With interactive-widget=resizes-content a phone keyboard also resizes
  // the layout viewport. Keep an active search open on a height-only change.
  if (!widthChanged && editorWorkspace && compact() && !popup.hidden &&
      popup.contains(document.activeElement) && document.activeElement.matches('input[type="search"]')) {
    fit()
    keepCompactPopupVisible()
    return
  }
  const focus = focusedEditorMenuAnchor()
  if (wasNarrow !== narrow()) {
    wasNarrow = narrow()
    side.classList.toggle('collapsed', wasNarrow)
  }
  if (compact() !== wasCompact) {
    wasCompact = compact()
    renderSources()
    if (wasCompact) {
      setZoom(false)
      side.classList.remove('code-only')
    }
  }
  panelLabel()
  editorFileProof()
  closeMenu()
  fit()
  restoreEditorMenuFocus(focus)
})
for (const el of $$('[data-icon]')) el.innerHTML = icon(el.dataset.icon)
if (native) {
  native.postMessage(document.documentElement.lang)
  window.earaiCloseTab = () => {
    if (modal.open) return modal.close()
    if (side.classList.contains('chat-only')) return setZoom(false)
    if (web.closeFocused()) return
    if (currentFile) return void safe(closeTab)(currentFile.path)
    if (!drawer.hidden) return void safe(returnToTab)()
    native.postMessage('closeWindow')
  }
  document.body.classList.add('native')
  document.addEventListener('mousedown', (e) => {
    if (e.button === 0 && e.target.closest('header,.brandline') && !e.target.closest('button'))
      native.postMessage('drag')
  })
}
function keepCompactPopupVisible() {
  if (editorWorkspace && compact() && !popup.hidden && menuAnchor?.getClientRects().length)
    placeMenu(menuAnchor)
}
window.visualViewport?.addEventListener('resize', () => {
  document.documentElement.style.setProperty('--vh', window.visualViewport.height + 'px')
  document.body.classList.toggle('keyboard', window.visualViewport.height < innerHeight * 0.76)
  fit()
  keepCompactPopupVisible()
})
window.visualViewport?.addEventListener('scroll', keepCompactPopupVisible, { passive: true })
let web
function createWeb(hasBrowser) {
  return studio({
    api,
    remote: remote && !hasBrowser,
    copy,
    compact,
    fit,
    showChat,
    panel,
    side,
    mobilePane,
    confirmAction,
    getMode: () => state.settings.mode,
    getAuto: () => autonomous,
    isBusy: () => !!busy || driverBusy,
    insert: (text) => {
      if (input.value.length + text.length + 1 > input.maxLength) throw Error('Сократите запрос')
      if (compact()) showChat()
      setPrompt(input.value + (input.value ? '\n' : '') + text + ' ')
    },
  })
}
safe(async () => {
  if (remote) {
    const session = await connect(api)
    if (!session) return
    state.session = session
  }
  if (!remote && !token) {
    $('#pairScreen').hidden = false
    $('#pairScreen').innerHTML =
      '<div class="pairbox"><h2>Откройте EarCode на компьютере</h2><p>Для подключения телефона воспользуйтесь разделом «Устройства» в приложении.</p></div>'
    return
  }
  const initial = await api('init', { deferFiles: true, ...(!remote && { legacy_theme_hint: visibleTheme('system') }) })
  web = createWeb(initial.browser)
  init(initial)
  if (!remote) {
    safe(async () => {
      const req = chatRequest
      const jobs = await refreshJobs()
      if (jobs.length && req === chatRequest && !busy && !chat && !input.value && !launchLab)
        await loadChat(jobs[0].id)
    })()
    let inboxTimer = 0
    const planInboxRefresh = (delay = activeJobs.length || liveView?.background ? 1600 : 4500) => {
      clearTimeout(inboxTimer)
      if (!document.hidden) inboxTimer = setTimeout(pollInbox, delay)
    }
    async function pollInbox() {
      try {
        if (!document.hidden && !state.private && !switchingProject && !jobReads) await refreshJobs(true)
      } catch {
        // Keep the last known inbox on a transient connection failure.
      } finally {
        planInboxRefresh()
      }
    }
    document.addEventListener('visibilitychange', () => planInboxRefresh(0))
    planInboxRefresh()
  }
  if (launchLab && !remote) await showLab()
  else if (initial.welcome && !remote)
    introduction({
      state,
      api,
      dialog,
      modal,
      safe,
      settings,
      pick,
      lab: async () => {
        await showLab()
        const sample = $('#labSample')
        if (sample?.dataset.ready) sample.click()
        else toast('Лаборатория ещё не готова')
      },
      save: saveSettings,
    })
  if (initial.recovery_error && !remote) toast(initial.recovery_error)
  if (initial.recovered && !remote)
    toast('Настройки восстановлены. Исходная копия сохранена в папке профиля.')
  if (remote) watchAccess(api, state.session)
  setInterval(() => {
    if (!busy && !driverBusy && !document.hidden && !side.hidden)
      safe(async () => {
        if (!cloud(state.settings)) await check()
        if (!remote) {
          const net = await api('devices')
          $('#connected').textContent = net.devices?.length || (net.url ? '•' : '')
        }
      })()
  }, 22000)
})()
