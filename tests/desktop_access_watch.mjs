import test from 'node:test'
import assert from 'node:assert/strict'
import { desktopAccessWatch } from '../ui/desktop-access-watch.js'

const flush = () => new Promise(resolve => setImmediate(resolve))
function fixture() {
  const page = new EventTarget(), win = new EventTarget(), modal = new EventTarget()
  const f = {reads: [], events: [], trusted: false, owner: true, focused: true, timer: null}
  modal.open = true
  page.hidden = false
  page.hasFocus = () => f.focused
  Object.assign(f, {page, win, modal, focus: () => win.dispatchEvent(new Event('focus')),
    tick: () => f.timer?.(), close: () => {modal.open = false; modal.dispatchEvent(new Event('close'))}})
  const watch = desktopAccessWatch({scope: () => modal.open && f.owner,
    page, win, modal, every: fn => (f.timer = fn), clear: () => {f.timer = null},
    read: signal => { f.reads.push(signal); return f.read ? f.read() : {trusted: f.trusted} },
    show: () => f.events.push('waiting'), ready: () => f.events.push('ready'), failed: () => f.events.push('failed')})
  return Object.assign(f, {watch})
}
test('manual macOS grant: focus promotes to chooser exactly once; Mac is not operating a target', async () => {
  const f = fixture(); f.watch.start(); await flush()
  assert.deepEqual(f.events, ['waiting'])
  f.focused = false; f.trusted = true; f.tick(); await flush()
  assert.equal(f.reads.length, 1)
  f.focused = true; f.focus(); f.focus(); await flush()
  assert.deepEqual(f.events, ['waiting','ready']); assert.equal(f.timer, null)
  f.tick(); f.focus(); await f.watch.interact(); assert.equal(f.reads.length, 2)
})
test('delayed native signal is handled by a visible foreground tick, hidden pages make no calls', async () => {
  const f = fixture(); f.watch.start(); await flush()
  f.page.hidden = true; f.trusted = true; f.tick(); f.focus(); await flush()
  assert.equal(f.reads.length, 1)
  f.page.hidden = false; f.tick(); await flush(); assert.deepEqual(f.events, ['waiting', 'ready'])
})
for (const invalidate of ['close','scope','replacement']) {
  test('stale in-flight approval is discarded on '+invalidate, async () => {
    const f = fixture(); let resolve; f.read = () => new Promise(r => {resolve=r})
    f.watch.start(); f.focus(); f.tick(); await f.watch.interact(); assert.equal(f.reads.length, 1)
    if (invalidate === 'close') f.close()
    else if (invalidate === 'scope') { f.owner = false; f.watch.valid() }
    else f.watch.stop()
    assert.ok(f.reads[0].aborted); assert.equal(f.timer, null)
    resolve({trusted:true}); await flush(); assert.deepEqual(f.events, [])
  })
}
test('transport failure and malformed values never grant, retry recovers', async () => {
  const f = fixture(); f.read = () => Promise.reject(Error('offline')); f.watch.start(); await flush()
  f.read = () => ({trusted:'true'}); await f.watch.interact()
  f.read = () => ({trusted:true}); await f.watch.interact()
  assert.deepEqual(f.events, ['failed','failed','ready'])
})
