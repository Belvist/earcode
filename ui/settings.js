import { esc, icon } from './render.js'
import { providerMark } from './provider-marks.js'

const presets = [
  ['Qwen4', 'http://127.0.0.1:8080/v1', 'qwen4-35b'],
  ['LM Studio', 'http://127.0.0.1:1234/v1', ''],
  ['Ollama', 'http://127.0.0.1:11434/v1', ''],
  ['OpenAI', 'https://api.openai.com/v1', ''],
  ['Gemini', 'https://generativelanguage.googleapis.com/v1beta/openai', ''],
  ['OpenRouter', 'https://openrouter.ai/api/v1', ''],
  ['Свой сервер', '', ''],
  ['Свой провайдер', '', ''],
  ['NVIDIA NIM', 'https://integrate.api.nvidia.com/v1', ''],
]
const nvidia = presets[8][1]
const nvidiaModels = 'https://docs.api.nvidia.com/nim/reference/llm-apis'
function canonical(value) {
  try {
    const url = new URL(value)
    if (url.pathname === '/' && ['http:', 'https:'].includes(url.protocol)) url.pathname = '/v1'
    return url.href.replace(/\/+$/, '')
  } catch {
    return ''
  }
}
const knownCloud = (endpoint) => presets.slice(3, 6).some(([, url]) => url === canonical(endpoint))
function customCloud(endpoint) {
  try {
    const url = new URL(endpoint)
    const host = url.hostname.replace(/\.$/, '')
    return url.protocol === 'https:' && url.port !== '0' && host.includes('.') &&
      !/^\d+\.\d+\.\d+\.\d+$/.test(host) && !/\.(?:local|localhost|internal)$/.test(host) &&
      !url.username && !url.password && !url.search && !url.hash && !knownCloud(endpoint)
  } catch {
    return false
  }
}
export const cloud = (s) => knownCloud(s.endpoint) || customCloud(s.endpoint)
export const supportsEffort = (s) =>
  s.endpoint === presets[5][1] || (s.endpoint === presets[3][1] && /^(o1|o3|o4|gpt-5)/.test(s.model))
export const provider = (s) => presets.find((p) => p[1] && p[1] === s.endpoint)?.[0] ||
  (customCloud(s.endpoint) ? new URL(s.endpoint).hostname : 'LAN')
const tabs = [
  ['Cpu', 'Модели'],
  ['Monitor', 'Интерфейс'],
  ['SlidersHorizontal', 'Генерация'],
  ['History', 'Память'],
  ['Shield', 'Безопасность'],
  ['Network', 'Интеграции'],
  ['RefreshCw', 'Обновления'],
]
const options = (rows, v) =>
  rows.map(([k, l]) => `<option value="${k}" ${k === v ? 'selected' : ''}>${l}</option>`).join('')
// Legacy system is sampled once at migration. An explicit preference always wins.
export const visibleTheme = (theme) =>
  theme === 'dark' || (theme === 'system' && globalThis.matchMedia?.('(prefers-color-scheme:dark)').matches)
    ? 'dark' : 'light'
export const themeOptions = (theme) => options([['light', 'Светлое'], ['dark', 'Чёрное']], theme)
const toggle = (k, v, name, detail) =>
  `<label class="optionRow"><span>${name}<small id="${k}Help">${detail}</small></span><input type="checkbox" role="switch" id="${k}" aria-describedby="${k}Help" ${v ? 'checked' : ''}></label>`
const field = (id, label, control) =>
  `<div class="prefField"><label for="${id}">${label}</label>${control}</div>`
