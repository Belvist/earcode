import { ensureSyntaxTree, syntaxTree, foldedRanges, unfoldEffect } from '@codemirror/language'
import { EditorView } from '@codemirror/view'
import { highlightTree, tagHighlighter } from '@lezer/highlight'
import { icon, esc } from './render.js'

const definitions = new Map([
  ['StructItem', 'struct'],
  ['StructSpecifier', 'struct'],
  ['ClassDefinition', 'class'],
  ['ClassDeclaration', 'class'],
  ['ClassSpecifier', 'class'],
  ['InterfaceDeclaration', 'interface'],
  ['EnumItem', 'enum'],
  ['EnumDeclaration', 'enum'],
  ['TraitItem', 'trait'],
  ['TypeItem', 'type'],
  ['TypeAliasDeclaration', 'type'],
  ['TypeSpec', 'type'],
  ['ImplItem', 'impl'],
  ['ConstItem', 'const'],
  ['StaticItem', 'static'],
  ['FunctionItem', 'fn'],
  ['FunctionDecl', 'fn'],
  ['FunctionDefinition', 'fn'],
  ['FunctionDeclaration', 'fn'],
  ['MethodDeclaration', 'method'],
  ['MethodDecl', 'method'],
])
const symbolIcons = {
  fn: 'SquareFunction',
  method: 'SquareFunction',
  type: 'Type',
  class: 'Boxes',
  impl: 'Component',
  struct: 'Box',
  enum: 'Brackets',
  const: 'Variable',
  static: 'Variable',
  trait: 'Component',
  interface: 'Braces',
}
const names = new Set([
  'VariableName',
  'PropertyDefinition',
  'VariableDefinition',
  'BoundIdentifier',
  'DefName',
  'TypeIdentifier',
  'Identifier',
  'FieldIdentifier',
])
function getName(node) {
  for (let child = node.firstChild; child; child = child.nextSibling) {
    if (names.has(child.name)) return child
    if (['FunctionDeclarator', 'GenericType', 'ScopedTypeIdentifier'].includes(child.name))
      return getName(child)
  }
}
function symbols(doc, tree) {
  const result = []
  let parentEnd = 0
  tree.iterate({
    enter(ref) {
      if (result.length >= 600) return false
      let kind = definitions.get(ref.name)
      if (ref.name === 'VariableDeclaration' && ref.node.getChild('ArrowFunction')) kind = 'fn'
      if (!kind) return
      const node = getName(ref.node)
      if (!node) return
      const name = doc.sliceString(node.from, Math.min(node.to, node.from + 96))
      const nested = ref.from < parentEnd
      const line = doc.lineAt(node.from).number
      if (!nested) parentEnd = ref.to
      // A jump lands in the indentation before the first token.
      result.push({ kind, name, nested, line, from: doc.lineAt(ref.from).from, to: ref.to })
      if (['fn', 'method'].includes(kind)) return false
    },
  })
  return result
}

export function symbolRow(s) {
  return `<button type="button" class="symbol row ${s.nested ? 'member' : ''}" data-do="jump" data-value="${s.line}" title="${s.kind} ${esc(s.name)} · Строка ${s.line}">${icon(symbolIcons[s.kind], 14, 'kind-' + s.kind)}<span>${s.kind === 'impl' ? 'impl ' : ''}${esc(s.name)}</span><small>${s.line}</small></button>`
}

