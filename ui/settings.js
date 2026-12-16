import { esc, icon } from './render.js'

const presets = [
  ['Qwen4', 'http://127.0.0.1:8080/v1', 'qwen4-35b'],
  ['LM Studio', 'http://127.0.0.1:1234/v1', ''],
  ['Ollama', 'http://127.0.0.1:11434/v1', ''],
  ['OpenAI', 'https://api.openai.com/v1', ''],
  ['Gemini', 'https://generativelanguage.googleapis.com/v1beta/openai', ''],
  ['OpenRouter', 'https://openrouter.ai/api/v1', ''],
  ['Свой сервер', '', ''],
]
function canonical(value) {
  try {
    return new URL(value).href.replace(/\/+$/, '')
  } catch {
    return ''
  }
}
export const cloud = (s) => presets.slice(3, 6).some(([, url]) => url === canonical(s.endpoint))
export const supportsEffort = (s) =>
  s.endpoint === presets[5][1] || (s.endpoint === presets[3][1] && /^(o1|o3|o4|gpt-5)/.test(s.model))
export const provider = (s) => presets.find((p) => p[1] === s.endpoint)?.[0] || 'LAN'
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
const toggle = (k, v, name, detail) =>
  `<label class="optionRow"><span>${name}<small>${detail}</small></span><input type="checkbox" role="switch" id="${k}" ${v ? 'checked' : ''}></label>`
