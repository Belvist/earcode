// Project a family of twisted toroidal curves. The same surface works on a
// narrow phone and on a retina desktop without shipping a film or a texture.
export function orbit(canvas) {
  const ctx = canvas.getContext('2d')
  const reduce = matchMedia('(prefers-reduced-motion: reduce)')
  let time = 0,
    prev = 0,
    next = 0,
    width = 0,
    height = 0,
    density = 1
  let x = 0,
    y = 0,
    targetX = 0,
    targetY = 0,
    velocityX = 0,
    velocityY = 0
  const { sin, cos, PI } = Math,
    tau = 2 * PI
  const segments = 320
  const ring = Array.from({ length: segments + 1 }, (_, i) => {
    const t = (tau * i) / segments
    return { c: cos(t), s: sin(t), t, twist: 3 * t }
  })
  let visible = false
  function paint() {
    if (!width || !height) return
    const side = Math.min(width * 0.91, height * 1.15)
    ctx.setTransform(density, 0, 0, density, 0, 0)
    ctx.clearRect(0, 0, width, height)
    ctx.translate(width / 2, height / 2)
    const dark = document.documentElement.classList.contains('dark')
    ctx.strokeStyle = dark ? '#fff' : '#080808'
    const tilt = 0.78 + sin(time * 0.45) * 0.12 + y * 0.6
    const turn = -0.55 + x * 0.6 + sin(time * 0.41) * 0.11
    const cosa = cos(tilt),
      sina = sin(tilt),
      cosb = cos(turn),
      sinb = sin(turn)
    const phase = time * 0.48 + x
    const points = ring.map(({ c, s, t, twist }) => {
      const flow = phase + twist
      const bend = 0.22 * sin(flow) + 0.075 * sin(t * 2 - phase * 0.68)
      const radius = 0.724 + 0.083 * cos(flow) - 0.042 * sin(2 * t + phase)
      const angle = 2 * t + phase * 0.85 + 0.26 * sin(3 * t - phase)
      const a = cos(angle),
        b = sin(angle)
      const major = 0.295 + 0.055 * sin(2 * t - phase)
      const minor = 0.084 + 0.038 * cos(3 * t + phase)
      return [c, s, bend, radius, a * major, b * major, -b * minor, a * minor]
    })
    const count = width < 490 ? 87 : 126
    ctx.lineWidth = 0.73
    ctx.lineCap = 'round'
    for (let i = 0; i < count; i++) {
      const phi = (i * tau) / count
      const u = cos(phi),
        v = sin(phi)
      ctx.globalAlpha = 0.14 + 0.59 * Math.pow(0.5 + 0.5 * cos(phi * 2 + 0.6), 3)
      ctx.setLineDash(i % 7 === 0 ? [] : [0.42, 1.75 + 1.35 * (0.5 + v * 0.5)])
      ctx.lineDashOffset = time * 4 + i * 0.73
      ctx.beginPath()
      for (let j = 0; j <= segments; j++) {
        const [c, s, z, r, a, b, d, e] = points[j]
        const R = r + u * a + v * d
        const Z = z + u * b + v * e
        const px = c * R,
          py = s * R * cosa - Z * sina
        const zoom = (side * 0.435) / (1 + (s * R * sina + Z * cosa) * 0.17)
        const X = zoom * (px * cosb - py * sinb),
          Y = zoom * (px * sinb + py * cosb)
        if (j === 0) ctx.moveTo(X, Y)
        else ctx.lineTo(X, Y)
      }
      ctx.stroke()
    }
    ctx.globalAlpha = 1
  }
  function frame(now) {
    next = 0
    if (!visible || document.hidden) return
    const dt = Math.min(0.075, (now - prev) / 1000)
    if (dt > 0.052 || reduce.matches) {
      velocityX += (targetX - x) * 0.18
      velocityY += (targetY - y) * 0.18
      x += velocityX *= 0.65
      y += velocityY *= 0.65
      prev = now
      if (!reduce.matches) time += dt
      paint()
    }
    if (!reduce.matches) next = requestAnimationFrame(frame)
  }
  function wake() {
    if (!next && visible && !document.hidden) next = requestAnimationFrame(frame)
  }
  new ResizeObserver(([{ contentRect: rect }]) => {
    width = rect.width
    height = rect.height
    density = Math.min(2, devicePixelRatio || 1)
    canvas.width = Math.round(width * density)
    canvas.height = Math.round(height * density)
    paint()
    wake()
  }).observe(canvas)
  new IntersectionObserver(([entry]) => {
    visible = entry.isIntersecting
    wake()
  }).observe(canvas)
  canvas.addEventListener('pointermove', (e) => {
    if (reduce.matches) return
    targetX = e.offsetX / width - 0.5
    targetY = e.offsetY / height - 0.5
  })
  canvas.addEventListener('pointerleave', () => {
    targetX = targetY = 0
  })
  reduce.addEventListener('change', wake)
  document.addEventListener('visibilitychange', wake)
  new MutationObserver(paint).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['class'],
  })
}
