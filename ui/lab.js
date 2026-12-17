import { esc, icon } from './render.js'
const runtimeName = { python: 'Python 3.12', node: 'Node.js 22', rust: 'Rust' }
const previous = new Map()
export function guide({ dialog, state }) {
  const link = (action, ic, title, meta) =>
    `<button type="button" data-do="${action}">${icon(ic, 18)}<div><b>${title}</b><small>${meta}</small></div>${icon('ChevronRight', 15)}</button>`
  dialog(
    'EarCode ' + state.version,
    `<div class="labLinks">
 ${link('doctor', 'ShieldCheck', 'Диагностика', 'Проверить браузер и окружения')}
 ${link('private', 'LockKeyhole', state.private ? 'Завершить временный сеанс' : 'Временный чат', 'Без сохранения истории на диск')}
 ${link('lab', 'FlaskConical', 'Лаборатория', 'Проверяйте код в отдельной среде')}
 ${link('reviewers', 'UsersRound', 'Агенты', 'Назначьте рецензентов для сложных задач')}
 ${link('recall', 'History', 'Память', 'Найдите прошлые решения проекта')}
 ${link('integrations', 'Boxes', 'Интеграции', 'Подключите приложения к локальной модели')}
 ${link('settings', 'Settings', 'Настройки', 'Выберите провайдера и язык')}
 </div>`,
  )
}
function status(result, human = false) {
  const passed = result.evidence?.passed || 0
  const count = result.evidence?.discovered
  const incomplete = result.evidence?.suite && (passed === 0 || (count != null && count !== passed))
  const label = result.exit
    ? (human ? 'Ошибка · код ' : 'Exit ') + result.exit
    : incomplete
      ? 'Неполный отчёт'
      : passed
        ? 'Тестов пройдено · ' + passed
        : 'Exit 0'
  return `<strong class="${result.exit ? 'labError' : incomplete || !passed ? '' : 'labOK'}">${label}</strong>`
}
function log(label, result) {
  const raw = result.output.trim()
  const summary = result.evidence?.harness ? raw.replace(/\n?EARAI_HARNESS [^\n]+$/, '').trim() : raw
  const diagnostic = raw !== summary ? `<details><summary>Отчёт запуска</summary><pre tabindex="0">${esc(raw)}</pre></details>` : ''
  return `<section><div>${label}<span>${result.ms} ms</span></div>${status(result,true)}<pre tabindex="0">${esc(summary || 'Нет вывода')}</pre>${diagnostic}</section>`
}
export async function openLab({ id, runScope, state, api, dialog, safe, saveSettings, modal, reviewChanged }) {
  // This dialog can outlive the selected chat or its stream.
  const scope = { ...runScope, id, root: state.root, private: state.private === true }
  const key = scope.root + '|' + id
  const $ = (s) => modal.querySelector(s)
  const target = () =>
    Array.from(document.querySelectorAll('.labCompare'))
      .find((el) => el.dataset.value === id)
      ?.closest('.review')
  const prev = previous.get(key)
  let receiptForView = null
  // WebKit does not focus a button on mouse click; remember the actual Lab opener.
  target()?.querySelector('.labCompare').focus({ preventScroll: true })
  dialog(
    id ? 'Проверить до применения' : 'Лаборатория',
    `<div id="lab">
  <div class="labProject">${icon('FolderClosed', 15)} <b>${esc(state.root.split('/').pop())}</b><span>${id ? 'Сравнение двух копий' : 'Копия сохранённых файлов'}</span></div>
  <div id="labEngines"></div>
  <div class="labLimits"></div>
  <div id="labLocal" hidden>
    <div><b>Локальная песочница</b><span id="labTime" role="status"></span></div>
    <small>Команды работают в отдельной копии. Изменения в ней удаляются после проверки. Доступа к сети и установке пакетов нет.</small>
  </div>
  <div id="depPanel" hidden></div>
  <div class="labLine">${icon('SquareTerminal', 17)}<input id="labCommand" spellcheck="false" aria-label="Команда" autocomplete="off" maxlength="4096" placeholder="Команда" required><button type="submit" id="labRun" class="solid" disabled>${id ? 'Сравнить' : 'Запустить'} ${icon('ArrowRight', 15)}</button><button hidden class="secondary" type="button" id="labStop">Остановить</button></div>
  <div id="labLogs" aria-live="polite"><p>Проверка окружения…</p></div>
  <div class="labRule" hidden><label><input type="checkbox" id="labRequire">Требовать пройденные тесты для правок агента</label><button type="button" id="labSample" disabled>Пример со скидкой →</button></div>
  <div class="labActions"><button type="button" class="secondary" id="labDefault" hidden>Использовать для агента</button><span id="labNote"></span><button type="button" data-do="close" class="secondary">${id ? 'К правке' : 'Закрыть'}</button></div>
 </div>`,
    run,
  )
  const panel = $('#lab'),
    input = $('#labCommand'),
    logs = $('#labLogs'),
    start = $('#labRun'),
    stop = $('#labStop'),
    use = $('#labDefault')
  const info = await api('lab_info')
  if (!panel.isConnected || !modal.open) return
  $('#labLocal').hidden = !info.local
  $('.labLimits').innerHTML = icon('ShieldCheck', 15) + (info.local
    ? ' macOS <i></i> Без сети <i></i> Временная копия <i></i> 120 s'
    : ' Docker <i></i> Без сети <i></i> <span id="labMem">1 GB</span> <i></i> 2 CPU <i></i> 120 s')
  const timer = $('#labTime')
  const pythonAvailable = info.images.some(i => i.key === 'python' && i.available)
  let running = null,
    active
  const def = state.settings.runtime === 'auto' ? info.auto : state.settings.runtime
  const requireTests = $('#labRequire'),
    example = $('#labSample')
  $('.labRule').hidden = !!id
  requireTests.checked = info.required
  requireTests.onchange = safe(async () => {
    try {
      await api('lab_require', { required: requireTests.checked })
    } catch (e) {
      requireTests.checked = !requireTests.checked
      throw e
    }
  })
  example.onclick = safe(() => run(null, true))
  $('#labEngines').innerHTML = info.images
    .map(
      (i) =>
        `<button type="button" data-runtime="${i.key}"><b>${info.local ? ({python:'Python 3',node:'Node.js',rust:'Rust'})[i.key] : runtimeName[i.key]}</b><small>${info.local ? (i.available ? 'Готово' : 'Недоступно') : esc(i.image)}</small></button>`,
    )
    .join('')
  const engines = Array.from(panel.querySelectorAll('[data-runtime]'))
  function draw(result) {
    logs.innerHTML = `<div class="labSplit">${result.before ? log('До правки', result.before) : ''}${log(result.before ? 'С правкой' : 'Результат', result.after)}</div>`
    $('#labNote').textContent =
      (result.status ? result.status + ' · ' : '') +
      result.image +
      ' · ' +
      result.files +
      ' ' +
      'файлов в копии'
  }
  const depPanel = $('#depPanel')
  function showDeps() {
    const deps = active.deps
    depPanel.hidden = info.local || !!id || (active.available && !deps)
    if (depPanel.hidden) return
    const pull = !active.available
    const prepared = deps?.ready
    const label = pull ? 'Загрузить образ' : prepared ? 'Зависимости готовы' : 'Подготовить зависимости'
    const detail = pull ? active.image : deps.error || deps.files.join(' · ')
    depPanel.innerHTML = `<span>${esc(detail)}</span>${deps?.error ? '' : prepared ? ' <b>' + label + '</b>' : '<button type="button" class="secondary">' + label + '</button>'}`
    const button = depPanel.querySelector('button')
    if (!button) return
    button.onclick = safe(async () => {
      if (running) return
      if (!button.dataset.armed) {
        button.dataset.armed = '1'
        depPanel.querySelector('span').textContent = pull
          ? 'Загрузить официальный образ через сеть?'
          : 'Загрузить пакеты из публичного реестра? Только файлы зависимостей попадут в отдельный контейнер. Тесты останутся без сети.'
        button.textContent = 'Загрузить'
        return
      }
      running = scope
      example.disabled = requireTests.disabled = input.disabled = button.disabled = true
      start.hidden = use.hidden = true
      stop.hidden = false
      engines.forEach((e) => (e.disabled = true))
      button.textContent = 'Загрузка…'
      $('#modalError').hidden = true
      try {
        await api(pull ? 'lab_pull' : 'lab_prepare', { runtime: active.key, ticket: deps?.ticket })
        const next = await api('lab_info')
        if (!panel.isConnected || !modal.open) return
        info.images = next.images
        const cmd = input.value
        select(active.key)
        input.value = cmd
      } finally {
        running = null
        example.disabled = requireTests.disabled = input.disabled = false
        start.hidden = false
        stop.hidden = true
        use.hidden = active.key === def || !active.available
        engines.forEach((e) => (e.disabled = false))
        showDeps()
      }
    })
  }
  function select(k) {
    active = info.images.find((i) => i.key === k)
    engines.forEach((el) => el.setAttribute('aria-pressed', el.dataset.runtime === k))
    input.value = active.command
    example.dataset.ready = '1'
    example.disabled = !pythonAvailable
    timer.textContent = active.available ? 'Можно запускать' : 'Нет среды'
    showDeps()
    if (!info.local) $('#labMem').textContent = k === 'rust' ? '2 GB' : '1 GB'
    start.disabled = !active.available
    use.hidden = !!id || k === def || !active.available
    $('#labNote').textContent = k === def ? 'Среда агента' : ''
    logs.innerHTML = active.available
      ? `<p>${id ? 'Одна команда выполнится на исходном коде и предложенной правке. Оригинал останется без изменений.' : 'Результаты видны только здесь. После запуска временные файлы удаляются. Зависимости из интернета не загружаются.'}</p>`
      : `<p>${esc(active.reason)}</p>`
  }
  engines.forEach((el) => (el.onclick = () => select(el.dataset.runtime)))
  select(id && info.required ? def : prev?.runtime || def)
  if (id && info.required) {
    input.readOnly = true
    engines.forEach((el) => (el.disabled = el.dataset.runtime !== def))
    $('#labNote').textContent = 'Обязательная проверка'
  }
  if (prev) {
    input.value = prev.command
    draw(prev)
    if (prev.cachedAt)
      logs.insertAdjacentHTML(
        'afterbegin',
        '<p class="labStale">Результат от ' +
          new Date(prev.cachedAt).toLocaleTimeString(document.documentElement.lang || 'ru', {
            hour: '2-digit',
            minute: '2-digit',
          }) +
          ' — файл проекта мог измениться</p>',
      )
  }
  input.oninput = () => {
    if (logs.querySelector('.labSplit')) {
      logs.replaceChildren()
      $('#labNote').textContent = ''
    }
  }
  use.onclick = safe(async () => {
    await saveSettings({ runtime: active.key })
    modal.close()
  })
  stop.onclick = () => {
    const request = running
    if (request) safe(async () => {
      try {
        await api('lab_stop', request)
      } catch (e) {
        if (running === request && panel.isConnected && modal.open) throw e
      }
    })()
  }
  modal.addEventListener(
    'close',
    () => {
      const request = running
      if (request) api('lab_stop', request).catch(() => {})
      const review = receiptForView
      // Closing Lab returns to the same decision. Never shift another chat or steal keyboard focus.
      if (review) requestAnimationFrame(() => {
        if (review.isConnected && target() === review && !modal.open)
          review.querySelector('.ledgerDecision').scrollIntoView({ block: 'nearest' })
      })
    },
    { once: true },
  )
  async function run(form, sample = false) {
    if (!active || running || (!sample && (start.disabled || !input.value.trim()))) return
    if (sample) select('python')
    if (!active.available) return
    const began = performance.now()
    const elapsed = () => ((performance.now() - began) / 1000).toFixed(1)
    const updateTime = () => { timer.textContent = 'Проверка · ' + elapsed() + ' s' }
    updateTime()
    const tick = setInterval(updateTime, 1000)
    example.disabled = requireTests.disabled = true
    const request = { ...scope, lab_run_id: crypto.randomUUID() }
    running = request
    start.hidden = true
    stop.hidden = false
    use.hidden = true
    input.disabled = true
    engines.forEach((el) => (el.disabled = true))
    $('#modalError').hidden = true
    logs.innerHTML = `<p class="labBusy">${id ? 'Проверяю обе копии…' : 'Команда выполняется…'}</p>`
    try {
      const result = await api('lab_run', { ...request, command: input.value, runtime: active.key, sample })
      if (sample) {
        if (panel.isConnected) {
          draw(result)
          $('#labNote').textContent = 'Пример со скидкой · price + discount → price − discount'
          logs.insertAdjacentHTML(
            'afterbegin',
            '<div class="sampleTitle">Пример · cart.py · $100 − $20 = $80</div>',
          )
        }
        return
      }
      if (previous.size >= 8) previous.delete(previous.keys().next().value)
      previous.set(key, { ...result, cachedAt: Date.now() })
      const review = target()
      if (review) {
        receiptForView = review
        const summary = review.querySelector('.labSummary')
        const rows = [
          ['Исходник', result.before],
          ['С правкой', result.after],
        ].filter(([, run]) => run)
        summary.innerHTML = `<dl class="ledgerResults">${rows.map(([label, run]) => `<div><dt>${label}</dt><dd>${status(run, true)}</dd></div>`).join('')}</dl><button data-do="revise" data-value="${esc(id)}">Отправить отчёт модели</button>`
        review.querySelector('.ledgerVerdict').textContent = result.allowed ? 'Можно применить' : 'Применение заблокировано'
        review.querySelector('[data-do=approve]').disabled = !result.allowed
        reviewChanged?.()
      }
      if (panel.isConnected) {
        draw(result)
        if (id && !result.allowed && result.after.exit === 0)
          $('#labNote').textContent =
            result.before?.evidence?.discovered > result.after.evidence?.discovered
              ? 'Тестов стало меньше. Проверьте набор тестов.'
              : result.status === 'PassedUntrusted' || result.status === 'Unsupported'
                ? 'Для этой правки нет независимой проверки. Запись заблокирована.'
                : result.status === 'Failed'
                  ? 'Независимая проверка не пройдена.'
                  : 'Нужен отчёт о пройденных тестах'
      }
    } catch (e) {
      logs.replaceChildren()
      if (panel.isConnected) throw e
    } finally {
      clearInterval(tick)
      timer.textContent = 'Время · ' + elapsed() + ' s'
      if (running === request) {
        running = null
        start.hidden = false
        stop.hidden = true
        use.hidden = !!id || active.key === def
        input.disabled = false
        example.disabled = !pythonAvailable
        requireTests.disabled = false
        engines.forEach((el) => (el.disabled = !!id && info.required && el.dataset.runtime !== def))
      }
    }
  }
}
