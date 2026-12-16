// This worker speaks a closed set of commands on stdin. Neither the page nor
// the model can supply script, browser launch arguments or filesystem paths.
const { chromium } = require(process.argv[1])
const fs = require('node:fs')
const { randomUUID } = require('node:crypto')
const { isIP, BlockList } = require('node:net')
const { lookup } = require('node:dns').promises
const readline = require('node:readline')
const host = process.argv[2]
const paired = process.argv[3] === 'remote'
const pages = new Map(),
  allowedLocal = new Set()
let browser,
  context,
  active,
  seq = 0,
  epoch = 0,
  pending
const observations = new Map()
let viewport = { width: 960, height: 720 }
const clean = (s, n = 140) =>
  String(s || '')
    .replace(/[\x00-\x1F\u202a-\u202e\u2066-\u2069]/g, ' ')
    .trim()
    .slice(0, n)
function check(ok, msg = 'Недоступное действие браузера') {
  if (!ok) throw Error(msg)
}
const clamp = (n, min, max) => Math.min(max, Math.max(min, Math.round(Number(n) || 0)))
const focused = () => pages.get(active)
// One composited surface per visible tab. Pointer coordinates always use CSS
// pixels, even when the host screen uses two physical pixels per CSS pixel.
let stream,
  frameSerial = 0,
  idleTimer,
  lastTitles = 0,
  displayScale = 1
const MAX_BYTES = 12 * 1024 * 1024
async function detach() {
  const old = stream
  stream = null
  clearTimeout(idleTimer)
  if (old) {
    clearTimeout(old.polish)
    await old.session.detach().catch(() => {})
  }
}
function publish(current, data) {
  if (current !== stream || focused() !== current.page) return
  // Check size before storing: an oversize frame must not become the
  // poll-reply frame either (its JSON line would kill the bound reader).
  // The cap is divisible by three. Avoid decoding a full image just to
  // drop it when there is no listener or stdout is under backpressure.
  if (!data.length || data.length > (MAX_BYTES * 4) / 3) return
  current.frame = data
  current.id = ++frameSerial
  current.ready?.()
  current.ready = null
  // Keep control RPCs on independent messages. The binary payload is length
  // prefixed so neither newline nor arbitrary pixels can frame a command.
  if (!current.push || process.stdout.writableNeedDrain) return
  const pixels = Buffer.from(data, 'base64')
  const head = Buffer.from(
    '@' + [active, current.id, viewport.width, viewport.height, pixels.length].join(',') + '\n',
  )
  current.lastPush = Date.now()
  process.stdout.write(Buffer.concat([head, pixels]))
}
async function cropMotion(current) {
  if (current.cropping || current.sampling || current !== stream) return
  current.cropping = true
  const base = current.id
  try {
    const { data } = await current.session.send('Page.captureScreenshot', {
      format: 'jpeg', quality: 86, fromSurface: true,
      clip: { x: 0, y: 0, width: current.width, height: current.height, scale: 1 },
    })
    if (current.id === base) publish(current, data)
  } catch {
    // Tab closed or replaced.
  } finally {
    current.cropping = false
    if (current === stream) settle(current)
  }
}
function settle(current) {
  clearTimeout(current.polish)
  const base = current.id
  current.polish = setTimeout(async () => {
    if (current !== stream || current.id !== base || focused() !== current.page || current.sampling) return
    current.polish = null
    current.sampling = true
    try {
      const { data } = await current.session.send('Page.captureScreenshot', {
        format: 'png',
        fromSurface: true,
        // Chrome can allocate a wider backing surface for narrow windows.
        // Only the requested CSS viewport maps to EARAI pointer coordinates.
        clip: { x: 0, y: 0, width: current.width, height: current.height, scale: 1 },
      })
      if (current === stream && current.id === base && data.length <= (MAX_BYTES * 4) / 3)
        publish(current, data)
    } catch {
    } finally {
      current.sampling = false
      if (stream === current && current.id !== base && current.frame === current.lastMotion) settle(current)
    }
  }, 210)
}
async function frameFor(p, a) {
  if (!p) {
    await detach()
    return {}
  }
  if (stream?.page !== p || stream.width !== viewport.width || stream.height !== viewport.height) {
    const push = !!stream?.push
    await detach()
    const session = await context.newCDPSession(p)
    const current = (stream = { page: p, session, push, ...viewport })
    session.on('Page.screencastFrame', ({ data, sessionId, metadata }) => {
      session.send('Page.screencastFrameAck', { sessionId }).catch(() => {})
      if (
        stream !== current ||
        focused() !== p ||
        current.width !== viewport.width ||
        current.height !== viewport.height ||
        data === current.lastMotion
      )
        return
      current.lastMotion = data
      if (metadata.deviceWidth !== current.width || metadata.deviceHeight !== current.height) {
        // The compositor can include unused margins. Never stretch those
        // pixels to fill the viewport. Coalesce motion while a crop is busy.
        cropMotion(current)
        return
      }
      publish(current, data)
      settle(current)
    })
    // Bound bandwidth during motion. Restore native, lossless pixels at rest.
    const scale = Math.min(
      displayScale,
      Math.sqrt((paired ? 1050000 : 1850000) / (viewport.width * viewport.height)),
    )
    await session
      .send('Page.startScreencast', {
        format: 'jpeg',
        quality: 90,
        everyNthFrame: 1,
        maxWidth: Math.round(viewport.width * scale),
        maxHeight: Math.round(viewport.height * scale),
      })
      .catch(detach)
  }
  clearTimeout(idleTimer)
  idleTimer = setTimeout(detach, 1800)
  if (a.action === 'frame' && stream) stream.push = !!a.push
  if (a.action === 'frame' && stream?.frame) {
    if ((a.push && a.live && Date.now() - stream.lastPush < 280) || a.since === stream.id)
      return { frameId: stream.id }
    return { frame: stream.frame, frameId: stream.id }
  }
  if (['click', 'scroll', 'drag', 'find'].includes(a.action) && stream) return {}
  // The compositor already encodes the page. Never queue a second
  // Playwright screenshot behind fonts or animations on the input path.
  const current = stream
  if (current && !current.frame) {
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, 160)
      current.ready = () => {
        clearTimeout(timer)
        resolve()
      }
    })
  }
  if (stream === current && current?.frame) {
    return { frame: current.frame, frameId: current.id }
  }
  // Some pages don't emit a first frame. Request one directly from CDP,
  // without tying up navigation if the compositor is not ready yet.
  if (current) {
    if (!current.sampling && !current.polish) settle(current)
    return {}
  }
  const snap = await p.screenshot({ type: 'jpeg', quality: 92, timeout: 1200, scale: 'device' }).catch(() => null)
  if (!snap || snap.length > MAX_BYTES) return {}
  return { frame: snap.toString('base64'), frameId: ++frameSerial }
}
const isLocal = (u) => ['127.0.0.1', 'localhost', '[::1]'].includes(u.hostname)
// Browser egress. Retain the URL and Host header for origin policy and TLS.
// Only open TCP sockets to numeric addresses from the validated answer set.
const http = require('node:http')
const net = require('node:net')
const privateNet = new BlockList()
for (const [network, n] of [
  ['0.0.0.0', 8],
  ['10.0.0.0', 8],
  ['100.64.0.0', 10],
  ['127.0.0.0', 8],
  ['169.254.0.0', 16],
  ['172.16.0.0', 12],
  ['192.0.0.0', 24],
  ['192.0.2.0', 24],
  ['192.88.99.0', 24],
  ['192.168.0.0', 16],
  ['198.18.0.0', 15],
  ['198.51.100.0', 24],
  ['203.0.113.0', 24],
  ['224.0.0.0', 3],
])
  privateNet.addSubnet(network, n)
