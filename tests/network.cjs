// Local-only policy test. Load the embedded worker without its stdin loop.
const assert = require('node:assert/strict')
const http = require('node:http')
const fs = require('node:fs')
const vm = require('node:vm')
const { isIP } = require('node:net')
const source = fs.readFileSync(require.resolve('../src/browser.cjs'), 'utf8')
function worker(remote = false, answers = []) {
  const env = {
    require(name) {
      if (name === 'node:dns') return { promises: { lookup: async () => answers } }
      return require(name)
    },
    process: {
      argv: ['node', require.resolve('playwright-core'), '127.0.0.1:9123', remote ? 'remote' : 'owner'],
      env: {},
    },
    URL,
    Buffer,
    console,
    setTimeout,
    clearTimeout,
  }
  return vm.runInNewContext(
    source.slice(0, source.indexOf('async function stop()')) +
      '\n;({destination,publicAddress,allowedLocal,browserEgress,start,context:()=>context,close:()=>browser.close(),localNavigation})',
    env,
  )
}
async function main() {
  const a = worker()
  const blocked = [
    '10.1.1.1',
    '192.168.1.2',
    '127.0.0.1',
    '169.254.1.3',
    '100.64.1.2',
    '::1',
    '::ffff:127.0.0.1',
    'fd00::1',
    'fe80::1',
    '2001:db8::5',
    '2002::1',
  ]
  for (const address of blocked) assert(!a.publicAddress({ address, family: isIP(address) }), address)
  const good = { address: '2606:4700:4700::1111', family: 6 }
  assert(a.publicAddress(good))
  const local = { address: '127.0.0.1', family: 4 }
  let count = 0
  const resolve = async () => (++count === 1 ? [good] : [local])
  const pin = await a.destination('https://fixture.test/', resolve)
  assert.equal(pin.address, good.address)
  assert.equal(count, 1)
  assert.equal(pin.u.hostname, 'fixture.test')
  await assert.rejects(a.destination('https://fixture.test/', resolve))
  await assert.rejects(a.destination('https://fixture.test/', async () => [good, local]))
  const device = worker(true)
  await assert.rejects(device.destination('http://fixture.test/', async () => [good]))
  await assert.rejects(device.destination('https://localhost:5000/'))
  const seen = []
  const server = http.createServer((req, res) => {
    seen.push(req.url)
    assert.equal(req.headers['proxy-authorization'], undefined)
    if (req.url === '/redirect')
      res.writeHead(302, { Location: 'http://fixture.test:' + server.address().port + '/blocked' })
    res.end('<title>Local</title>')
  })
  server.on('upgrade', (req, socket) => {
    seen.push(req.url)
    socket.destroy()
  })
  await new Promise((ok) => server.listen(0, '127.0.0.1', ok))
  const url = 'http://127.0.0.1:' + server.address().port
  const owned = worker(false, [local])
  try {
    await assert.rejects(owned.destination(url))
    owned.allowedLocal.add(url)
    await owned.start()
    const page = await owned.context().newPage()
    owned.localNavigation.set(page, url)
    await page.goto(url + '/allowed')
    assert(seen.includes('/allowed'))
    const sw = await page.evaluate(async () => {
      try {
        const r = await navigator.serviceWorker.register('/sw.js')
        return !!r
      } catch {
        return false
      }
    })
    assert(!sw)
    await page.evaluate(
      () =>
        new Promise((resolve) => {
          const ws = new WebSocket('ws://' + location.host + '/socket')
          ws.onclose = () => resolve()
          ws.onerror = () => resolve()
          setTimeout(resolve, 1500)
        }),
    )
    assert(!seen.includes('/socket'))
    assert(!seen.includes('/sw.js'))
    await assert.rejects(page.goto(url + '/redirect', { timeout: 4000 }))
    assert(seen.includes('/redirect'))
    assert(!seen.includes('/blocked'))
    // Revoke at the connection boundary. An implicit Chromium loopback bypass
    // would still reach the fixture when routing is removed for this check.
    await owned.context().unrouteAll()
    owned.allowedLocal.clear()
    const checkPage = await owned.context().newPage()
    await assert.rejects(checkPage.goto(url + '/direct', { timeout: 4000 }))
    assert(!seen.includes('/direct'))
    console.log('Network PASS · numeric selection, device scope, redirects, service worker, loopback proxy')
  } finally {
    server.closeAllConnections()
    server.close()
    if (owned.context()) await owned.close()
  }
}
main().catch((e) => {
  console.error(e)
  process.exitCode = 1
})