// Map logical lines to a strip of syntax tokens. The canvas stays viewport-sized
// even when the file contains many more lines than fit in the strip.
export function navigatorFor(view, colors) {
  const root = document.getElementById('outline')
  const list = document.getElementById('symbols')
  const map = document.getElementById('mini')
  const canvas = map.querySelector('canvas')
  const thumb = map.querySelector('span')
  const highlighter = tagHighlighter(
    colors.filter((spec) => spec.color).map(({ tag, color }) => ({ tag, class: color.slice(4, -1) })),
  )
  let items = [],
    runs = [],
    lineHeight = 2,
    offset = 0,
    frame = 0,
    dirty = true,
    disposed = false,
    lastActive = null,
    lastLine = 0
  const scroller = view.scrollDOM
  const mapWidth = 88
  function parse() {
    if (disposed) return
    const { state } = view
    const doc = state.doc
    const tree = ensureSyntaxTree(state, Math.min(doc.length, 150000), 500) || syntaxTree(state)
    items = symbols(doc, tree)
    root.hidden = !items.length
    list.innerHTML = items.map(symbolRow).join('')
    lastActive = null
    runs = []
    let pos = 0
    function add(from, to, style) {
      if (from >= to) return
      for (let i = from; i < to;) {
        const line = doc.lineAt(i)
        const end = Math.min(line.to, line.from + mapWidth, to)
        if (i < end) {
          const part = doc.sliceString(i, end)
          for (const match of part.matchAll(/\S+/g)) {
            ;(runs[line.number - 1] ??= []).push([i - line.from + match.index, match[0].length, style])
          }
        }
        i = line.to + 1
      }
    }
    const end = Math.min(200000, doc.length)
    highlightTree(
      tree,
      highlighter,
      (from, to, classes) => {
        add(pos, from, '--normal')
        add(from, to, classes.split(' ').at(-1))
        pos = to
      },
      0,
      end,
    )
    add(pos, doc.length, '--normal')
    dirty = true
    schedule()
    if (tree.length < doc.length) {
      clearTimeout(timer)
      timer = setTimeout(parse, 60)
    }
  }
  function go(n) {
    if (!Number.isFinite(n)) return
    const line = view.state.doc.line(Math.max(1, Math.min(view.state.doc.lines, n)))
    const effects = [EditorView.scrollIntoView(line.from, { y: 'center' })]
    foldedRanges(view.state).between(line.from, line.from, (from, to) =>
      effects.push(unfoldEffect.of({ from, to })),
    )
    view.dispatch({ selection: { anchor: line.from }, effects })
    view.focus()
  }
  function draw() {
    frame = 0
    if (disposed || !scroller.clientHeight) return
    const { doc, selection } = view.state
    const cursor = selection.main.head
    const selected = items.findLast((s) => s.from <= cursor && s.to >= cursor)
    if (selected !== lastActive) {
      list.querySelector('.current')?.classList.remove('current')
      const row = selected && list.children[items.indexOf(selected)]
      if (row) {
        row.classList.add('current')
        if (
          row.offsetTop < list.scrollTop ||
          row.offsetTop + row.offsetHeight > list.scrollTop + list.clientHeight
        )
          list.scrollTop = row.offsetTop - list.clientHeight / 3
      }
      const path = document.getElementById('pathSymbol')
      if (path)
        path.innerHTML = selected
          ? icon('ChevronRight', 11) + icon(symbolIcons[selected.kind], 13) + esc(selected.name)
          : ''
      lastActive = selected
    }
    const h = map.clientHeight
    if (!h || !map.clientWidth) return
    const first =
      doc.lineAt(view.lineBlockAtHeight(Math.max(0, scroller.scrollTop - view.documentPadding.top)).from)
        .number - 1
    const last = doc.lineAt(
      view.lineBlockAtHeight(scroller.scrollTop + scroller.clientHeight - view.documentPadding.top).to,
    ).number
    lineHeight = Math.max(0.85, Math.min(2.5, h / doc.lines))
    const progress = scroller.scrollTop / Math.max(1, scroller.scrollHeight - scroller.clientHeight)
    const nextOffset = Math.max(0, Math.round(progress * Math.max(0, doc.lines - h / lineHeight)))
    const thumbHeight = Math.min(h, Math.max(12, (last - first) * lineHeight))
    thumb.style.height = thumbHeight + 'px'
    thumb.style.top = Math.max(0, Math.min(h - thumbHeight, (first - nextOffset) * lineHeight)) + 'px'
    const current = doc.lineAt(cursor).number
    if (!dirty && offset === nextOffset && current === lastLine) return
    offset = nextOffset
    lastLine = current
    dirty = false
    const scale = Math.min(2, devicePixelRatio || 1)
    canvas.width = Math.round(map.clientWidth * scale)
    canvas.height = Math.round(h * scale)
    const ctx = canvas.getContext('2d')
    ctx.scale(canvas.width / mapWidth, scale)
    const computed = getComputedStyle(map)
    const palette = new Map()
    const count = Math.ceil(h / lineHeight)
    for (let i = 0; i < count; i++) {
      if (!runs[i + offset]) continue
      for (const [x, w, style] of runs[i + offset]) {
        if (!palette.has(style))
          palette.set(style, computed.getPropertyValue(style).trim() || computed.color)
        ctx.fillStyle = palette.get(style)
        ctx.globalAlpha = style === '--normal' ? 0.46 : 0.8
        ctx.fillRect(
          x,
          Math.round(i * lineHeight * scale) / scale,
          Math.max(0.8, w - 0.35),
          Math.max(0.7, lineHeight * 0.63),
        )
      }
    }
    ctx.globalAlpha = 0.42
    ctx.fillStyle = computed.color
    ctx.fillRect(0, (current - offset - 1) * lineHeight, mapWidth, 1)
  }
  function schedule() {
    if (!disposed && !frame) frame = requestAnimationFrame(draw)
  }
  function repaint() {
    dirty = true
    schedule()
  }
  function seek(event) {
    const line = Math.floor((event.clientY - map.getBoundingClientRect().top) / lineHeight) + offset + 1
    go(line)
  }
  map.onpointerdown = (e) => {
    if (e.button !== 0) return
    e.preventDefault()
    map.setPointerCapture(e.pointerId)
    seek(e)
  }
  map.onpointermove = (e) => {
    if (map.hasPointerCapture(e.pointerId)) seek(e)
  }
  map.onwheel = (e) => {
    e.preventDefault()
    scroller.scrollBy({ top: e.deltaY })
  }
  map.onkeydown = (e) => {
    const key = e.key
    if (key === 'ArrowDown' || key === 'ArrowUp') {
      e.preventDefault()
      go(view.state.doc.lineAt(view.state.selection.main.head).number + (key === 'ArrowUp' ? -1 : 1))
    }
  }
  const observer = new ResizeObserver(repaint)
  observer.observe(map)
  observer.observe(scroller)
  scroller.addEventListener('scroll', schedule)
  let timer
  parse()
  return {
    go,
    lines: () => view.state.doc.lines,
    items: () => items,
    repaint,
    update(changed) {
      if (changed) {
        clearTimeout(timer)
        timer = setTimeout(parse, 135)
      }
      schedule()
    },
    destroy() {
      disposed = true
      clearTimeout(timer)
      cancelAnimationFrame(frame)
      observer.disconnect()
      scroller.removeEventListener('scroll', schedule)
      list.replaceChildren()
      root.hidden = true
    },
  }
}
