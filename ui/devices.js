import qrcode from 'qrcode-generator'
import { esc, icon, nameOf } from './render.js'

const $ = (s) => document.querySelector(s)
const overlay = () => $('#pairScreen')
const delay = (ms) => new Promise((r) => setTimeout(r, ms))
export const remote = location.protocol === 'https:'
function qr(url) {
  const q = qrcode(0, 'M')
  q.addData(url)
  q.make()
  return q.createSvgTag({ cellSize: 4, margin: 12, scalable: true })
}
const timer = (n) => Math.floor(n / 60) + ':' + String(n % 60).padStart(2, '0')
const fingerprint = (s) => s.replace(/:/g, '').match(/.{4}/g).join(' ')
export async function devices({ api, dialog, state, safe }) {
  const name = esc(nameOf(state.root))
  dialog('Устройства', '<div id="devicePanel"></div>')
  const panel = $('#devicePanel')
  let lastQR,
    svg,
    working = false,
    pollErrorShown = false,
    revision = 0,
    view = ''
  async function draw(action = 'status', id, edit, browser) {
    const request = ++revision
    const data = await api('devices', { action, id, edit, browser, ip: $('#lanIP')?.value })
    if (!panel.isConnected || request !== revision) return
    const { url, ips, devices, pin, seconds } = data
    const key = JSON.stringify([url, pin, devices?.map((d) => [d.id, d.edit]), ips])
    if (key === view) {
      if ($('#timer')) $('#timer').textContent = timer(seconds)
      return
    }
    view = key
    if (!url) {
      $('#connected').textContent = ''
      panel.innerHTML = `<div class="networkIcon">${icon('MonitorSmartphone', 34)}</div>
      <h3>Откройте EarCode на другом устройстве</h3>
      <p>Телефон, планшет или компьютер должен быть в той же сети. Модель продолжит работать здесь.</p>
      <div class="privacy">${icon('ShieldCheck', 21)}<span>Только проект <b>${name}</b> и его чаты. Каждое устройство требует подтверждения. Команды доступны только на этом компьютере.</span></div>
      ${ips.length ? `<label for="lanIP">Адрес в локальной сети</label><select id="lanIP">${ips.map((ip) => `<option>${esc(ip)}</option>`).join('')}</select><div class="line bottom"><button type="button" data-net="enable" class="solid">${icon('Wifi', 16)} Включить подключение</button></div>` : '<p>Нет локального IPv4-адреса. Подключитесь к Wi-Fi и повторите попытку.</p>'}`
      return
    }
    if (lastQR !== url) {
      lastQR = url
      svg = qr(url)
    }
    $('#connected').textContent = devices.length || '•'
    const pending = devices.filter((d) => d.edit === null)
    panel.innerHTML = `<div class="line netTitle"><span class="point"></span>${name}<div class="spacer"></div><button type="button" data-net="disable" class="danger">Выключить доступ</button></div>
      ${pending
        .map(
          (d) => `<section class="request">
      <div class="line">${icon('Smartphone')}<b>${esc(d.name) || 'Новое устройство'}</b></div>
      <p>Сверьте номер на двух экранах. Доступ откроет файлы и чаты этого проекта на 8 часов.</p>
      <div class="pin">${esc(d.check)}</div>
      <div class="line"><button type="button" data-net="revoke" data-id="${esc(d.id)}" class="danger">Отклонить</button><div class="spacer"></div><button type="button" data-net="browser" data-id="${esc(d.id)}" class="secondary">Правки и веб</button><button type="button" data-net="edit" data-id="${esc(d.id)}" class="secondary">С правками</button><button type="button" data-net="approve" data-id="${esc(d.id)}" class="solid">Чтение</button></div></section>`,
        )
        .join('')}
      ${
        pin
          ? `<div class="pairCode"><div class="qr">${svg}</div><div><p>Сканируйте QR-код и введите</p><div class="pin">${esc(pin.slice(0, 4))} ${esc(pin.slice(4))}</div><p>Код действует ещё <span id="timer">${timer(seconds)}</span></p></div></div>
      <div class="address">${esc(url)}</div>
      <p>При предупреждении браузера сверьте отпечаток SHA-256. Если его нельзя проверить или он отличается, не вводите код.</p><code class="fingerprint">${esc(fingerprint(data.fingerprint))}</code>`
          : ''
      }
      ${devices
        .filter((d) => d.edit !== null)
        .map(
          (d) =>
            `<div class="line paired">${icon('MonitorSmartphone')}<span class="truncate">${esc(d.name) || 'Устройство'}<small>${d.browser ? 'Правки и веб' : d.edit ? 'С правками' : 'Чтение'} · ${Math.ceil(d.seconds / 60)} мин</small></span><div class="spacer"></div><button type="button" data-net="revoke" class="danger" data-id="${esc(d.id)}">Отключить</button></div>`,
        )
        .join('')}
      ${!pin && !pending.length ? '<button type="button" class="solid" data-net="invite">Подключить ещё</button>' : ''}`
  }
  panel.onclick = safe(async (e) => {
    const b = e.target.closest('[data-net]')
    if (!b || working) return
    const op = b.dataset.net
    if (['edit', 'browser'].includes(op) && !b.dataset.confirmed) {
      b.dataset.confirmed = '1'
      b.innerText = op === 'browser' ? 'Разрешить правки и веб' : 'Разрешить запись'
      b.closest('.request').querySelector('p').textContent =
        op === 'browser'
          ? 'Это устройство сможет менять проект и открывать сайты с этого компьютера в отдельном сеансе Chromium. Давайте доступ только своим устройствам.'
          : 'Разрешайте только своему устройству. Оно сможет изменять исходный код и запускать агента без команд.'
      return
    }
    working = true
    try {
      const write = op === 'edit' || op === 'browser'
      await draw(write ? 'approve' : op, b.dataset.id, write, op === 'browser')
    } finally {
      working = false
    }
  })
  while (panel.isConnected && $('#modal').open) {
    if (!working) {
      try {
        await draw()
        pollErrorShown = false
      } catch (e) {
        if (!pollErrorShown) {
          pollErrorShown = true
          safe(async () => {
            throw e
          })()
        }
      }
    }
    await delay(1200)
  }
}