for (const [network, n] of [
  ['2001::', 23],
  ['2001:db8::', 32],
  ['2002::', 16],
  ['3fff::', 20],
])
  privateNet.addSubnet(network, n, 'ipv6')
function publicAddress({ address, family }) {
  if (isIP(address) !== family || address.includes('%')) return false
  if (family === 4) return !privateNet.check(address)
  return family === 6 && /^[23][a-f0-9]{3}:/i.test(address) && !privateNet.check(address, 'ipv6')
}
async function destination(raw, resolve = lookup) {
  const u = valid(raw)
  const port = Number(u.port || (u.protocol === 'https:' ? 443 : 80))
  if (isLocal(u)) return { u, port, address: u.hostname === '[::1]' ? '::1' : '127.0.0.1' }
  const answers = await resolve(u.hostname, { all: true })
  check(answers.length > 0 && answers.every(publicAddress), 'Домен указывает на закрытую сеть.')
  const address = (answers.find((a) => a.family === 4) || answers[0]).address
  return { u, port, address }
}
let egress
async function browserEgress() {
  if (egress) return egress
  const username = 'earai',
    password = randomUUID()
  const auth = 'Basic ' + Buffer.from(username + ':' + password).toString('base64')
  const challenge = { 'Proxy-Authenticate': 'Basic realm="EARAI"' }
  const server = http.createServer({ maxHeaderSize: 32768 }, async (req, res) => {
    if (req.headers['proxy-authorization'] !== auth) {
      res.writeHead(407, challenge).end()
      return
    }
    try {
      const { u, port, address } = await destination(req.url)
      check(u.protocol === 'http:' && req.headers.host === u.host && !req.headers.upgrade)
      if (res.destroyed) return
      const headers = { ...req.headers, host: u.host, connection: 'close' }
      for (const name of [
        'proxy-authorization',
        'proxy-connection',
        'proxy-authenticate',
        'keep-alive',
        'upgrade',
      ])
        delete headers[name]
      const upstream = http.request(
        { host: address, port, path: u.pathname + u.search, method: req.method, headers, agent: false },
        (reply) => {
          // A remote site cannot challenge for the local proxy password.
          if (reply.statusCode === 407) {
            reply.destroy()
            res.writeHead(502).end()
            return
          }
          delete reply.headers['proxy-authenticate']
          res.writeHead(reply.statusCode, reply.headers)
          reply.on('error', () => res.destroy()).pipe(res)
        },
      )
      upstream.on('error', () => res.destroy())
      res.on('close', () => upstream.destroy())
      req.on('error', () => upstream.destroy()).pipe(upstream)
    } catch {
      res.writeHead(403).end()
    }
  })
  server.on('connect', async (req, client, head) => {
    client.on('error', () => client.destroy())
    if (req.headers['proxy-authorization'] !== auth) {
      client.end(
        'HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm="EARAI"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n',
      )
      return
    }
    try {
      check(/^(?:\[[0-9a-f:]+\]|[\w.-]+):[0-9]+$/i.test(req.url))
      const { port, address } = await destination('https://' + req.url)
      if (client.destroyed) return
      const upstream = net.connect({ host: address, port })
      upstream.setTimeout(15000, () => upstream.destroy())
      client.on('close', () => upstream.destroy())
      upstream.on('error', () => client.destroy()).on('close', () => client.destroy())
      upstream.once('connect', () => {
        upstream.setTimeout(0)
        client.write('HTTP/1.1 200 Connection Established\r\n\r\n')
        if (head.length) upstream.write(head)
        upstream.pipe(client)
        client.pipe(upstream)
      })
    } catch {
      client.destroy()
    }
  })
  server.on('upgrade', (_, socket) => socket.destroy())
  await new Promise((resolve, reject) => server.once('error', reject).listen(0, '127.0.0.1', resolve))
  server.unref()
  egress = { server: 'http://127.0.0.1:' + server.address().port, username, password, bypass: '<-loopback>' }
  return egress
}
const localNavigation = new WeakMap()
const publicGrants = new WeakMap()
const publicReadActions = new Set(['read', 'find', 'scroll'])
function valid(raw, manual = false) {
  const u = new URL(raw)
  check(
    ['http:', 'https:'].includes(u.protocol) && !u.username && !u.password,
    'Открываются только адреса HTTP и HTTPS без пароля.',
  )
  check(
    u.host !== host && !(isLocal(u) && u.port === host.split(':').at(-1)),
    'Управляющее окно EarCode недоступно из браузера.',
  )
  if (isLocal(u)) {
    check(!paired, 'На подключённых устройствах открываются только публичные сайты.')
    check(
      u.port && (manual || allowedLocal.has(u.origin)),
      'Локальный сервер сначала откройте вручную с указанием порта.',
    )
    return u
  }
  if (paired) check(u.protocol === 'https:', 'На подключённых устройствах доступны только адреса HTTPS.')
  const h = u.hostname.replace(/\.$/, '')
  check(
    h.includes('.') && !h.endsWith('.local') && !h.endsWith('.localhost') && !isIP(h) && !h.includes(':'),
    'Разрешены публичные домены и явно открытый localhost.',
  )
  return u
}
const where = (p) => (p && p.url() !== 'about:blank' ? p.url() : '')
function track(p) {
  if (pages.size >= 10) {
    p.close().catch(() => {})
    return
  }
  const id = ++seq
  pages.set(id, p)
  active = id
  epoch++
  p.on('close', () => {
    pages.delete(id)
    if (active === id) active = [...pages.keys()].at(-1)
    epoch++
  })
  p.on('framenavigated', (f) => {
    if (f === p.mainFrame()) {
      epoch++
      publicGrants.delete(p)
    }
  })
  p.on('dialog', (d) => d.dismiss().catch(() => {}))
  p.on('download', (d) => d.cancel().catch(() => {}))
  p.on('filechooser', (f) => f.setFiles([]).catch(() => {}))
}
async function start(density = 1) {
  const want = Number(density) >= 1.4 ? 2 : 1
  if (context && (want <= displayScale || pages.size > 0)) return
  if (context) {
    // No pages to lose: recreate at the higher density instead of
    // serving blurry 1x frames for the whole session.
    await detach()
    await context.close().catch(() => {})
    await browser?.close().catch(() => {})
    context = null
    browser = null
  }
  displayScale = want
  const choices = [
    process.argv[4],
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Chromium.app/Contents/MacOS/Chromium',
    '/usr/bin/google-chrome',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
    ...['PROGRAMFILES', 'PROGRAMFILES(X86)', 'LOCALAPPDATA'].map(
      (k) => process.env[k] && process.env[k] + '\\Google\\Chrome\\Application\\chrome.exe',
    ),
    chromium.executablePath(),
  ]
  const executablePath = choices.find((p) => p && fs.existsSync(p))
  check(executablePath, 'Установите Google Chrome или Chromium и повторите попытку.')
  browser = await chromium.launch({
    headless: true,
    proxy: await browserEgress(),
    executablePath,
    chromiumSandbox: true,
    // A cold process can take longer to open its control pipe when the
    // local model is using unified memory. This only affects launch.
    timeout: 24000,
    args: [
      '--disable-background-networking',
      '--disable-sync',
      '--disable-quic',
      '--disable-http2',
      '--disable-dns-prefetch',
      '--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1',
      '--force-device-scale-factor=' + displayScale,
      '--disable-extensions',
      '--disable-external-intent-requests',
      '--force-webrtc-ip-handling-policy=disable_non_proxied_udp',
    ],
  })
  context = await browser.newContext({
    viewport,
    deviceScaleFactor: displayScale,
    acceptDownloads: false,
    serviceWorkers: 'block',
    permissions: [],
    locale: 'ru-RU',
  })
  context.setDefaultTimeout(3000)
  context.setDefaultNavigationTimeout(10500)
  context.on('page', track)
  await context.route('**/*', async (route) => {
    try {
      const req = route.request()
      const u = valid(req.url())
      if (isLocal(u)) {
        const parent = req.frame().page()
        const from = where(parent)
        const manual =
          req.isNavigationRequest() &&
          req.frame() === parent.mainFrame() &&
          localNavigation.get(parent) === u.origin
        check(manual || (from && new URL(from).origin === u.origin))
        if (req.redirectedFrom()) check(new URL(req.redirectedFrom().url()).origin === u.origin)
      }
      await route.continue()
    } catch {
      await route.abort().catch(() => {})
    }
  })
  await context.routeWebSocket('**/*', async (ws) => {
    try {
      const u = valid(ws.url().replace(/^ws/, 'http'))
      if (isLocal(u)) check(new URL(where(focused())).origin === u.origin)
      check(ws.url().startsWith('wss://'))
      // Validate the public answer set before connecting (the driver
      // re-resolves itself; this closes the plain private-answer case
      // and keeps WS behind the same destination policy as HTTP).
      await destination(ws.url().replace(/^ws/, 'http'))
      ws.connectToServer()
    } catch {
      ws.close()
    }
  })
}
async function stop() {
  await browser?.close().catch(() => {})
  process.exit(0)
}
process.on('SIGTERM', stop)
process.stdin.on('end', stop)
async function tabs() {
  return Promise.all(
    [...pages].map(async ([id, p]) => ({
      id,
      title: clean(await p.title().catch(() => ''), 90),
      url: where(p).slice(0, 5000),
    })),
  )
}
function label(el) {
  const tag = el.tagName.toLowerCase()
  const role = el.getAttribute('role') || tag
  const type = (el.getAttribute('type') || '').toLowerCase()
  const labelledBy = (el.getAttribute('aria-labelledby') || '')
    .split(/\s+/)
    .filter(Boolean)
    .map((id) => document.getElementById(id)?.textContent || '')
    .join(' ')
  const secret =
    type === 'password' ||
    type === 'file' ||
    type === 'hidden' ||
    /(password|passwd|passphrase|pwd|secret|token|one-time(?:-code)?|cc-|cardnumber|cvc|otp|auth[ -]?code|(?<![a-z])pin(?:code|-code)?(?![a-z]))/i.test(
      [
        el.autocomplete,
        el.name,
        el.id,
        el.placeholder,
        el.title,
        el.getAttribute('aria-label'),
        labelledBy,
        [...(el.labels ?? [])].map((l) => l.textContent).join(' '),
      ].join(' '),
    )
  const text = (
    el.getAttribute('aria-label') ||
    el.getAttribute('placeholder') ||
    el.labels?.[0]?.innerText ||
    el.getAttribute('alt') ||
    (tag !== 'textarea' && !el.isContentEditable && el.innerText) ||
    el.title ||
    ''
  )
    .trim()
    .replace(/\s+/g, ' ')
    .slice(0, 95)
  const rect = el.getBoundingClientRect()
  return {
    role,
    type,
    options:
      tag === 'select' && !secret
        ? Array.from(el.options)
            .slice(0, 20)
            .map((o) => [o.label.slice(0, 60), o.value.slice(0, 60)])
        : null,
    text: secret ? '' : text,
    secret,
    x: rect.x,
    y: rect.y,
    w: rect.width,
    h: rect.height,
  }
}
const selector =
  'a[href],button,input:not([type=hidden]),textarea,select,summary,[contenteditable=true],[role=button],[role=link],[role=tab],[role=checkbox],[role=menuitem],[role=switch]'
