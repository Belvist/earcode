// Observer for a single, still-owned permissions dialog. Checking never opens
// Settings, changes permissions, chooses an app, or acts on the desktop.
export function desktopAccessWatch({scope, modal, page, win, read, show, ready, failed,
                                    every = setInterval, clear = clearInterval}) {
  const lifetime = new AbortController()
  const signal = lifetime.signal
  let timer, checking = false
  function stop() {
    if (signal.aborted) return
    lifetime.abort()
    clear(timer)
  }
  function valid() {
    if (!scope()) stop()
    return !signal.aborted
  }
  async function check() {
    if (!valid() || checking || page.hidden) return
    checking = true
    try {
      const access = await read(signal)
      if (!valid()) return
      if (access?.trusted === true) { stop(); ready(); return }
      if (access?.trusted !== false) throw Error('Invalid permission status')
      show(access)
    } catch {
      if (valid()) failed()
    } finally { checking = false }
  }
  const refresh = () => { if (valid() && !page.hidden && page.hasFocus()) void check() }
  function start() {
    modal.addEventListener('close', () => { if (!modal.open || !scope()) stop() }, {signal})
    win.addEventListener('focus', refresh, {signal})
    page.addEventListener('visibilitychange', refresh, {signal})
    timer = every(refresh, 2000)
    void check()
  }
  return {start, stop, valid, interact: check}
}