function pairMessage(html) {
  const panel = overlay()
  $('#shell').hidden = true
  panel.hidden = false
  panel.innerHTML = `<div class="pairbox"><div class="brand"><strong class="brandWord brandWordLarge">EarCode</strong></div>${html}</div>`
}
export function locked() {
  document.dispatchEvent(new Event('earai:locked'))
  $('#modal').close()
  $('#popup').hidden = true
  pairMessage(
    '<h2>Доступ завершён</h2><p>Подключитесь заново через раздел «Устройства» на основном компьютере.</p><button class="solid" id="reconnect">Подключиться</button>',
  )
  document.querySelector('#reconnect').onclick = () => location.reload()
  $('#messages').replaceChildren()
  $('#drawer').replaceChildren()
  $('#tree').replaceChildren()
  $('#chats').replaceChildren()
}
export async function connect(api) {
  let data
  try {
    data = await api('access')
  } catch {}
  if (!data) {
    pairMessage(`<h2>Подключиться к проекту</h2><p>Откройте «Устройства» на основном компьютере. Введите код с его экрана.</p>
      <form id="claim"><label for="deviceName">Название устройства</label><input id="deviceName" required maxlength="38" value="${innerWidth < 650 ? 'Телефон' : innerWidth < 1100 ? 'Планшет' : 'Компьютер'}">
      <label for="pin">Одноразовый код</label><input autofocus id="pin" autocomplete="one-time-code" inputmode="numeric" required pattern="[0-9]{8}" maxlength="8" placeholder="00000000">
      <p class="error" id="claimError"></p><button class="solid">Продолжить ${icon('ArrowRight', 16)}</button></form>`)
    data = await new Promise((resolve) => {
      $('#claim').onsubmit = async (e) => {
        e.preventDefault()
        try {
          resolve(await api('pair', { pin: $('#pin').value, name: $('#deviceName').value }))
        } catch (err) {
          $('#claimError').textContent = err.message
        }
      }
    })
  }
  if (data.edit == null) {
    pairMessage(
      `<h2>Подтвердите подключение</h2><p>Сверьте номер и разрешите доступ на основном компьютере.</p><div class="pin">${esc(data.check)}</div>`,
    )
    do {
      await delay(1200)
      try {
        data = await api('access')
      } catch {
        locked()
        return false
      }
    } while (data.edit == null)
  }
  overlay().hidden = true
  return data.session
}

// Hide the workspace when a paired client is suspended. Only the original,
// still-authorized session may uncover its in-memory buffers.
export function watchAccess(api, session) {
  const shield = document.createElement('dialog')
  shield.id = 'sessionShield'
  shield.setAttribute('aria-labelledby', 'sessionHeading')
  shield.innerHTML = `<strong class="brandWord brandWordLarge">EarCode</strong>
    <h2 id="sessionHeading">Проверяем доступ</h2>
    <p role="status"></p>
    <button type="button" class="solid">Повторить</button>`
  document.body.append(shield)
  shield.oncancel = (e) => e.preventDefault()
  const retry = shield.querySelector('button')
  const note = shield.querySelector('p')
  const events = new AbortController()
  let generation = 0
  let ended = false
  let running = false
  const listen = (el, name, fn) => el.addEventListener(name, fn, { signal: events.signal })
  function pause() {
    if (ended) return
    ++generation
    if (!shield.open) shield.showModal()
    document.body.classList.add('access-paused')
    note.textContent =
      'Подключитесь к сети основного компьютера. Черновики остаются на этом устройстве до подтверждения доступа.'
    retry.disabled = false
  }
  async function verify() {
    if (ended || document.hidden || running || !navigator.onLine) return
    running = true
    const request = generation
    retry.disabled = true
    try {
      const data = await api('access')
      if (ended || request !== generation) return
      if (data.session !== session || data.edit == null) {
        locked()
        return
      }
      shield.close()
      document.body.classList.remove('access-paused')
    } catch {
      if (!ended && request === generation) pause()
    } finally {
      running = false
      retry.disabled = false
    }
  }
  const resume = () => {
    pause()
    if (!document.hidden) verify()
  }
  retry.onclick = verify
  listen(window, 'offline', pause)
  listen(window, 'online', resume)
  listen(window, 'pagehide', pause)
  listen(window, 'pageshow', () => {
    if (shield.open) verify()
  })
  listen(document, 'visibilitychange', resume)
  const timer = setInterval(verify, 4000)
  listen(document, 'earai:locked', () => {
    ended = true
    events.abort()
    clearInterval(timer)
    shield.close()
    shield.remove()
    document.body.classList.remove('access-paused')
  })
  if (document.hidden || !navigator.onLine) pause()
}