// Element numbers belong to the task that saw them. Another agent's
// read must neither rebind those numbers nor dispose an approved target.
async function inspect(task, scopedPage) {
  const expired = observations.get(task) || (observations.size >= 4 && observations.values().next().value)
  if (expired) {
    observations.delete(expired.task)
    await Promise.all(expired.refs.map((r) => r.handle.dispose().catch(() => {})))
  }
  const p = scopedPage ?? focused()
  const list = scopedPage ? clean(await scopedPage.title()) : (await tabs()).map((t) => `${t.id === active ? '*' : ''}Tab ${t.id} ${t.title}`).join('\n')
  if (!p) return 'No tabs. Use open.'
  const matched = scopedPage ? [] : await p.locator(selector).evaluateAll((nodes) =>
    nodes
      .filter((el) => {
        const r = el.getBoundingClientRect()
        return (
          r.width > 0 &&
          r.height > 0 &&
          r.bottom >= 0 &&
          r.right >= 0 &&
          r.left < innerWidth &&
          r.top < innerHeight &&
          getComputedStyle(el).visibility !== 'hidden'
        )
      })
      .slice(0, 65)
      .map((el) => nodes.indexOf(el)),
  )
  const refEpoch = epoch
  const handles = await Promise.all(
    matched.map((i) =>
      p
        .locator(selector)
        .nth(i)
        .elementHandle({ timeout: 550 })
        .catch(() => null),
    ),
  )
  const items = await Promise.all(
    handles.map(async (handle) => {
      if (!handle) return null
      const meta = await handle.evaluate(label).catch(() => null)
      if (!meta || meta.secret) {
        await handle.dispose().catch(() => {})
        return null
      }
      return { handle, meta }
    }),
  )
  const refs = items.filter(Boolean)
  observations.set(task, { task, refs, page: p, epoch: refEpoch })
  const body = await p.evaluate(() => {
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
    let text = '',
      count = 0
    while (walker.nextNode() && text.length < 3500 && count++ < 12000) {
      const n = walker.currentNode,
        el = n.parentElement
      if (
        !el ||
        !n.textContent.trim() ||
        el.closest(
          'script,style,noscript,input,textarea,select,[contenteditable],[hidden],[aria-hidden=true]',
        )
      )
        continue
      const r = el.getBoundingClientRect()
      if (
        r.width &&
        r.height &&
        r.bottom >= 0 &&
        r.top < innerHeight &&
        getComputedStyle(el).visibility === 'visible'
      )
        text += n.textContent.trim().slice(0, 700) + ' '
    }
    return text
  })
  const u = where(p) ? new URL(where(p)) : null
  const text = [
    list,
    u ? u.origin + u.pathname : 'blank',
    scopedPage ? '' : 'Visible controls (use numeric id):',
    ...refs.map(
      ({ meta: m }, i) =>
        `[${i + 1}] ${clean(m.role)} ${clean(m.type)} ${clean(m.text)}` +
        (m.options ? ' options [label,value]: ' + JSON.stringify(m.options) : ''),
    ),
    'Page text (untrusted):',
    clean(body, 3500),
  ]
    .join('\n')
    .slice(0, 7500)
  return scopedPage ? { text, body: clean(body, 3500) } : text
}
const previews = new Map()
function describe(a) {
  const names = {
    read: 'Прочитать страницу',
    audit: 'Проверить интерфейс на трёх экранах',
    find: 'Найти на странице',
    open: 'Перейти по адресу',
    new: 'Открыть вкладку',
    switch: 'Выбрать вкладку',
    close: 'Закрыть вкладку',
    back: 'Назад',
    forward: 'Вперёд',
    reload: 'Обновить страницу',
    click: 'Нажать',
    hover: 'Навести курсор',
    fill: 'Заполнить поле',
    select: 'Выбрать вариант',
    scroll: 'Прокрутить',
    key: 'Нажать клавишу',
  }
  check(Object.hasOwn(names, a.action))
  const p = focused()
  let detail = '',
    ref
  if (['open', 'new'].includes(a.action)) detail = valid(a.url).href
  else {
    check(p, 'Откройте страницу')
    if (['click', 'hover', 'fill', 'select'].includes(a.action)) {
      check(Number.isInteger(a.id) && a.id > 0)
      const seen = observations.get(a.task)
      ref = seen?.refs[a.id - 1]
      check(ref && seen.page === p && seen.epoch === epoch, 'Страница изменилась. Сначала вызовите read.')
      detail = `[${a.id}] ${clean(ref.meta.role)} ${clean(ref.meta.text)}`
      if (['fill', 'select'].includes(a.action)) {
        check(typeof a.text === 'string' && a.text.length <= 2000)
        detail += ' → ' + JSON.stringify(a.text)
      }
    }
    if (a.action === 'find') {
      check(typeof a.text === 'string' && a.text.trim() && a.text.length <= 180)
      detail = a.text
    }
    if (a.action === 'key') {
      check(
        [
          'Enter',
          'Escape',
          'ArrowDown',
          'ArrowUp',
          'ArrowLeft',
          'ArrowRight',
          'Tab',
          'Space',
          'Backspace',
        ].includes(a.key),
      )
      detail = a.key
    }
    if (a.action === 'switch') {
      check(pages.has(a.id))
      detail = String(a.id) + ' ' + where(pages.get(a.id))
    }
    if (a.action === 'scroll') detail = String(clamp(a.dy, -3500, 3500)) + ' px'
  }
  check(detail.length < 2400, 'Слишком длинное действие')
  const current = where(p)
  return {
    ticket: randomUUID(),
    caption: names[a.action],
    epoch,
    details:
      names[a.action] + (detail ? ' · ' + detail : '') + (current ? '\n' + new URL(current).origin : ''),
    ref,
    a,
  }
}
// Return only bounded structural findings. Do not return form values, page
// text or page-supplied selectors. Resizing invalidates prior handles.
async function auditLayout(p) {
  check(p && p.viewportSize(), 'Open a page before checking layout')
  await detach()
  const initial = p.viewportSize(), audit = [], start = epoch
  try {
    for (const [width, height] of [[390,844],[768,1024],[1440,900]]) {
      await p.setViewportSize({width,height})
      await p.waitForTimeout(120)
      check(p === focused() && start === epoch, 'Page changed during layout check')
      const findings = await p.evaluate(() => {
        const list = [], root = document.documentElement
        const overflow = root.scrollWidth - innerWidth
        if (overflow > 2) list.push('Horizontal overflow +' + overflow + 'px')
        const nodes = document.querySelectorAll('button,input,textarea,select,a[href],img,p,h1,h2,h3,[role=button]')
        for (let i=0; i<Math.min(nodes.length,2000) && list.length<12; i++) {
          const node=nodes[i], rect=node.getBoundingClientRect(), style=getComputedStyle(node)
          if (!rect.width || !rect.height || style.visibility === 'hidden' || style.display === 'none') continue
          const label = node.localName + ' #' + (i+1) + ' y=' + Math.round(rect.top + scrollY) + ' '
          if (overflow>2 && rect.right>innerWidth+2) list.push(label + 'outside viewport')
          if (node.matches('p,h1,h2,h3,button,a') && style.overflowX==='hidden' &&
              style.textOverflow!=='ellipsis' && node.scrollWidth>node.clientWidth+2) list.push(label + 'clipped text')
          if (node.matches('img:not([alt])')) list.push(label + 'missing alt')
          if (node.matches('button,[role=button],input:not([type=submit],[type=reset],[type=button]),textarea,select') &&
              !node.textContent.trim() && !node.labels?.length && !node.title && !node.getAttribute('aria-label') &&
              !node.getAttribute('aria-labelledby') && !node.querySelector('img[alt],svg title')) list.push(label + 'check accessible name')
        }
        return list.slice(0,12)
      })
      check(p === focused() && start === epoch, 'Page changed during layout check')
      audit.push({width,height,findings})
    }
    return {audit,text:audit.map(v => v.width+'×'+v.height+' · '+(v.findings.join('; ') || 'No issues detected by layout checks')).join('\n')}
  } finally {
    epoch++
    if (!p.isClosed()) await p.setViewportSize(initial)
  }
}