export function preferences({
  state,
  dialog,
  api,
  save,
  check,
  copy,
  safe,
  canReload,
  onDraft = () => {},
  loadChat,
  team,
  setTeam,
  initial = 0,
}) {
  const s = state.settings
  const modal = document.querySelector('#modal')
  const $ = (id) => modal.querySelector('#' + id)
  let body, lastSavedJson = null, autosaveTimer, autosaveBusy = false, closing = false
  let editVersion = 0, changed = false, modelDirty = true, ctxDirty = s.context_auto === false
  let forget = false, bridge = null, lookup = 0, keyEndpoint = null, rememberChoice = false
  let addingCustom = !!s.custom_provider
  const activeDialog = () => !!body?.isConnected && modal.open
  function setSaveState(text, kind = 'neutral') {
    if (!activeDialog()) return
    const el = $('autosaveState')
    el.textContent = text
    el.dataset.state = kind
    $('settingsDiscard').hidden = kind !== 'error'
    $('keyHint').hidden = !hasKeyChange() || kind === 'error'
    onDraft(changed || hasKeyChange() || kind === 'saving')
  }
  function collectSettings() {
    const next = {
      language: $('language').value,
      update_channel: state.forced_channel ? s.update_channel : $('updateChannel').value || null,
      endpoint: $('address').value.trim(),
      custom_provider: addingCustom && customCloud($('address').value),
      model: $('modelId').value.trim(),
      max_tokens: +$('limit').value,
      context_limit: +$('ctx').value,
      context_auto: !ctxDirty,
      step_limit: s.step_limit || 32,
      reasoning: +$('budget').value,
      effort: ['off', 'low', 'medium', 'high', 'xhigh', 'max'].includes(s.effort) ? s.effort : 'off',
      temperature: +$('temp').value,
      theme: $('themeChoice').value,
      compact: $('compactMode').checked,
      memory: $('projectMemory').checked,
      permit_commands: $('commands').checked,
      protect_tests: $('protectTests').checked,
      auto_resume: $('autoResume')?.checked ?? s.auto_resume ?? true,
        background_work: $('backgroundWork')?.checked ?? s.background_work ?? false,
      runtime: $('runtime').value,
      reviewers: +$('teamSize').value,
    }
    if (next.max_tokens >= next.context_limit) {
      selectTab(2)
      throw Error('Лимит ответа должен быть меньше окна контекста.')
    }
    return next
  }
  async function autosaveNow(includeKey = false) {
    clearTimeout(autosaveTimer)
    while (autosaveBusy && activeDialog()) await new Promise((r) => setTimeout(r, 50))
    if (!activeDialog()) return false
    // An empty required number is an edit in progress, not a request to save zero.
    // Read ValidityState without firing 'invalid' or moving the user's focus.
    const invalid = [...body.querySelectorAll('input[type="number"]')].find(
      (field) => field.willValidate && !field.validity.valid,
    )
    if (invalid) {
      setSaveState(`Проверьте числовое поле: ${invalid.labels[0]?.textContent.trim() || invalid.id}`, 'error')
      return false
    }
    let next
    try {
      next = collectSettings()
    } catch (e) {
      setSaveState(e.message, 'error')
      return false
    }
    if (addingCustom && !next.custom_provider) {
      setSaveState('Нужен публичный HTTPS-адрес API без логина, пароля и параметров.', 'error')
      return false
    }
    if (!includeKey && next.custom_provider && canonical(next.endpoint) !== state.settings.endpoint) {
      setSaveState('Нажмите «Готово», чтобы сохранить нового провайдера.', 'pending')
      return false
    }
    const font = $('fontSize').value
    const snap = JSON.stringify([next, font]), version = editVersion
    const keyChange = includeKey && hasKeyChange()
    if (keyChange && $('keyField').value && keyEndpoint !== canonical(next.endpoint)) {
      setSaveState('Ключ введён для другого адреса. Очистите поле или вернитесь к прежнему адресу.', 'error')
      return false
    }
    const reload = document.documentElement.lang !== next.language
    if (reload && hasKeyChange() && !keyChange) {
      setSaveState('Сохраните или отмените изменение ключа перед сменой языка.', 'error')
      return false
    }
    if (reload && !canReload()) {
      $('language').value = state.settings.language
      setSaveState('Сохраните правки и отправьте или очистите черновики перед сменой языка.', 'error')
      return false
    }
    if (snap === lastSavedJson && !keyChange) {
      changed = false
      setSaveState(hasKeyChange() ? 'Изменение ключа ждёт сохранения' : 'Настройки сохранены', hasKeyChange() ? 'pending' : 'saved')
      if (reload) location.reload()
      return true
    }
    autosaveBusy = true
    setSaveState('Сохранение…', 'saving')
    try {
      const result = await save(next, keyChange ? { ...credentials(), remember_key: rememberChoice } : {})
      if (!activeDialog()) return false
      lastSavedJson = snap
      setTeam(next.reviewers)
      try {
        localStorage.setItem('earai.font', font)
      } catch {}
      applyFont()
      if (keyChange && version === editVersion) {
        $('keyField').value = ''
        forget = rememberChoice = false
        keyEndpoint = null
        renderKeyState()
      }
      if (version === editVersion) {
        changed = false
        setSaveState(result?.vaultWarning
          ? 'Ключ сохранён, но не удалось удалить все старые копии.'
          : hasKeyChange() ? 'Изменение ключа ждёт сохранения' : 'Настройки сохранены',
        result?.vaultWarning ? 'warning' : hasKeyChange() ? 'pending' : 'saved')
      }
      if (reload && version === editVersion && !hasKeyChange() && !result?.vaultWarning) location.reload()
      return result?.vaultWarning ? 'warning' : true
    } catch (e) {
      setSaveState(e.message || 'Не удалось сохранить', 'error')
      return false
    } finally {
      autosaveBusy = false
    }
  }
  function scheduleAutosave() {
    ++editVersion
    changed = true
    clearTimeout(autosaveTimer)
    setSaveState('Несохранённые изменения', 'pending')
    autosaveTimer = setTimeout(() => autosaveNow(), 600)
  }
  async function requestClose(applyKey) {
    if (!activeDialog() || closing) return
    if (!applyKey && hasKeyChange()) {
      setSaveState('Сохраните изменение ключа или отмените его перед закрытием.', 'error')
      return
    }
    const form = body.closest('form')
    if (!form.reportValidity()) return
    closing = true
    $('settingsDone').disabled = true
    try {
      if (await autosaveNow(applyKey) === true && activeDialog() && !changed && !hasKeyChange()) {
        modal.close()
        await check()
        return true
      }
      return false
    } finally {
      closing = false
      if (activeDialog()) $('settingsDone').disabled = false
    }
  }
  dialog(
    'Настройки',
    `<div id="preferences">
    <nav aria-label="Разделы настроек" role="tablist">${tabs.map(([ic, title], i) => `<button type="button" role="tab" aria-label="${title}" title="${title}" id="prefTab${i}" aria-controls="prefPanel${i}" data-section="${i}">${icon(ic, 16)}<span>${title}</span></button>`).join('')}</nav>
    <div class="prefPages">
      <section>
        <div class="prefTitle"><h3>Подключение</h3><span id="endpointKind"></span></div>
        <div class="providers">${presets.map(([name], i) => `<button type="button" data-provider="${i}">${providerMark(i)}<span>${name}</span></button>`).join('')}</div>
        ${state.providers?.length ? `<label for="savedProviders">Сохранённые подключения</label><select id="savedProviders"><option value="">Выбрать подключение</option>${state.providers.map((p, i) => `<option value="${i}">${esc(p.model)} · ${esc(p.endpoint)}</option>`).join('')}</select>` : ''}
        ${field('address', 'Адрес API провайдера', `<input id="address" spellcheck="false" value="${esc(s.endpoint)}" required>`)}
        ${field('modelId', 'Модель', `<div class="prefControl"><input id="modelId" role="combobox" aria-autocomplete="list" aria-expanded="false" aria-controls="modelList" aria-describedby="providerModelHint" autocomplete="off" spellcheck="false" value="${esc(s.model)}" required>
        <button type="button" data-do="test" class="secondary">Проверить подключение</button></div>`)}
        <div id="modelList" class="modelList" role="listbox" aria-label="Модель" hidden></div>
        <small id="modelNote" role="status"></small>
        <p id="providerModelHelp" hidden><span id="providerModelHint"></span>
          <a id="nvidiaModels" href="${nvidiaModels}" target="_blank" rel="noopener noreferrer" hidden>Каталог NVIDIA: список моделей</a>
        </p>
        <p id="connectionNote"></p>
        <div class="hint" role="status" id="testResult"></div>
        <div class="prefCard">
          ${field('keyField', 'Ключ API провайдера', '<input id="keyField" type="password" autocomplete="new-password" spellcheck="false" maxlength="4096" aria-describedby="keyState">')}
          <small id="keyState" role="status"></small>
          <div class="prefActions">
            <button type="button" class="secondary" id="unlockProvider" hidden>Подключить на этот сеанс</button>
            <button type="button" class="secondary" id="forgetKey" hidden>Удалить ключ</button>
            <button type="button" class="secondary" id="keyDiscard" hidden>Отменить изменение ключа</button>
          </div>
          ${toggle('rememberKey', false, 'Запомнить ключ на устройстве', 'Без этой настройки ключ действует только до выхода из приложения.')}
        </div>
      </section>
      <section hidden><h3>Интерфейс</h3>
        <label for="language">Язык · Language</label>
        <select id="language">${options(
          [
            ['ru', 'Русский'],
            ['en', 'English'],
          ],
          s.language,
        )}</select>
        <p>При смене языка окно перезагрузится. Сначала сохраните изменения.</p>
        <label for="themeChoice">Оформление</label>
        <select id="themeChoice">${themeOptions(visibleTheme(s.theme))}</select>
        <label for="fontSize">Размер шрифта редактора</label>
        <select id="fontSize">${options(
          [12, 13, 14, 15, 16, 18, 20].map((x) => [x, x + ' px']),
          +(localStorage.getItem('earai.font') || 13),
        )}</select>
        <pre id="sample"><b>fn</b> main() {\n    println!("EarCode");\n}</pre>
      </section>
      <section hidden><h3>Генерация</h3>
        <div class="prefTitle"><b>Бюджет запроса</b><span id="windowStat"></span></div>
        <div class="windowBar"><i></i></div>
        <p>Контекст делят история, файлы и ответ. В режиме агента лимит шагов не применяется: агент работает до завершения задачи. У помощников отдельные вызовы.</p>
        <div class="prefGrid"><div><label for="limit">Лимит ответа</label><input id="limit" type="number" min="256" max="16384" value="${s.max_tokens}" required></div>
        
        <div><div class="ctxHead"><label for="ctx">Окно контекста</label><button type="button" id="ctxAuto" aria-pressed="${!ctxDirty}">Авто</button></div><input id="ctx" type="number" min="1024" max="2097152" value="${s.context_limit}" required><small id="ctxHint"></small></div>
        <div><label for="temp">Температура</label><input type="number" id="temp" min="0" max="2" step="0.01" value="${Number(s.temperature.toFixed(2))}" required></div>
        <div><label for="budget">Мысли Qwen4</label><select id="budget">${options(
          [0, 32, 128, 256, 512, 1024, 2048].map((k) => [k, k]),
          s.reasoning,
        )}</select></div></div>
        <label for="teamSize">Дополнительные рецензенты</label>
        <select id="teamSize">${options(
          [
            [0, 'Только основной агент'],
            [1, 'Архитектура'],
            [2, 'Архитектура и безопасность'],
            [3, 'Архитектура, безопасность и тесты'],
          ],
          s.reviewers ?? team,
        )}</select>
        <p>Рецензенты видят задачу и приложенный контекст, работают параллельно без правок и команд. Каждый делает отдельный запрос к локальной модели. Выбор сохраняется на компьютере.</p>
      </section>
      <section hidden><h3>Память проекта</h3>
        ${toggle('compactMode', s.compact, 'Экономить контекст', 'Сокращать старые ответы, вывод команд и повторные записи кода.')}
        ${toggle('projectMemory', s.memory, 'Связывать задачи', 'До трёх заметок из других чатов этого проекта. Только локальная модель в режиме плана или агента.')}
        <p>История хранится на этом компьютере. Удалите чат, чтобы убрать его из памяти.</p>
        <input id="recallQuery" placeholder="Поиск в истории проекта" autocomplete="off" aria-label="Поиск в истории проекта">
        <p id="memoryState" role="status"></p>
        <div id="memoryRows"></div>
      </section>
      <section hidden><h3>Безопасность</h3>
        ${toggle('protectTests', s.protect_tests, 'Защитить тесты', 'Файловые инструменты агента не меняют существующие тестовые файлы. Новые тесты можно добавлять отдельно.')}
        ${toggle('autoResume', s.auto_resume ?? true, 'Продолжать прерванные задачи после перезапуска', 'Незавершённые задачи агента автоматически продолжаются после перезапуска приложения.')}
        ${toggle('backgroundWork', s.background_work ?? false, 'Самостоятельные правки во время простоя', 'Когда приложение простаивает, агент сам проверяет проект и вносит небольшие проверенные правки с откатом при ошибке.')}
        ${toggle('commands', s.permit_commands, 'Команды агента', 'После подтверждения команда запускается в Docker на временной копии проекта без сети. Ручной терминал работает на компьютере.')}
        <label for="runtime">Среда агента</label><select id="runtime">${options(
          [
            ['auto', 'Автоматически'],
            ['python', 'Python 3.12'],
            ['node', 'Node.js 22'],
            ['rust', 'Rust'],
          ],
          s.runtime,
        )}</select>
        <h4>Проверка правок</h4><p>Перед записью агент проверяет изменения на отключение TLS, пропуск тестов, заглушки и отдельные опасные операции. Этого недостаточно для гарантии безопасности.</p>
        <h4>Данные</h4><p>Без сохранения ключ действует до выхода. История проекта на диске не зашифрована. Облачный запрос может передать сообщения, файлы и результаты действий выбранному провайдеру.</p>
        <h4>Браузер</h4><p>Временный профиль Chromium. Нажмите «Агент» на панели браузера для одного запроса. Каждое действие подтверждается отдельно.</p>
      </section>
      <section hidden><h3>Подключить приложение</h3>
        <p>Локальный API для клиентов с поддержкой OpenAI Chat Completions. Только текст. Без доступа к файлам, браузеру и командам EarCode.</p>
        <p id="apiState" role="status"></p><div id="apiDetails" hidden>
        <label for="apiUrl">Base URL</label><input readonly id="apiUrl">
        <label for="apiModel">Model ID</label><input readonly id="apiModel" value="${esc(s.model)}">
        <p>Ключ даёт доступ к вычислениям локальной модели. Не пересылайте его.</p>
        <button class="secondary" id="copyBridge" type="button">${icon('Copy', 15)}Скопировать ключ</button></div>
        <button class="secondary" id="bridgeSwitch" type="button" disabled></button>
        <p>Изменения доступа применяются сразу. Доступ прекращается при смене модели, проекта или перезапуске.</p>
      </section>
      <section hidden>
        <h3>Обновления и восстановление</h3>
        <div class="prefTitle"><b>EarCode</b><span>${esc(state.version)}</span></div>
        <label for="updateChannel">Канал обновлений</label>
        <select id="updateChannel" ${state.forced_channel ? 'disabled' : ''}>${options([['','По версии приложения'],['stable','Только стабильные'],['beta','Стабильные и бета']],state.forced_channel || s.update_channel || '')}</select>
        <p>${state.forced_channel ? 'Канал задан через EARAI_UPDATE_CHANNEL.' : 'По умолчанию сборки RC получают и бета-версии. Сохраните выбор перед проверкой.'} Проверка автоматическая, установка по подтверждению.</p>
        <div class="line"><button type="button" id="updateCheck" class="secondary">Проверить обновления</button><button type="button" id="updateInstall" class="secondary" hidden>Обновить и перезапустить</button></div>
        <div class="hint" role="status" id="updateResult"></div>
        <h4>Предыдущие настройки</h4>
        <p>Вернуть последнюю конфигурацию модели и интерфейса. Удалённые ключи не восстанавливаются.</p>
        <div class="restorePreview">${state.previous_settings ? esc(state.previous_settings.model + ' · ' + state.previous_settings.endpoint) : 'Нет сохранённых изменений'}</div>
        <button type="button" id="restoreSettings" class="secondary" ${state.previous_settings ? '' : 'disabled'}>${icon('RotateCcw', 14)}Вернуть настройки</button>
      </section>
    </div></div>
    <div class="prefFooter">
      <div class="prefSaveState"><div id="autosaveState" role="status"></div><small id="keyHint" hidden>Для применения ключа нажмите Готово.</small></div>
      <div class="prefActions"><button type="button" id="settingsDiscard" class="secondary" hidden>Закрыть без несохранённых изменений</button><button type="submit" id="settingsDone" class="solid">Готово</button></div>
    </div>`,
    () => requestClose(true),
  )
  body = $('preferences')
  const heading = modal.querySelector('h2')
  heading.id = 'settingsHeading'
  modal.setAttribute('aria-labelledby', heading.id)
  const events = new AbortController()
  const closeSettings = (e) => {
    if (!activeDialog()) return
    e.preventDefault()
    e.stopPropagation()
    safe(() => requestClose(false))()
  }
  modal.addEventListener('cancel', closeSettings, { signal: events.signal })
  modal.addEventListener('click', (e) => {
    if (!activeDialog()) return
    if (e.target.closest('[data-do="close"]')) return closeSettings(e)
    if (e.target !== modal) return
    const b = modal.getBoundingClientRect()
    if (e.clientX < b.left || e.clientX > b.right || e.clientY < b.top || e.clientY > b.bottom)
      closeSettings(e)
  }, { capture: true, signal: events.signal })
  $('settingsDiscard').onclick = () => { if (!closing && !autosaveBusy) modal.close() }
  const sections = Array.from(modal.querySelectorAll('.prefPages section'))
  const nav = Array.from(modal.querySelectorAll('[data-section]'))
  const hasKeyChange = () => !!$('keyField')?.value || forget || rememberChoice
  function credentials() {
    const key = $('keyField').value
    return key && keyEndpoint === canonical($('address').value) ? { api_key: key } : forget ? { forget_key: true } : {}
  }
  try {
    lastSavedJson = JSON.stringify([collectSettings(), $('fontSize').value])
  } catch {}
  const onSettingInput = (e) => {
    if (!e.target.matches('input, select') || ['keyField', 'rememberKey', 'recallQuery', 'apiUrl', 'apiModel'].includes(e.target.id)) return
    scheduleAutosave()
  }
  body.addEventListener('input', onSettingInput)
  body.addEventListener('change', onSettingInput)
  // Invalidate the previous query as soon as typing starts, not after the debounce.
  let timer
  function memory(delay = 0) {
    clearTimeout(timer)
    const n = ++lookup
    const rows = $('memoryRows'), status = $('memoryState'), query = $('recallQuery').value
    rows.replaceChildren()
    status.dataset.state = 'loading'
    status.textContent = 'Загрузка…'
    timer = setTimeout(safe(async () => {
      if (n !== lookup || !activeDialog()) return
      let matches
      try {
        matches = await api('memory', { query })
      } catch {
        if (n !== lookup || !activeDialog()) return
        status.dataset.state = 'error'
        status.textContent = 'Не удалось загрузить историю. Нажмите Enter для повтора.'
        return
      }
      if (n !== lookup || !activeDialog()) return
      status.dataset.state = 'ready'
      status.textContent = matches.length ? '' : query.trim() ? 'Ничего не найдено' : 'Нет записей'
      rows.innerHTML = matches.map((r) =>
        `<button type="button" data-recall="${esc(r.id)}"><b>${esc(r.title)}</b><small>${esc(r.text)}</small></button>`,
      ).join('')
      for (const b of rows.children)
        b.onclick = safe(async () => {
          if (await requestClose(false)) await loadChat(b.dataset.recall)
        })
    }), delay)
  }
  $('recallQuery').oninput = () => memory(200)
  $('recallQuery').onkeydown = (e) => {
    if (e.key === 'Enter' && !e.isComposing) {
      e.preventDefault()
      memory()
    }
  }
  async function integration(action) {
    const button = $('bridgeSwitch')
    if (button.getAttribute('aria-busy') === 'true') return
    button.setAttribute('aria-busy', 'true')
    button.disabled = true
    button.textContent = 'Загрузка…'
    $('apiState').textContent = ''
    $('apiDetails').hidden = true
    bridge = null
    let data
    try {
      data = await api('bridge', { action })
    } catch {
      if (!activeDialog()) return
      $('apiState').textContent = 'Не удалось проверить состояние локального API.'
      button.textContent = 'Повторить'
      button.disabled = false
      button.onclick = safe(() => integration('status'))
      return
    } finally {
      button.removeAttribute('aria-busy')
    }
    if (!activeDialog()) return
    bridge = data.key
    button.onclick = safe(() => integration(bridge ? 'disable' : 'enable'))
    button.disabled = cloud(state.settings)
    button.textContent = bridge ? 'Отозвать доступ' : 'Включить локальный API'
    $('apiModel').value = state.settings.model
    $('apiState').textContent = cloud(state.settings)
      ? 'Сначала сохраните локальную модель.'
      : bridge
        ? 'API включён'
        : 'API выключен'
    $('apiDetails').hidden = !bridge
    $('apiUrl').value = data.url
  }
  $('copyBridge').onclick = safe(() => copy(bridge))
  const tablist = body.querySelector('[role="tablist"]')
  const narrow = matchMedia('(max-width: 670px)')
  const orientTabs = () => tablist.setAttribute('aria-orientation', narrow.matches ? 'horizontal' : 'vertical')
  orientTabs()
  narrow.addEventListener('change', orientTabs, { signal: events.signal })
  let activeTab = initial
  const selectTab = (i, focus = false) => {
    activeTab = i
    sections.forEach((section, j) => {
      section.hidden = i !== j
      nav[j].setAttribute('aria-selected', String(i === j))
      nav[j].tabIndex = i === j ? 0 : -1
    })
    if (focus) nav[i].focus({ preventScroll: true })
    modal.querySelector('.prefPages').scrollTop = 0
    nav[i].scrollIntoView({ block: 'nearest', inline: 'nearest' })
    if (i === 3) memory()
    if (i === 5) safe(() => integration('status'))()
  }
  sections.forEach((section, i) => {
    section.id = 'prefPanel' + i
    section.setAttribute('role', 'tabpanel')
    section.setAttribute('aria-labelledby', nav[i].id)
    section.tabIndex = 0
  })
  nav.forEach((b, i) => (b.onclick = () => selectTab(i, true)))
  tablist.onkeydown = (e) => {
    if (!e.target.matches('[role="tab"]')) return
    const previous = narrow.matches ? 'ArrowLeft' : 'ArrowUp'
    const next = narrow.matches ? 'ArrowRight' : 'ArrowDown'
    const index = e.key === 'Home' ? 0 : e.key === 'End' ? nav.length - 1 :
      e.key === previous ? (activeTab + nav.length - 1) % nav.length :
      e.key === next ? (activeTab + 1) % nav.length : null
    if (index === null) return
    e.preventDefault()
    selectTab(index, true)
  }
  sections.forEach((section, i) => section.addEventListener('invalid', () => selectTab(i), true))
  const styleSample = () => ($('sample').style.fontSize = $('fontSize').value + 'px')
  $('fontSize').onchange = styleSample
  styleSample()
  function showBudget() {
    const total = +$('ctx').value
    const reply = +$('limit').value
    $('windowStat').textContent = `${Math.max(0, total - reply).toLocaleString()} + ${reply.toLocaleString()}`
    modal.querySelector('.windowBar i').style.width = Math.min(100, (100 * reply) / Math.max(total, 1)) + '%'
  }
  for (const id of ['ctx', 'limit']) $(id).addEventListener('input', showBudget)
  showBudget()
  let modelsAttempt = 0, manualModelsAttempt = 0
  function invalidateModelProbe() {
    ++modelsAttempt
    manualModelsAttempt = 0
    $('testResult').textContent = ''
  }
  function renderKeyState() {
    const url = canonical($('address').value)
    const row = state.providers?.find((p) => p.endpoint === url)
    const stored = !!row?.remember, session = !!(row?.has_key || (url === state.settings.endpoint && state.has_key))
    const typed = !!$('keyField').value
    const different = typed && keyEndpoint !== url
    const remember = $('rememberKey')
    remember.checked = rememberChoice || (stored && !typed && !forget)
    remember.disabled = forget || different || (!typed && (stored || !session))
    $('unlockProvider').hidden = typed || forget || !stored || session
    $('forgetKey').hidden = typed || forget || (!stored && !session)
    $('keyDiscard').hidden = !hasKeyChange()
    $('keyField').placeholder = stored ? 'Ключ сохранён на устройстве' : session ? 'Ключ подключён на этот сеанс' : 'Необязательно'
    $('keyState').dataset.state = different ? 'error' : 'neutral'
    $('keyField').setAttribute('aria-invalid', String(different))
    $('keyState').textContent = different
      ? 'Ключ введён для другого адреса. Очистите поле или вернитесь к прежнему адресу.'
      : forget ? 'Ключ будет удалён после сохранения.'
      : typed ? (rememberChoice ? 'Новый ключ будет запомнен на устройстве.'
        : stored ? 'Новый ключ будет действовать до выхода. Прежний ключ останется на устройстве.'
          : 'Новый ключ будет действовать только до выхода.')
      : stored ? (session ? 'На устройстве есть сохранённый ключ. Для этого сеанса ключ подключён.' : 'Ключ сохранён на устройстве, но не подключён.')
      : session ? 'Ключ подключён только до выхода из приложения.' : 'Ключ не подключён.'
  }
  function keyChanged() {
    ++editVersion
    renderKeyState()
    setSaveState(hasKeyChange() ? 'Изменение ключа ждёт сохранения' : changed ? 'Несохранённые изменения' : 'Настройки сохранены',
      hasKeyChange() || changed ? 'pending' : 'saved')
  }
  function update() {
    invalidateModelProbe()
    const url = canonical($('address').value)
    const external = cloud({ endpoint: url })
    $('endpointKind').textContent = external ? 'Облако' : 'Локально / LAN'
    renderKeyState()
    $('teamSize').disabled = false
    $('temp').disabled = url === presets[3][1]
    $('budget').disabled = url !== presets[0][1]
    $('testResult').textContent = ''
    discovered = []
    renderModels()
    $('modelNote').textContent = ''
    const isNvidia = addingCustom && url === nvidia
    $('address').placeholder = addingCustom ? 'https://api.example.com/v1' : ''
    $('modelId').placeholder = isNvidia ? 'nvidia/nemotron-3-nano-30b-a3b' : ''
    $('providerModelHelp').hidden = !addingCustom
    $('nvidiaModels').hidden = !isNvidia
    $('providerModelHint').textContent = !addingCustom ? '' : isNvidia
      ? 'Скопируйте точный ID из каталога NVIDIA и вставьте в поле «Модель». Введите ключ, нажмите «Готово», затем проверьте подключение.'
      : 'Возьмите точный ID из документации провайдера и вставьте в поле «Модель». Введите ключ, нажмите «Готово», затем проверьте подключение.'
    $('connectionNote').textContent = addingCustom
      ? 'При сохранении EarCode запросит список моделей с вашим ключом. Код и история не отправляются без отдельного согласия.'
      : customCloud(url)
        ? 'Выберите «Свой провайдер», чтобы сохранить этот HTTPS-адрес.'
        : external
          ? 'Проверка отправит ключ провайдеру. История и файлы отправляются только после отдельного подтверждения.'
          : ''
    modal
      .querySelectorAll('[data-provider]')
      .forEach((b, i) =>
        b.setAttribute(
          'aria-pressed',
          String(i === 8 ? addingCustom && url === nvidia
            : i === 7 ? addingCustom && url !== nvidia
            : i === 6 ? !addingCustom && !external && !presets.slice(0, 6).some((p) => p[1] === url)
            : !addingCustom && presets[i][1] === url),
        ),
      )
  }
  $('nvidiaModels').onclick = (event) => {
    const native = window.webkit?.messageHandlers?.earai
    if (!native) return
    event.preventDefault()
    if (event.isTrusted) native.postMessage('openNvidiaModels')
  }
  $('unlockProvider').onclick = safe(async () => {
    const url = canonical($('address').value)
    const button = $('unlockProvider')
    button.disabled = true
    try {
      const profile = await api('unlock_provider', { endpoint: url })
      Object.assign(state, profile)
      if (!button.isConnected || canonical($('address').value) !== url || forget || $('keyField').value) return
      update()
      $('testResult').textContent = 'Ключ подключён до выхода из EarCode.'
    } finally {
      button.disabled = false
    }
  })
  $('forgetKey').onclick = () => {
    forget = true
    rememberChoice = false
    invalidateModelProbe()
    keyChanged()
  }
  $('keyDiscard').onclick = () => {
    $('keyField').value = ''
    forget = rememberChoice = false
    keyEndpoint = null
    invalidateModelProbe()
    keyChanged()
    if (changed) scheduleAutosave()
  }
  $('rememberKey').onchange = () => {
    rememberChoice = $('rememberKey').checked
    keyChanged()
  }
  let loadTimer
  $('address').oninput = () => {
    forget = rememberChoice = false
    modelDirty = false
    ctxDirty = false
    update()
    clearTimeout(loadTimer)
    if (!cloud({ endpoint: $('address').value }))
      loadTimer = setTimeout(() => safe(() => loadModels(false))(), 800)
  }
  $('keyField').oninput = () => {
    if (!$('keyField').value) {
      keyEndpoint = null
      rememberChoice = false
    } else if (keyEndpoint === null) keyEndpoint = canonical($('address').value)
    forget = false
    invalidateModelProbe()
    discovered = []
    $('modelNote').textContent = ''
    $('ctxHint').textContent = ctxDirty ? 'Ручной лимит' : ''
    $('ctxAuto').setAttribute('aria-pressed', String(!ctxDirty))
    renderModels()
    clearTimeout(loadTimer)
    keyChanged()
  }
  for (const b of modal.querySelectorAll('[data-provider]'))
    b.onclick = () => {
      clearTimeout(loadTimer)
      forget = rememberChoice = false
      const index = +b.dataset.provider
      const [, presetURL, model] = presets[index]
      const existing = $('address').value
      const existingModel = $('modelId').value
      addingCustom = index >= 7
      const url = index === 7
        ? (customCloud(existing) ? existing : '')
        : presetURL || 'http://127.0.0.1:8000/v1'
      $('address').value = url
      const saved = state.providers?.find((p) => p.endpoint === canonical(url))
      ctxDirty = url === s.endpoint && s.context_auto === false
      modelDirty = !!saved
      $('modelId').value = saved?.model || (s.endpoint === url ? s.model : addingCustom && url && canonical(existing) === canonical(url) ? existingModel : model)
      update()
      scheduleAutosave()
      if (index === 8) $('modelId').focus()
      else if (!presetURL) $('address').focus()
    }
  let discovered = []
  const fmtCtx = (n) => n.toLocaleString('ru-RU')
  function useLimit(n) {
    const limit = Math.min(n, 2097152)
    $('ctx').value = limit
    if (+$('limit').value >= limit) $('limit').value = Math.min(16384, Math.floor(limit / 2))
    showBudget()
  }
  $('ctxAuto').onclick = safe(async () => {
    ctxDirty = false
    $('ctxAuto').setAttribute('aria-pressed', 'true')
    applyModelContext($('modelId').value.trim(), 'Авто по провайдеру')
    await loadModels(true)
    scheduleAutosave()
  })
  function applyModelContext(id, source) {
    $('ctxAuto').setAttribute('aria-pressed', String(!ctxDirty))
    if (ctxDirty) return
    const info = discovered.find((m) => m.id === id)
    const hint = $('ctxHint')
    if (info?.context && info.context >= 1024) {
      useLimit(info.context)
      if (info.source === 'estimate') source = 'Оценка по модели'
      if (info.source === 'runtime') source = 'Выделено сервером'
      if (hint) hint.textContent = `${source} · ${fmtCtx(info.context)}` + (info.trained ? ` · Обучение · ${fmtCtx(info.trained)}` : '')
    } else {
      hint.textContent = 'Сервер не сообщил размер окна'
    }
  }
  function showModelList(open) {
    $('modelList').hidden = !open
    $('modelId').setAttribute('aria-expanded', String(open))
    $('modelId').removeAttribute('aria-activedescendant')
    $('modelList').querySelector('[aria-selected="true"]')?.setAttribute('aria-selected', 'false')
  }
  function renderModels(filter) {
    const box = $('modelList')
    if (!box) return
    const q = (filter ?? $('modelId').value).trim().toLowerCase()
    const hits = discovered.filter((m) => !q || m.id.toLowerCase().includes(q))
    showModelList(!!discovered.length)
    box.innerHTML =
      hits
        .slice(0, 100)
        .map(
          (m, i) =>
            `<button type="button" tabindex="-1" role="option" id="prefModel${i}" aria-selected="false" class="modelRow" data-model="${esc(m.id)}"><span>${esc(m.id)}</span>${m.context ? `<small>${fmtCtx(m.context)}</small>` : ''}</button>`,
        )
        .join('') +
      (hits.length > 100
        ? `<div class="modelMore">Показано 100 из ${hits.length} — уточните запрос</div>`
        : '') +
      (!hits.length && discovered.length ? '<div class="modelMore">Ничего не найдено</div>' : '')
    box.querySelectorAll('[data-model]').forEach((b) => {
      b.onclick = () => {
        invalidateModelProbe()
        $('modelId').value = b.dataset.model
        modelDirty = true
        ctxDirty = false
        applyModelContext(b.dataset.model, 'Авто по провайдеру')
        scheduleAutosave()
        $('modelId').focus({ preventScroll: true })
        showModelList(false)
      }
    })
  }
  $('ctx').addEventListener('input', () => {
    ctxDirty = true
    $('ctxAuto').setAttribute('aria-pressed', 'false')
    $('ctxHint').textContent = 'Ручной лимит'
  })
  $('modelId').addEventListener('input', () => {
    invalidateModelProbe()
    modelDirty = true
    ctxDirty = false
    applyModelContext($('modelId').value.trim(), 'Авто по провайдеру')
    renderModels()
  })
  $('modelId').addEventListener('focus', () => renderModels(''))
  $('modelId').addEventListener('click', () => {
    if ($('modelList').hidden) renderModels('')
  })
  $('modelId').addEventListener('keydown', (e) => {
    if (e.isComposing) return
    const box = $('modelList')
    if (e.key === 'Tab') return showModelList(false)
    if (!box.hidden && e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      return showModelList(false)
    }
    if (e.key === 'ArrowUp' || e.key === 'ArrowDown') {
      if (!discovered.length) return
      e.preventDefault()
      if (box.hidden) renderModels('')
      const options = Array.from(box.querySelectorAll('[role="option"]'))
      if (!options.length) return
      const current = options.findIndex((b) => b.getAttribute('aria-selected') === 'true')
      const next = e.key === 'ArrowDown' ? (current + 1) % options.length
        : current <= 0 ? options.length - 1 : current - 1
      if (current >= 0) options[current].setAttribute('aria-selected', 'false')
      options[next].setAttribute('aria-selected', 'true')
      $('modelId').setAttribute('aria-activedescendant', options[next].id)
      options[next].scrollIntoView({block: 'nearest'})
    } else if (!box.hidden && e.key === 'Enter') {
      const selected = box.querySelector('[aria-selected="true"]')
      if (!selected) return
      e.preventDefault()
      selected.click()
    }
  })
  const test = modal.querySelector('[data-do="test"]')
  async function loadModels(announce = true) {
    if (!modal.open || (!announce && manualModelsAttempt)) return
    const modelField = $('modelId')
    const n = ++modelsAttempt, ep = $('address').value, model = modelField.value.trim()
    if ((addingCustom && canonical(ep) !== state.settings.endpoint) || (customCloud(ep) && !state.settings.custom_provider)) {
      if (announce) $('testResult').textContent = 'Сначала сохраните нового провайдера, затем проверьте подключение.'
      return
    }
    const isCurrent = () =>
      n === modelsAttempt && modal.open && $('modelId') === modelField &&
      $('address')?.value === ep && modelField.value.trim() === model
    if (announce) {
      manualModelsAttempt = n
      $('testResult').textContent = 'Проверяю…'
    }
    let result
    try {
      result = await api('status', { endpoint: ep, model, ...credentials() })
    } catch (e) {
      if (announce && isCurrent()) {
        $('testResult').textContent = ''
        throw e
      }
      return
    } finally {
      if (manualModelsAttempt === n) manualModelsAttempt = 0
    }
    if (!isCurrent()) return
    discovered = (result.model_info || result.models.map((id) => ({ id }))).map((m) => ({
      id: m.id,
      context: m.context || (m.id === model ? result.context : null),
      source: m.source || result.source,
      trained: m.trained || (m.id === model ? result.trained : null),
    }))
    renderModels()
    if (!announce && document.activeElement !== $('modelId')) showModelList(false)
    if (result.manual) {
      $('testResult').textContent =
        'Сервер не поддерживает список моделей. Укажите модель вручную и отправьте запрос.'
      return
    }
    if (announce)
      $('testResult').textContent = result.online
        ? `Сервер подключён · Моделей: ${discovered.length}`
        : result.message
    if (!result.online) return
    if (discovered.some((m) => m.id === $('modelId').value)) {
      $('modelNote').textContent = ''
    } else if (!modelDirty && discovered.length) {
      // Fresh endpoint, user has not typed a model: default to the
      // provider's first model instead of saving a stale ID.
      $('modelId').value = discovered[0].id
      $('modelNote').textContent = ''
    } else {
      $('modelNote').textContent =
        'Текущая модель не найдена у провайдера — выберите из списка или укажите вручную'
    }
    applyModelContext(modelField.value, 'Авто по провайдеру')
    if (!ctxDirty && modelField.value.trim() === model && result.context >= 1024) {
      useLimit(result.context)
      if (result.source !== 'estimate') $('ctxHint').textContent = `Выделено сервером · ${fmtCtx(result.context)}` + (result.trained ? ` · Обучение · ${fmtCtx(result.trained)}` : '')
    }
  }
  test.onclick = (e) => {
    e.stopPropagation()
    clearTimeout(loadTimer)
    safe(() => loadModels(true))()
  }
  if ($('savedProviders'))
    $('savedProviders').onchange = () => {
      const p = state.providers[$('savedProviders').value]
      if (!p) return
      clearTimeout(loadTimer)
      forget = rememberChoice = false
      $('address').value = p.endpoint
      addingCustom = customCloud(p.endpoint)
      $('modelId').value = p.model
      modelDirty = true
      ctxDirty = p.endpoint === s.endpoint && s.context_auto === false
      update()
      scheduleAutosave()
      if (!cloud(p)) safe(() => loadModels(false))()
    }
  $('restoreSettings').onclick = safe(async () => {
    if (!canReload() || changed || hasKeyChange() || autosaveBusy) throw Error('Сначала сохраните файлы, черновики и настройки.')
    await api('restore_settings')
    location.reload()
  })
  let latest
  $('updateCheck').onclick = safe(async () => {
    $('updateInstall').hidden = true
    if (!state.forced_channel && $('updateChannel').value !== (s.update_channel || '')) throw Error('Сначала сохраните канал обновлений.')
    $('updateResult').textContent = 'Проверяю обновления…'
    const r = await api('update_check')
    if (r.error) {
      $('updateResult').textContent = r.error
      return
    }
    latest = r.latest
    $('updateInstall').hidden = !r.update || !r.installable
    $('updateResult').textContent = r.disabled
      ? 'Проверка обновлений отключена'
      : r.update
        ? `Доступна версия ${r.latest} (текущая ${r.current})`
        : `Установлена актуальная версия ${r.current}`
  })
  $('updateInstall').onclick = safe(async () => {
    if (!canReload() || changed || hasKeyChange() || autosaveBusy) throw Error('Сначала сохраните файлы, черновики и настройки.')
    $('updateResult').textContent = 'Скачиваю обновление и проверяю контрольную сумму…'
    const r = await api('update_install', { latest })
    $('updateResult').textContent = r.message || 'Обновлено'
    $('updateInstall').hidden = true
    const pill = document.querySelector('#updatePill')
    if (pill) {
      pill.hidden = true
      pill.classList.remove('hasUpdate')
    }
  })
  modal.addEventListener('close', () => {
    events.abort()
    onDraft(false)
    bridge = null
    ++modelsAttempt
    clearTimeout(loadTimer)
    clearTimeout(autosaveTimer)
    clearTimeout(timer)
    ++lookup
    body.querySelector('#keyField').value = ''
    if (modal.getAttribute('aria-labelledby') === heading.id) modal.removeAttribute('aria-labelledby')
  }, { once: true, signal: events.signal })
  setSaveState('Настройки сохранены', 'saved')
  update()
  if (!cloud(s) && initial === 0) safe(() => loadModels(false))()
  selectTab(initial, true)
}
export function applyFont() {
  const px = Number(localStorage.getItem('earai.font'))
  if (px >= 12 && px <= 20) document.documentElement.style.setProperty('--editorFont', px + 'px')
}