export function preferences({
  state,
  dialog,
  bottom,
  api,
  save,
  check,
  copy,
  safe,
  canReload,
  loadChat,
  team,
  setTeam,
  initial = 0,
}) {
  const s = state.settings
  const modal = document.querySelector('#modal')
  const $ = (id) => modal.querySelector('#' + id)
  let lastSavedJson = null
  let autosaveTimer = null
  let autosaveBusy = false
  function setSaveState(text) {
    const el = $('autosaveState')
    if (el) el.textContent = text
  }
  function collectSettings() {
    const next = {
      language: $('language').value,
      update_channel: state.forced_channel ? s.update_channel : $('updateChannel').value || null,
      endpoint: $('address').value.trim(),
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
  async function autosaveNow(includeKey = false, strict = false) {
    clearTimeout(autosaveTimer)
    while (autosaveBusy) await new Promise((r) => setTimeout(r, 50))
    let next
    try {
      next = collectSettings()
    } catch (e) {
      if (strict) throw e
      setSaveState(e.message)
      return false
    }
    const snap = JSON.stringify(next)
    if (snap === lastSavedJson && !includeKey) return true
    const reload = s.language !== next.language
    if (reload && !canReload()) {
      const msg = 'Сохраните правки и отправьте или очистите черновики перед сменой языка.'
      $('language').value = s.language
      if (strict) throw Error(msg)
      setSaveState(msg)
      return false
    }
    autosaveBusy = true
    setSaveState('Сохранение…')
    try {
      await save(
        next,
        includeKey
          ? { ...credentials(), remember_key: !$('rememberKey').disabled && $('rememberKey').checked }
          : {},
      )
      lastSavedJson = snap
      setTeam(+$('teamSize').value)
      try {
        localStorage.setItem('earai.font', $('fontSize').value)
      } catch {}
      applyFont()
      setSaveState('Сохранено')
      if (reload) location.reload()
      return true
    } catch (e) {
      setSaveState(e.message || 'Не удалось сохранить')
      return false
    } finally {
      autosaveBusy = false
    }
  }
  function scheduleAutosave(includeKey = false) {
    clearTimeout(autosaveTimer)
    autosaveTimer = setTimeout(() => autosaveNow(includeKey), 600)
  }
  dialog(
    'Настройки',
    `<div id="preferences">
    <nav><strong class="prefBrand">EARAI <small>${esc(state.version)}</small></strong>${tabs.map(([ic, title], i) => `<button type="button" data-section="${i}">${icon(ic, 16)}${title}</button>`).join('')}<div id="autosaveState" class="hint" role="status"></div></nav>
    <div class="prefPages">
      <section>
        <div class="prefTitle"><h3>Подключение</h3><span id="endpointKind"></span></div>
        <div class="providers">${presets.map(([name], i) => `<button type="button" data-provider="${i}">${name}</button>`).join('')}</div>
        ${state.providers?.length ? `<label for="savedProviders">Сохранённые подключения</label><select id="savedProviders"><option value="">Выбрать подключение</option>${state.providers.map((p, i) => `<option value="${i}">${esc(p.model)} · ${esc(p.endpoint)}</option>`).join('')}</select>` : ''}
        <label for="address">API URL</label><input id="address" spellcheck="false" value="${esc(s.endpoint)}" required>
        <label for="keyField">API key</label>
        <div class="line"><input id="keyField" type="password" autocomplete="new-password" spellcheck="false" maxlength="4096"><button type="button" class="secondary" id="forgetKey">Забыть</button></div>
        <div class="unlockRow" hidden id="lockedKey"><span>Ключ сохранён. Откройте его один раз на этот сеанс.</span><button type="button" class="secondary" id="unlockProvider">Подключить ключ</button></div>
        ${toggle('rememberKey', false, 'Сохранить ключ на устройстве', 'macOS Keychain · Linux Secret Service')}
        <label for="modelId">Модель</label>
        <div class="line"><input id="modelId" autocomplete="off" spellcheck="false" value="${esc(s.model)}" required>
        <button type="button" data-do="test" class="secondary">Проверить</button></div>
        <div id="modelList" class="modelList" hidden></div>
        <small id="modelNote" role="status"></small>
        <p id="connectionNote"></p>
        <div class="hint" role="status" id="testResult"></div>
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
        <label for="themeChoice">Оформление</label><select id="themeChoice">${options(
          [
            ['light', 'Светлое'],
            ['dark', 'Тёмное'],
            ['system', 'Как в системе'],
          ],
          s.theme,
        )}</select>
        <label for="fontSize">Размер шрифта редактора</label>
        <select id="fontSize">${options(
          [12, 13, 14, 15, 16, 18, 20].map((x) => [x, x + ' px']),
          +(localStorage.getItem('earai.font') || 13),
        )}</select>
        <pre id="sample"><b>fn</b> main() {\n    println!("EARAI");\n}</pre>
      </section>
      <section hidden><h3>Генерация</h3>
        <div class="prefTitle"><b>Бюджет запроса</b><span id="windowStat"></span></div>
        <div class="windowBar"><i></i></div>
        <p>Контекст делят история, файлы и ответ. В режиме агента лимит шагов не применяется: агент работает до завершения задачи. У помощников отдельные вызовы.</p>
        <div class="prefGrid"><div><label for="limit">Лимит ответа</label><input id="limit" type="number" min="256" max="16384" value="${s.max_tokens}" required></div>
        
        <div><label for="ctx">Окно контекста</label><input id="ctx" type="number" min="1024" max="2097152" value="${s.context_limit}" required><small id="ctxHint"></small></div>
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
        <p>Локальный API для клиентов с поддержкой OpenAI Chat Completions. Только текст. Без доступа к файлам, браузеру и командам EARAI.</p>
        <p id="apiState"></p><div id="apiDetails" hidden>
        <label>Base URL</label><input readonly id="apiUrl">
        <label>Model ID</label><input readonly id="apiModel" value="${esc(s.model)}">
        <p>Ключ даёт доступ к вычислениям локальной модели. Не пересылайте его.</p>
        <button class="secondary" id="copyBridge" type="button">${icon('Copy', 15)}Скопировать ключ</button></div>
        <button class="secondary" id="bridgeSwitch" type="button"></button>
        <p>Изменения доступа применяются сразу. Доступ прекращается при смене модели, проекта или перезапуске.</p>
      </section>
      <section hidden>
        <h3>Обновления и восстановление</h3>
        <div class="prefTitle"><b>EARAI</b><span>${esc(state.version)}</span></div>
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
    </div></div>${bottom('Готово')}`,
    async () => {
      if (await autosaveNow(true, true)) {
        modal.close()
        await check()
      }
    },
  )
  let forget = false,
    bridge = null,
    lookup = 0
  const sections = Array.from(modal.querySelectorAll('.prefPages section'))
  const nav = Array.from(modal.querySelectorAll('[data-section]'))
  function credentials() {
    return $('keyField').value ? { api_key: $('keyField').value } : forget ? { forget_key: true } : {}
  }
  try {
    lastSavedJson = JSON.stringify(collectSettings())
  } catch {}
  modal.addEventListener('input', (e) => {
    if (e.target.id === 'modelId' || e.target.id === 'keyField') return
    scheduleAutosave()
  })
  modal.addEventListener('change', (e) => {
    if (e.target.id === 'keyField') scheduleAutosave(true)
    else scheduleAutosave()
  })
  const memory = async () => {
    const n = ++lookup
    const rows = await api('memory', { query: $('recallQuery').value })
    if (n !== lookup || !$('memoryRows')) return
    $('memoryRows').innerHTML =
      rows
        .map(
          (r) =>
            `<button type="button" data-recall="${esc(r.id)}"><b>${esc(r.title)}</b><small>${esc(r.text)}</small></button>`,
        )
        .join('') || '<p>Нет записей</p>'
    for (const b of $('memoryRows').children)
      if (b.dataset.recall)
        b.onclick = safe(async () => {
          modal.close()
          await loadChat(b.dataset.recall)
        })
  }
  let timer
  $('recallQuery').oninput = () => {
    clearTimeout(timer)
    timer = setTimeout(() => {
      if ($('recallQuery')) safe(memory)()
    }, 200)
  }
  $('recallQuery').onkeydown = (e) => {
    if (e.key === 'Enter') e.preventDefault()
  }
  async function integration(action) {
    const data = await api('bridge', { action })
    if (!$('bridgeSwitch')) return
    bridge = data.key
    $('bridgeSwitch').disabled = cloud(s)
    $('bridgeSwitch').textContent = bridge ? 'Отозвать доступ' : 'Включить локальный API'
    $('apiState').textContent = cloud(s)
      ? 'Сначала сохраните локальную модель.'
      : bridge
        ? 'API включён'
        : 'API выключен'
    $('apiDetails').hidden = !bridge
    $('apiUrl').value = data.url
  }
  $('bridgeSwitch').onclick = safe(() => integration(bridge ? 'disable' : 'enable'))
  $('copyBridge').onclick = safe(() => copy(bridge))
  const selectTab = (i) => {
    sections.forEach((section, j) => {
      section.hidden = i !== j
      nav[j].setAttribute('aria-selected', String(i === j))
    })
    modal.querySelector('.prefPages').scrollTop = 0
    nav[i].scrollIntoView({ block: 'nearest', inline: 'nearest' })
    if (i === 3) safe(memory)()
    if (i === 5) safe(() => integration('status'))()
  }
  nav.forEach((b, i) => (b.onclick = () => selectTab(i)))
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
  let modelsAttempt = 0
  function update() {
    const url = canonical($('address').value)
    const row = state.providers?.find((p) => p.endpoint === url)
    const saved = (row?.remember || row?.has_key || (url === s.endpoint && state.has_key)) && !forget
    const external = cloud({ endpoint: url })
    $('endpointKind').textContent = external ? 'Облако' : 'Локально / LAN'
    $('rememberKey').checked = (!row || !!row.remember) && !forget
    $('rememberKey').disabled = !saved || !!row?.remember
    $('keyField').value = ''
    const locked = row?.remember && !row.has_key && !forget && !(url === s.endpoint && state.has_key)
    $('lockedKey').hidden = !locked
    $('keyField').placeholder = locked ? 'Ключ на один сеанс' : saved ? '••••••••' : external ? 'API key' : 'Необязательно'
    $('forgetKey').hidden = !saved
    $('teamSize').disabled = false
    $('temp').disabled = url === presets[3][1]
    $('budget').disabled = url !== presets[0][1]
    $('testResult').textContent = ''
    discovered = []
    renderModels()
    $('modelNote').textContent = ''
    $('connectionNote').textContent = external
      ? 'Проверка отправит ключ провайдеру. История и файлы отправляются только после отдельного подтверждения.'
      : 'Без сохранения ключ действует до выхода.'
    modal
      .querySelectorAll('[data-provider]')
      .forEach((b, i) =>
        b.setAttribute(
          'aria-pressed',
          String(presets[i][1] === url || (i === 6 && !presets.some((p) => p[1] === url))),
        ),
      )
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
      $('testResult').textContent = 'Ключ подключён до выхода из EARAI.'
    } finally {
      button.disabled = false
    }
  })
  $('forgetKey').onclick = () => {
    forget = true
    update()
  }
  let loadTimer
  $('address').oninput = () => {
    forget = false
    modelDirty = false
    ctxDirty = false
    update()
    clearTimeout(loadTimer)
    if (!cloud({ endpoint: $('address').value }))
      loadTimer = setTimeout(() => safe(() => loadModels(false))(), 800)
  }
  $('keyField').oninput = () => {
    if (!$('keyField').value) {
      forget = false
      update()
      return
    }
    if ($('rememberKey').disabled) $('rememberKey').checked = false
    $('lockedKey').hidden = true
    $('rememberKey').disabled = false
    forget = false
    ++modelsAttempt
    clearTimeout(loadTimer)
    $('testResult').textContent = ''
  }
  for (const b of modal.querySelectorAll('[data-provider]'))
    b.onclick = () => {
      clearTimeout(loadTimer)
      forget = false
      const [, url, model] = presets[+b.dataset.provider]
      $('address').value = url || 'http://127.0.0.1:8000/v1'
      const saved = state.providers?.find((p) => p.endpoint === url)
      ctxDirty = url === s.endpoint
      modelDirty = !!saved
      $('modelId').value = saved?.model || (s.endpoint === url ? s.model : model)
      update()
      if (!url) $('address').focus()
    }
  let discovered = []
  let modelDirty = true
  let ctxDirty = true
  const fmtCtx = (n) => (n >= 1024 ? `${Math.round(n / 1024)}K` : `${n}`)
  function applyModelContext(id, source) {
    if (ctxDirty) return
    const info = discovered.find((m) => m.id === id)
    const hint = $('ctxHint')
    if (info?.context && info.context >= 1024) {
      $('ctx').value = Math.min(info.context, 2097152)
      showBudget()
      if (hint) hint.textContent = `${source}: ${fmtCtx(info.context)}`
    }
  }
  function renderModels(filter) {
    const box = $('modelList')
    if (!box) return
    const q = (filter ?? $('modelId').value).trim().toLowerCase()
    const hits = discovered.filter((m) => !q || m.id.toLowerCase().includes(q))
    box.hidden = !discovered.length
    box.innerHTML =
      hits
        .slice(0, 100)
        .map(
          (m) =>
            `<button type="button" tabindex="-1" class="modelRow" data-model="${esc(m.id)}"><span>${esc(m.id)}</span>${m.context ? `<small>${fmtCtx(m.context)}</small>` : ''}</button>`,
        )
        .join('') +
      (hits.length > 100
        ? `<div class="modelMore">Показано 100 из ${hits.length} — уточните запрос</div>`
        : '') +
      (!hits.length && discovered.length ? '<div class="modelMore">Ничего не найдено</div>' : '')
    box.querySelectorAll('[data-model]').forEach((b) => {
      b.onclick = () => {
        $('modelId').value = b.dataset.model
        box.hidden = true
        modelDirty = true
        ctxDirty = false
        applyModelContext(b.dataset.model, 'Авто по провайдеру')
        $('modelId').focus()
      }
    })
  }
  $('ctx').addEventListener('input', () => {
    ctxDirty = true
  })
  $('modelId').addEventListener('input', () => {
    modelDirty = true
    renderModels()
  })
  $('modelId').addEventListener('focus', () => renderModels(''))
  $('modelId').addEventListener('keydown', (e) => {
    if (e.key === 'Escape') $('modelList').hidden = true
  })
  const test = modal.querySelector('[data-do="test"]')
  async function loadModels(announce = true) {
    if (!modal.open) return
    // Silent auto-loads must not invalidate an in-flight explicit
    // Test-button load: only announced loads advance the counter.
    const n = announce ? ++modelsAttempt : modelsAttempt,
      ep = $('address').value
    if (announce) $('testResult').textContent = 'Проверяю…'
    let result
    try {
      result = await api('status', { endpoint: ep, model: $('modelId').value.trim(), ...credentials() })
    } catch (e) {
      if (announce) {
        $('testResult').textContent = ''
        throw e
      }
      return
    }
    if (!modal.open || $('address')?.value !== ep) return
    discovered = (result.model_info || result.models.map((id) => ({ id }))).map((m) => ({
      id: m.id,
      context: m.context || null,
    }))
    renderModels()
    if (!announce && document.activeElement !== $('modelId')) $('modelList').hidden = true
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
    applyModelContext($('modelId').value, 'Авто по провайдеру')
    if (!ctxDirty && result.context >= 1024) {
      $('ctx').value = Math.min(result.context, 2097152)
      showBudget()
      $('ctxHint').textContent = `Авто по серверу: ${fmtCtx(result.context)}`
    }
    if (discovered.some((m) => m.id === $('modelId').value)) {
      $('modelNote').textContent = ''
    } else if (!modelDirty && discovered.length) {
      // Fresh endpoint, user has not typed a model: default to the
      // provider's first model instead of saving a stale ID.
      $('modelId').value = discovered[0].id
      applyModelContext($('modelId').value, 'Авто по провайдеру')
      $('modelNote').textContent = ''
    } else {
      $('modelNote').textContent =
        'Текущая модель не найдена у провайдера — выберите из списка или укажите вручную'
    }
  }
  test.onclick = safe((e) => {
    e.stopPropagation()
    return loadModels(true)
  })
  if ($('savedProviders'))
    $('savedProviders').onchange = () => {
      const p = state.providers[$('savedProviders').value]
      if (!p) return
      clearTimeout(loadTimer)
      forget = false
      $('address').value = p.endpoint
      $('modelId').value = p.model
      modelDirty = true
      ctxDirty = p.endpoint === s.endpoint
      update()
      if (!cloud(p)) safe(() => loadModels(false))()
    }
  $('restoreSettings').onclick = safe(async () => {
    if (!canReload()) throw Error('Сначала сохраните файлы и черновики.')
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
    if (!canReload() || changed) throw Error('Сначала сохраните файлы, черновики и настройки.')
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
  modal.addEventListener(
    'close',
    () => {
      bridge = null
      ++modelsAttempt
      clearTimeout(loadTimer)
      if ($('keyField')) $('keyField').value = ''
    },
    { once: true },
  )
  let changed = false
  $('preferences').addEventListener('input', (e) => {
    if (e.target.id !== 'recallQuery') changed = true
  })
  $('preferences').addEventListener('click', (e) => {
    if (e.target.closest('[data-provider],[data-model],#forgetKey')) changed = true
  })
  update()
  if (!cloud(s) && initial === 0) safe(() => loadModels(false))()
  selectTab(initial)
}
export function applyFont() {
  const px = Number(localStorage.getItem('earai.font'))
  if (px >= 12 && px <= 20) document.documentElement.style.setProperty('--editorFont', px + 'px')
}