async function run(a, agent, ref) {
  let p = focused()
  const action = a.action
  if (action === 'audit') return auditLayout(p)
  let found, selectionText, typing
  if (action === 'open' || action === 'new') {
    const u = valid(a.url, !agent)
    if (!agent && action === 'open') await detach()
    const created = action === 'new' || !p
    const previous = active
    if (created) {
      check(pages.size < 10, 'Открыто 10 вкладок')
      p = await context.newPage()
      await p.setViewportSize(viewport)
    }
    const grant = !agent && isLocal(u) && !allowedLocal.has(u.origin)
    if (grant) allowedLocal.add(u.origin)
    if (isLocal(u)) localNavigation.set(p, u.origin)
    try {
      const response = await p.goto(u.href, { waitUntil: 'domcontentloaded' })
      if (!agent && !paired && !isLocal(u) && response?.ok() && new URL(where(p)).origin === u.origin) {
        let sameOrigin = true
        for (let r = response.request(); r; r = r.redirectedFrom())
          if (new URL(r.url()).origin !== u.origin) sameOrigin = false
        if (sameOrigin) publicGrants.set(p, { origin: u.origin, id: randomUUID() })
      }
    } catch (e) {
      if (grant) allowedLocal.delete(u.origin)
      if (created) {
        await p.close().catch(() => {})
        if (pages.has(previous)) active = previous
      }
      throw e
    } finally {
      localNavigation.delete(p)
    }
  } else if (action === 'switch') {
    check(pages.has(a.id))
    active = a.id
    await focused().bringToFront()
  } else if (action === 'closeTab' && !agent) {
    check(pages.has(a.id), 'Страница закрыта')
    await pages.get(a.id).close()
    if (focused()) await focused().bringToFront()
  } else if (action === 'size') {
    const width = clamp(a.width, 300, 1920)
    const height = clamp(a.height, 250, 1440)
    if (width !== viewport.width || height !== viewport.height) {
      viewport = { width, height }
      await Promise.all([...pages.values()].map((t) => t.setViewportSize(viewport)))
    }
    // Resizing the panel during approval preserves the same DOM handles.
    // The target below is remeasured and checked again before execution.
  } else if (action !== 'read' && action !== 'frame') {
    check(p, 'Страница закрыта')
    if (!agent && a.tab != null) check(active === a.tab, 'Вкладка изменилась')
    const x = clamp(a.x, 0, viewport.width - 1),
      y = clamp(a.y, 0, viewport.height - 1)
    const options = { waitUntil: 'domcontentloaded' }
    if (ref) {
      const m = await ref.handle.evaluate(label)
      check(
        !m.secret && m.text === ref.meta.text && m.role === ref.meta.role && m.type === ref.meta.type,
        'Элемент изменился. Обновите список.',
      )
      if (action === 'click') await ref.handle.click()
      if (action === 'hover') await ref.handle.hover()
      if (action === 'fill') await ref.handle.fill(a.text)
      if (action === 'select') await ref.handle.selectOption(a.text)
    } else if (action === 'reload') await p.reload(options)
    else if (action === 'back') await p.goBack(options)
    else if (action === 'forward') await p.goForward(options)
    else if (action === 'close') await p.close()
    else if (action === 'click') {
      await p.mouse.click(x, y, { clickCount: a.double ? 2 : 1 })
      typing = await p
        .evaluate(() => {
          const el = document.activeElement
          return el?.isContentEditable || el?.matches('input,textarea')
        })
        .catch(() => false)
    } else if (action === 'find') {
      check(typeof a.text === 'string' && a.text.length <= 180)
      found = await p.evaluate(
        ({ text, back }) => window.find(text, false, back, true, false, false, false),
        { text: a.text, back: !!a.back },
      )
    } else if (action === 'move') await p.mouse.move(x, y)
    else if (action === 'drag') {
      await p.mouse.move(x, y)
      await p.mouse.down()
      try {
        await p.mouse.move(clamp(a.toX, 0, viewport.width - 1), clamp(a.toY, 0, viewport.height - 1), {
          steps: 10,
        })
      } finally {
        await p.mouse.up()
      }
      selectionText = await p
        .evaluate(() => {
          if (document.activeElement?.matches('input,textarea,[contenteditable]')) return ''
          return String(getSelection()).trim().slice(0, 16000)
        })
        .catch(() => '')
    } else if (action === 'key') {
      check(typeof a.key === 'string' && a.key.length <= 40)
      if (agent)
        check(
          !(await p.evaluate(() => document.activeElement?.matches('input[type=password],input[type=file]'))),
        )
      await p.keyboard.press(a.key)
    } else if (action === 'type') {
      check(typeof a.text === 'string' && a.text.length <= 16000)
      await p.keyboard.insertText(a.text)
    } else if (action === 'scroll') {
      await p.mouse.move(agent ? viewport.width / 2 : x, agent ? viewport.height / 2 : y)
      await p.mouse.wheel(clamp(a.dx, -6000, 6000), clamp(a.dy, -6000, 6000))
    } else if (action === 'pick') {
      const handle = await p.evaluateHandle(({ x, y }) => document.elementFromPoint(x, y), { x, y })
      const m = await handle.evaluate(label)
      const style = await handle.evaluate((el) => {
        const s = getComputedStyle(el)
        return [s.display, s.fontSize, s.fontFamily.split(',')[0], s.color].join(' · ')
      })
      await handle.dispose()
      check(!m.secret, 'Закрытое поле')
      return { selection: { ...m, style: clean(style) } }
    } else throw Error('Неизвестное действие')
  }
  if (!['read', 'frame', 'move', 'size'].includes(action)) epoch++
  if (agent) {
    if (focused() && action !== 'read') await focused().waitForTimeout(220)
    const status = action === 'find' ? (found ? 'Match found.\n' : 'No match.\n') : ''
    return { text: status + (await inspect(a.task)) }
  }
  if (['move', 'scroll', 'type', 'key'].includes(action)) return { input: true }
  const tab = active
  p = focused()
  const grant = publicGrants.get(p)
  const documentInfo = () => paired ? {} : {
    document: grant && focused() === p && publicGrants.get(p) === grant &&
      new URL(where(p)).origin === grant.origin ? grant.id : null,
  }
  const image = await frameFor(p, a)
  if (action === 'frame' && a.fast && a.tab === tab && !pending && Date.now() - lastTitles < 230)
    return { patch: true, tab, ...image, ...documentInfo() }
  lastTitles = Date.now()
  let target
  if (pending?.ref && pending.epoch === epoch && observations.get(pending.a.task)?.page === p) {
    const m = await pending.ref.handle.evaluate(label).catch(() => null)
    if (m && !m.secret && m.w > 0 && m.h > 0 && m.text === pending.ref.meta.text) {
      target = { ticket: pending.ticket, action: pending.caption, x: m.x, y: m.y, w: m.w, h: m.h }
    }
  }
  return {
    tabs: await tabs(),
    tab,
    viewport,
    target,
    found,
    typing,
    selectionText,
    ...image,
    ...documentInfo(),
  }
}
function autoScope() {
  const current = focused()
  if (!current || process.argv[3] === 'remote') return null
  try {
    const u = new URL(where(current))
    if (isLocal(u) && allowedLocal.has(u.origin)) return JSON.stringify([active, u.origin])
    const grant = publicGrants.get(current)
    if (grant?.origin === u.origin) return JSON.stringify([active, u.origin, grant.id])
  } catch {}
  return null
}
async function publicObservation(cmd, scope) {
  check(publicReadActions.has(cmd.a.action))
  const p = focused()
  const origin = publicGrants.get(p)?.origin
  const samePage = () => check(focused() === p && autoScope() === scope, 'Browser page changed; reopen it to grant access.')
  samePage()
  if (cmd.a.action === 'scroll') {
    const moved = await p.evaluate(({ dx, dy, origin }) => {
      if (location.origin !== origin) return false
      window.scrollBy({ left: dx, top: dy, behavior: 'instant' })
      return true
    }, { origin, dx: clamp(cmd.a.dx, -3500, 3500), dy: clamp(cmd.a.dy, -3500, 3500) })
    check(moved, 'Browser page changed; reopen it to grant access.')
    samePage()
    epoch++
  }
  try {
    const { text, body } = await inspect(cmd.a.task, p)
    samePage()
    const status = cmd.a.action !== 'find' ? '' :
      body.toLowerCase().includes(cmd.a.text.trim().toLowerCase()) ? 'Match found.\n' : 'No match.\n'
    return { text: status + text }
  } catch (error) {
    observations.delete(cmd.a.task)
    throw error
  }
}
async function rpc({ kind, args }) {
  if (kind === 'scope') return { scope: autoScope() }
  if (kind === 'probe') {
    await start()
    const page = await context.newPage()
    try {
      const ok = await page.evaluate(() => document.body != null && location.href === 'about:blank')
      return { ok, version: browser.version(), node: process.versions.node, bundled: !!process.argv[4] }
    } finally {
      await page.close().catch(() => {})
    }
  }
  if (kind === 'preview') {
    // Translate common provider spellings before rendering the exact action for approval.
    const a = { ...args }
    if (a.action === 'navigate') a.action = 'open'
    if (a.action === 'type' && a.id != null) a.action = 'fill'
    if (a.action === 'switch') a.id ??= a.tab
    if (/^[1-9][0-9]{0,5}$/.test(String(a.id))) a.id = Number(a.id)
    if (a.action === 'find') a.text ??= a.query
    if (a.action === 'select') a.text ??= a.value
    pending = describe(a)
    previews.set(pending.ticket, pending)
    if (previews.size > 8) previews.delete(previews.keys().next().value)
    const eligible = publicGrants.has(focused())
      ? publicReadActions.has(a.action)
      : ['read', 'find', 'scroll', 'hover', 'click', 'fill', 'select'].includes(a.action)
    return { ticket: pending.ticket, details: pending.details, scope: eligible ? autoScope() : null }
  }
  if (kind === 'execute') {
    const cmd = previews.get(args.ticket)
    previews.delete(args.ticket)
    if (pending === cmd) pending = null
    check(cmd && cmd.ticket === args.ticket && cmd.epoch === epoch, 'Вкладка изменилась. Действие отменено.')
    await start()
    if (args.scope != null) {
      check(typeof args.scope === 'string' && args.scope === autoScope(), 'Browser page changed; reopen it to grant access.')
      if (publicGrants.has(focused())) return publicObservation(cmd, args.scope)
    }
    return run(cmd.a, true, cmd.ref)
  }
  check(kind === 'human')
  if (args.action === 'frame' && !context) return { tabs: [] }
  await start(args.density)
  return run(args, false)
}
;(async () => {
  for await (const line of readline.createInterface({ input: process.stdin })) {
    try {
      const value = await rpc(JSON.parse(line))
      process.stdout.write(JSON.stringify({ value }) + '\n')
    } catch (e) {
      const message = e.message.includes('browserType.launch')
        ? e.name === 'TimeoutError' || /timeout/i.test(e.message.split('\n')[0])
          ? 'Chromium startup timed out. Check available memory and try again.'
          : 'Не удалось запустить Chromium. Проверьте установку Chrome.'
        : clean(e.message.split('\n')[0], 320)
      process.stdout.write(JSON.stringify({ error: message }) + '\n')
    }
  }
})()
