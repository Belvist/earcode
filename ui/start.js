import { esc, icon } from './render.js'
import { message } from './messages.js'

function drawing() {
  // A warped wire lattice. Static paths keep the welcome window cheap to display.
  const lines = []
  for (let i = 0; i < 64; i++) {
    const phi = (i / 64) * Math.PI * 2
    let d = ''
    for (let j = 0; j <= 96; j++) {
      const t = (j / 96) * Math.PI * 2,
        s = Math.sin(3 * t + 0.47),
        a = Math.cos(t),
        b = Math.sin(t)
      const R =
        95 + 24 * Math.sin(t * 2 + 0.91) + 27 * Math.cos(phi + 2 * t) + 13 * Math.cos(2 * t - phi)
      const u = R * a,
        v = R * b * 0.81 + 23 * s + 20 * Math.sin(phi + t)
      d +=
        (j ? 'L' : 'M') +
        (141 + 0.87 * u - 0.43 * v).toFixed(1) +
        ' ' +
        (139 + 0.43 * u + 0.87 * v).toFixed(1)
    }
    lines.push(`<path d="${d}Z" opacity="${0.21 + 0.53 * (1 + Math.cos(phi + 0.76)) * 0.5}"/>`)
  }
  return `<svg viewBox="0 0 280 280" stroke="white" fill="none" stroke-width=".58" aria-hidden="true">${lines.join('')}</svg>`
}
export function introduction({ state, api, dialog, modal, safe, settings, pick, lab, save }) {
  const row = (id, ic, title, detail) =>
    `<button type="button" class="startAction" id="${id}"${id === 'firstProject' ? ' autofocus' : ''}>${icon(ic, 19)}<span><b>${title}</b><small>${detail}</small></span>${icon('ChevronRight', 15)}</button>`
  const en = state.settings.language === 'en'
  dialog(
    'EarCode',
    `<div id="welcome">
  <aside><strong class="brandWord brandWordLarge">EarCode</strong>${drawing()}<span>${esc(state.version)} &nbsp; / &nbsp; ${en ? 'EN' : 'RU'}</span></aside>
  <article>
  <div class="startTop"><button type="button" id="firstLang">${icon('Globe', 14)} ${en ? '&#1056;&#1091;&#1089;&#1089;&#1082;&#1080;&#1081;' : 'English'}</button><button type="button" data-do="close" aria-label="Закрыть">${icon('X', 17)}</button></div>
  <h2>Начните с проекта</h2>
  <p>Откройте папку с кодом. Затем подключите модель и задайте вопрос в чате.</p>
  ${row('firstProject', 'FolderOpen', 'Открыть проект', 'Выберите папку на этом компьютере')}
  ${row('firstModel', 'Cpu', 'Подключить модель', 'Локальный сервер или облачный провайдер')}
  ${row('firstLab', 'FlaskConical', 'Попробовать лабораторию', 'Сравните две версии кода в песочнице')}
  <div class="firstEnd"><button class="solid" type="button" data-do="close">Перейти в редактор ${icon('ArrowRight', 15)}</button><button type="button" data-do="doctor">Диагностика</button></div>
 </article></div>`,
  )
  let translated = false
  modal.addEventListener(
    'close',
    () => {
      if (!translated) safe(() => api('welcome'))()
    },
    { once: true },
  )
  const on = (id, fn) => (modal.querySelector('#' + id).onclick = safe(fn))
  on('firstModel', () => {
    modal.close()
    settings()
  })
  on('firstProject', () => {
    modal.close()
    pick()
  })
  on('firstLab', async () => {
    modal.close()
    await lab()
  })
  on('firstLang', async () => {
    await save({ language: en ? 'ru' : 'en' })
    translated = true
    location.reload()
  })
}
export async function doctor({ state, api, dialog, modal, online, check }) {
  dialog(
    'Диагностика',
    `<div id="diagnostics"><p>Запускаю браузер и проверяю среды…</p></div>`,
  )
  const panel = modal.querySelector('#diagnostics')
  const [checked, doctorResult] = await Promise.allSettled([
    check ? check() : online,
    api('doctor'),
  ])
  if (doctorResult.status === 'rejected') throw doctorResult.reason
  const modelOnline = checked.status === 'fulfilled' ? checked.value : false
  const data = doctorResult.value
  if (!panel.isConnected || !modal.open) return
  const row = (title, detail, ok) =>
    `<div class="diagRow">${icon(ok ? 'Check' : 'CircleDot', 16)}<div><b>${esc(title)}</b><small>${esc(detail)}</small></div></div>`
  const b = data.browser
  panel.innerHTML = `<div class="diagBuild">EarCode ${esc(data.version)} · ${esc(data.os)} / ${esc(data.arch)}</div>
 ${row('Модель', modelOnline ? state.settings.model : 'Проверьте адрес и ключ в разделе моделей', modelOnline)}
 ${row('Браузер', b.ok ? 'Chromium ' + b.version + ' · Node ' + b.node + (b.bundled ? ' · Встроен' : '') : message(b.error || 'Браузер недоступен'), b.ok)}
 ${data.lab.images.map((i) => row(i.image, i.available ? 'Установлен' : message(i.reason), i.available)).join('')}
 <p>Проверки агента запускаются на временной копии. Доступные среды перечислены выше.</p>
 <div class="line bottom"><button type="button" class="secondary" id="diagDownload">Скачать отчёт</button><button class="secondary" type="button" data-do="doctor">Повторить</button><button type="button" class="solid" data-do="settings">Настройки</button></div>`
  const dl = panel.querySelector('#diagDownload')
  if (dl)
    dl.onclick = async () => {
      try {
        const bundle = await api('doctor')
        const blob = new Blob([JSON.stringify(bundle, null, 2)], { type: 'application/json' })
        const a = document.createElement('a')
        a.href = URL.createObjectURL(blob)
        a.download = 'earai-diagnostics.json'
        a.click()
        setTimeout(() => URL.revokeObjectURL(a.href), 4000)
      } catch (e) {
        panel.insertAdjacentHTML('beforeend', `<div class="notice">${esc(e.message)}</div>`)
      }
    }
}
