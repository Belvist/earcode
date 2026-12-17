import { message } from './messages.js'
import fileIcons from './file-icons.js'
import {
  FlaskConical,
  UsersRound,
  Globe,
  Columns2,
  Monitor,
  Camera,
  SplitSquareHorizontal,
  PanelTop,
  Shield,
  MousePointer2,
  ArrowUpRight,
  History,
  Trash,
  Link2,
  Scan,
  MoveHorizontal,
  ArrowLeft,
  PanelBottom,
  ListCollapse,
  FolderClosed,
  ListFilter,
  ChevronsUpDown,
  TextSearch,
  Map as MapIcon,
  ArrowDown,
  AtSign,
  CircleDot,
  Boxes,
  Brackets,
  Hash,
  Variable,
  SquareFunction,
  Type,
  Component,
  Binary,
  FileDiff,
  ListTree,
  MonitorSmartphone,
  Smartphone,
  ShieldCheck,
  Wifi,
  Zap,
  LockKeyhole,
  LogOut,
  SquarePen,
  GitCompare,
  WrapText,
  Maximize2,
  Minimize2,
  TextSelect,
  PanelLeft,
  PanelRight,
  Menu,
  SquareTerminal,
  Folder,
  FolderOpen,
  FolderPlus,
  Settings,
  Trash2,
  RefreshCw,
  ChevronUp,
  ChevronDown,
  ChevronRight,
  ArrowUp,
  ArrowRight,
  CornerDownLeft,
  Plus,
  Minus,
  Search,
  Ellipsis,
  Sun,
  Moon,
  MessageSquare,
  BookOpen,
  CodeXml,
  X,
  Check,
  Copy,
  Play,
  LoaderCircle,
  RotateCcw,
  Square,
  File,
  FileCode,
  FileText,
  Braces,
  FileJson,
  Box,
  ListChecks,
  MessagesSquare,
  Paperclip,
  Pencil,
  Save,
  Cpu,
  GitBranch,
  Undo2,
  Terminal,
  FilePenLine,
  FilePlus2,
  FileSearch,
  SlidersHorizontal,
  FileCog,
  Image,
  Network,
} from 'lucide'
import { marked } from 'marked'
import DOMPurify from 'dompurify'
import hljs from 'highlight.js/lib/core'
import rust from 'highlight.js/lib/languages/rust'
import javascript from 'highlight.js/lib/languages/javascript'
import typescript from 'highlight.js/lib/languages/typescript'
import python from 'highlight.js/lib/languages/python'
import css from 'highlight.js/lib/languages/css'
import xml from 'highlight.js/lib/languages/xml'
import bash from 'highlight.js/lib/languages/bash'
import json from 'highlight.js/lib/languages/json'
import ini from 'highlight.js/lib/languages/ini'
import go from 'highlight.js/lib/languages/go'
import cpp from 'highlight.js/lib/languages/cpp'
import swift from 'highlight.js/lib/languages/swift'
import sql from 'highlight.js/lib/languages/sql'
import diff from 'highlight.js/lib/languages/diff'
const icons = {
  FlaskConical,
  UsersRound,
  Globe,
  Columns2,
  Monitor,
  Camera,
  SplitSquareHorizontal,
  PanelTop,
  Shield,
  MousePointer2,
  ArrowUpRight,
  History,
  Trash,
  Link2,
  Scan,
  MoveHorizontal,
  ArrowLeft,
  PanelBottom,
  ListCollapse,
  FolderClosed,
  ListFilter,
  ChevronsUpDown,
  TextSearch,
  MapIcon,
  ArrowDown,
  AtSign,
  CircleDot,
  Boxes,
  Brackets,
  Hash,
  Variable,
  SquareFunction,
  Type,
  Component,
  Binary,
  FileDiff,
  ListTree,
  MonitorSmartphone,
  Smartphone,
  ShieldCheck,
  Wifi,
  Zap,
  LockKeyhole,
  LogOut,
  SquarePen,
  GitCompare,
  WrapText,
  Maximize2,
  Minimize2,
  TextSelect,
  PanelLeft,
  PanelRight,
  Menu,
  SquareTerminal,
  Folder,
  FolderOpen,
  FolderPlus,
  Settings,
  Trash2,
  RefreshCw,
  ChevronUp,
  ChevronDown,
  ChevronRight,
  ArrowUp,
  ArrowRight,
  CornerDownLeft,
  Plus,
  Minus,
  Search,
  Ellipsis,
  Sun,
  Moon,
  MessageSquare,
  BookOpen,
  CodeXml,
  X,
  Check,
  Copy,
  Play,
  LoaderCircle,
  RotateCcw,
  Square,
  File,
  FileCode,
  FileText,
  Braces,
  FileJson,
  Box,
  ListChecks,
  MessagesSquare,
  Paperclip,
  Pencil,
  Save,
  Cpu,
  GitBranch,
  Undo2,
  Terminal,
  FilePenLine,
  FilePlus2,
  FileSearch,
  SlidersHorizontal,
  FileCog,
  Image,
  Network,
}
for (const [name, lang] of Object.entries({
  rust,
  javascript,
  typescript,
  python,
  css,
  xml,
  bash,
  json,
  ini,
  go,
  cpp,
  swift,
  sql,
  diff,
}))
  hljs.registerLanguage(name, lang)
export const esc = (s) =>
  String(s ?? '')
    .replaceAll('&', '&amp;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
export const icon = (name, size = 18, cl = '') =>
  `<svg aria-hidden="true" width="${size}" height="${size}" class="${cl}" viewBox="0 0 24 24" stroke="currentColor" fill="none" stroke-linecap="round" stroke-linejoin="round" stroke-width="1.8">${(
    icons[name] || File
  )
    .map(
      ([tag, a]) =>
        `<${tag} ${Object.entries(a)
          .map(([k, v]) => `${k}="${v}"`)
          .join(' ')}/>`,
    )
    .join('')}</svg>`
export const btn = (op, ic, title, value = '', content = '') =>
  `<button type="button" data-do="${op}" data-value="${esc(value)}" title="${esc(title)}" aria-label="${esc(title)}">${icon(ic, 16)}${content}</button>`
export const nameOf = (path) => path.split(/[\\/]/).pop()
export const modelName = (s) => (s === 'qwen4-35b' ? 'Qwen4 35B' : s)
export function modelIcon(model) {
  if (!/qwen/i.test(model)) return icon('Cpu', 17)
  return `<svg width="18" height="18" viewBox="0 0 32 32" fill="#999999" aria-hidden="true">${[0, 120, 240].map((r) => `<path transform="rotate(${r} 16 16)" d="M16 0 22 9.8h7.6l-3.3 5.6h-8L14 8l-2.1 3.5H8z"/>`).join('')}<path d="m16 12 3.4 6h-6.8Z"/></svg>`
}
const specialFiles = new Map(
  Object.entries({
    'cargo.toml': 'cargo',
    'cargo.lock': 'cargo-lock',
    'package.json': 'npm',
    'package-lock.json': 'npm-lock',
    '.gitignore': 'git',
    '.gitattributes': 'git',
    license: 'license',
    dockerfile: 'docker',
    makefile: 'makefile',
  }),
)
const extensions = new Map(
  Object.entries({
    rs: 'rust-alt',
    sh: 'bash',
    zsh: 'bash',
    js: 'javascript',
    ts: 'typescript',
    tsx: 'typescript-react',
    jsx: 'javascript-react',
    json: 'json',
    md: 'markdown',
    py: 'python',
    toml: 'toml',
    txt: 'text',
    yaml: 'yaml',
    yml: 'yaml',
    css: 'css',
    html: 'html',
    go: 'go',
    php: 'php',
    vue: 'vue',
    rb: 'ruby',
    rsx: 'rust-alt',
    cpp: 'cpp',
    hpp: 'cpp',
    cs: 'csharp',
    c: 'c',
    h: 'c',
    java: 'java',
    kt: 'kotlin',
    swift: 'swift',
    zig: 'zig',
    xml: 'xml',
    lua: 'lua',
    svg: 'svg',
    jpg: 'image',
    png: 'image',
    webp: 'image',
    woff2: 'font',
    ttf: 'font',
    lock: 'lock',
    m: 'c',
    plist: 'config',
  }),
)
export function fileIcon(path) {
  const file = nameOf(path).toLowerCase()
  const type = specialFiles.get(file) || extensions.get(file.split('.').pop())
  const glyph = type
    ? `<svg aria-hidden="true" viewBox="0 0 16 16" width="16" height="16">${fileIcons[type]}</svg>`
    : icon('File', 15)
  return `<i class="fileicon">${glyph}</i>`
}
// These are fixed source identifiers, never raw filenames. The definitions in
// language-logos.js are mounted once, even for a very large expanded tree.
function languageLogo(id) {
  return `<svg aria-hidden="true" class="language-logo" data-language="${id}" width="17" height="17" viewBox="0 0 128 128"><use href="#ec-${id}"/></svg>`
}
const treeKinds = new Map()
function register(suffixes, name, glyph) {
  for (const ext of suffixes.split(' ')) treeKinds.set(ext, { name, glyph })
}
for (const [suffixes, name, logo] of [
  ['js cjs mjs', 'JavaScript', 'javascript'],
  ['ts cts mts', 'TypeScript', 'typescript'],
  ['jsx', 'JavaScript JSX', 'react'],
  ['tsx', 'TypeScript JSX', 'react'],
  ['py pyw pyi', 'Python', 'python'],
  ['rs', 'Rust', 'rust'],
  ['htm html', 'HTML', 'html5'],
  ['css', 'CSS', 'css3'],
  ['bash', 'Bash', 'bash'],
  ['vue', 'Vue', 'vuejs'],
  ['swift', 'Swift', 'swift'],
  ['go', 'Go', 'go-wordmark'],
  ['cc cpp cxx hpp hxx', 'C++', 'cplusplus'],
  ['c', 'C', 'c'],
  ['cs', 'C#', 'csharp'],
  ['java', 'Java', 'java'],
  ['kt kts', 'Kotlin', 'kotlin'],
  ['zig', 'Zig', 'zig'],
  ['rb', 'Ruby', 'ruby'],
  ['lua', 'Lua', 'lua'],
  ['php', 'PHP', 'php'],
  ['dart', 'Dart', 'dart'],
  ['ex exs', 'Elixir', 'elixir'],
  ['jl', 'Julia', 'julia'],
  ['r', 'R', 'r'],
  ['hs', 'Haskell', 'haskell'],
  ['svelte', 'Svelte', 'svelte'],
  ['scala', 'Scala', 'scala'],
]) register(suffixes, name, languageLogo(logo))

// Generic formats and ambiguous extensions should not imply a particular vendor.
for (const [suffixes, name, symbol] of [
  ['json webmanifest', 'JSON', 'FileJson'],
  ['yaml yml', 'YAML', 'FileCog'],
  ['toml', 'TOML', 'FileCog'],
  ['csv', 'CSV', 'Table2'],
  ['sql', 'SQL', 'Database'],
  ['xml', 'XML', 'CodeXml'],
  ['md markdown', 'Markdown', 'FileText'],
  ['sh zsh', 'Shell', 'SquareTerminal'],
  ['h', 'C/C++', 'FileCode'],
  ['m', 'Objective-C', 'FileCode'],
]) register(suffixes, name, icon(symbol, 16, 'format-' + suffixes.split(' ')[0]))

const treeNamedKinds = new Map([
  ['package.json', 'npm · JSON'],
  ['package-lock.json', 'npm lockfile · JSON'],
  ['cargo.toml', 'Cargo · TOML'],
  ['cargo.lock', 'Cargo lockfile · TOML'],
  ['dockerfile', 'Dockerfile'],
  ['makefile', 'Makefile'],
])
export function treeFileKind(path) {
  const file = nameOf(path).toLowerCase()
  const dot = file.lastIndexOf('.')
  const ext = dot > 0 ? file.slice(dot + 1) : ''
  if (specialFiles.has(file)) return { name: treeNamedKinds.get(file) || '', glyph: fileIcon(path) }
  const known = treeKinds.get(ext)
  if (known) return known
  if (extensions.has(ext)) return { name: ext.toUpperCase(), glyph: fileIcon(path) }
  // Bare names and unfamiliar extensions do not imply a language.
  return { name: '', glyph: icon('File', 15) }
}
export function highlight(text, lang) {
  if (text.length > 90000 || !lang || !hljs.getLanguage(lang)) return esc(text)
  try {
    return hljs.highlight(text, { language: lang, ignoreIllegals: true }).value
  } catch {
    return esc(text)
  }
}
export function prose(el, text) {
  el.innerHTML = DOMPurify.sanitize(marked.parse(text, { breaks: true }), {
    ALLOWED_TAGS: [
      'p',
      'br',
      'h1',
      'h2',
      'h3',
      'h4',
      'strong',
      'em',
      'del',
      'code',
      'pre',
      'table',
      'thead',
      'tbody',
      'th',
      'td',
      'tr',
      'ul',
      'ol',
      'li',
      'hr',
      'blockquote',
    ],
    ALLOWED_ATTR: ['class'],
    ALLOW_DATA_ATTR: false,
    ALLOW_ARIA_ATTR: false,
  })
  el.querySelectorAll('[class]').forEach((node) => {
    if (node.tagName !== 'CODE' || !/^language-[a-z0-9+#-]+$/i.test(node.className))
      node.removeAttribute('class')
  })
  for (const pre of el.querySelectorAll('pre')) {
    const code = pre.querySelector('code')
    if (!code) continue
    const lang = code.className.replace('language-', '')
    code.innerHTML = highlight(code.textContent, lang)
    const block = document.createElement('div')
    block.className = 'codeblock'
    block.innerHTML = `<div class="line"><small>${esc(lang) || 'Код'}</small><div class="spacer"></div>${btn('copyCode', 'Copy', 'Копировать код', '', 'Скопировать')}</div>`
    pre.replaceWith(block)
    block.appendChild(pre)
  }
}
export const modes = {
  agent: ['Box', 'Агент', 'Читает, предлагает правки и команды'],
  plan: ['ListChecks', 'План', 'Изучает файлы и составляет план'],
  chat: ['MessageSquare', 'Чат', 'Отвечает без доступа к проекту'],
}
const actions = {
  share: ['MessageSquare', 'Заметка отправлена'],
  peer: ['MessageSquare', 'Другой агент'],
  specialist: ['Cpu', 'Рецензент'],
  consult: ['MessageSquare', 'Консультация'],
  verifier: ['ShieldCheck', 'Проверка'],
  browser: ['Globe', 'Браузер'],
  computer: ['Monitor','Компьютер'],
  team_status: ['UsersRound','Состав команды'],
  show_file: ['Monitor', 'Показать файл'],
  read: ['FileText', 'Чтение'],
  list: ['Folder', 'Файлы'],
  search: ['Search', 'Поиск'],
  run: ['SquareTerminal', 'Команда'],
  write: ['FilePenLine', 'Запись'],
  edit: ['FilePenLine', 'Правка'],
}
export const difftxt = (s) =>
  s
    .split('\n')
    .map(
      (line) =>
        `<span class="${line.startsWith('+') ? 'add' : line.startsWith('-') ? 'del' : ''}">${esc(line)}</span>`,
    )
    .join('\n')
function helperResult(s) {
  if (s.background) return ''
  const text = s.result || ''
  // A proposal is untrusted display data. Only the engine can apply it.
  if (s.role === 'implementation' && text.startsWith('Proposed edit')) {
    try {
      const change = JSON.parse(text.slice(text.indexOf('{')))
      if (change.tool === 'edit' && typeof change.old === 'string' && typeof change.new === 'string') {
        const before = change.old.split('\n').map((line) => '- ' + line)
        const after = change.new.split('\n').map((line) => '+ ' + line)
        return `<div class="proposalLabel">Предложение · ${esc(change.path)}</div><pre>${difftxt([...before, ...after].join('\n'))}</pre>`
      }
    } catch {}
  }
  return `<pre>${esc(text)}</pre>`
}
export function stepCard(s) {
  if (s.kind === 'progress') return `<div class="progressNote">${esc(s.result)}</div>`
  if (s.kind === 'instruction')
    return `<div class="user followup"><div><small>${s.state === 'skipped' ? 'Не передано модели' : 'Уточнение задачи'}</small>${esc(s.result)}</div></div>`
  if (s.kind === 'delegate' || s.kind === 'await_delegate') {
    const role = {
      explore: 'Поиск',
      architecture: 'Архитектура',
      security: 'Безопасность',
      tests: 'Тесты',
      implementation: 'Правка',
    }[s.role] || 'Помощник'
    const status = s.state === 'error' ? 'Ошибка' : s.stopped ? 'Остановлен' : s.background ? 'В работе' : 'Готово'
    const marker = s.background && !s.stopped ? icon('LoaderCircle', 15, 'spin') : icon('UsersRound', 15)
    return `<details data-helper="${esc(s.job_id || s.id)}" class="step helperStep">
      <summary>${marker}<span>${esc(role)}</span><small class="${s.state === 'error' ? 'error' : ''}">${status}</small>${icon('ChevronDown',15)}</summary>
      ${s.task ? `<div class="helperTask">${esc(s.task)}</div>` : ''}
      ${helperResult(s)}
    </details>`
  }
  if (s.state === 'skipped')
    return `<div class="step"><small>Пропущено после уточнения · ${esc(s.title)}</small></div>`
  const [ic, title] = Object.hasOwn(actions, s.kind) ? actions[s.kind] : ['File', 'Действие']
  const state = s.blocked
    ? 'Заблокировано'
    : { ok: 'Готово', undone: 'Отменено', declined: 'Отклонено', error: 'Ошибка' }[s.state]
  const evidence = s.lab?.after
    ? `<div class="stepReport"><code>${esc(s.lab.command)}</code>${[
        ['До правки', s.lab.before],
        ['С правкой', s.lab.after],
      ]
        .filter(([, run]) => run)
        .map(
          ([label, run]) => `<details>
         <summary>${label}<small class="${run.exit ? 'error' : ''}">exit ${esc(String(run.exit))} · ${esc(String(run.ms))} ms</small></summary>
         <pre>${esc(run.output.trim() || 'Нет вывода')}</pre>
       </details>`,
        )
        .join('')}</div>`
    : s.diff && s.state === 'error'
      ? `<pre>${esc(message(s.result))}</pre>`
      : ''
  return `<details class="step" ${s.blocked ? 'open' : ''} data-step="${esc(s.id)}"><summary>${icon(ic, 16)}<span class="truncate">${title} · ${esc((s.kind === 'browser' ? message(s.title) : s.title) || 'проект')}</span><small class="${s.state}">${s.automatic ? 'Авто · ' : ''}${state}</small>${icon('ChevronDown', 15)}</summary>${s.kind === 'run' ? `<pre>${esc(s.title)}</pre>` : ''}<pre>${s.diff ? difftxt(s.diff) : esc(s.kind === 'browser' || s.state === 'error' ? message(s.result) : s.result)}</pre>${evidence}${s.diff && s.state === 'ok' ? btn('undo', 'Undo2', 'Отменить изменение', s.id, 'Отменить правку') : ''}</details>`
}
export function reviewCard(s, remote = false) {
  if (s.kind === 'suggest_preference')
    return `<div class="review" role="region" tabindex="-1" aria-label="Изменить тему EarCode"><div class="line">${icon('Sun', 16)}<b>Изменить тему EarCode?</b></div><pre>${esc(s.title)}</pre>
      <div class="line"><button class="secondary" data-do="deny" data-value="${esc(s.id)}">Отклонить</button><button class="solid" data-do="approve" data-value="${esc(s.id)}">Изменить тему</button></div></div>`
  if (s.kind === 'computer')
    return `<div class="review" role="region" tabindex="-1" aria-label="Компьютер"><div class="line">${icon('Monitor',16)}<b>Компьютер</b></div><pre tabindex="0">${esc(s.title)}</pre>
      <small>Локальное приложение. Проверьте окно и действие. Откат проекта не затронет приложение.</small>
      <div class="line"><button class="secondary" data-do="deny" data-value="${esc(s.id)}">Отклонить</button><button class="solid" data-do="approve" data-value="${esc(s.id)}">Разрешить</button></div></div>`
  if (s.kind === 'show_file')
    return `<div class="review" role="region" tabindex="-1" aria-label="Показать файл на компьютере"><div class="line">${icon('Monitor', 16)}<b>Показать файл на компьютере?</b></div><pre>${esc(s.title)}</pre>
      <div class="line"><button class="secondary" data-do="deny" data-value="${esc(s.id)}">Отклонить</button><button class="solid" data-do="approve" data-value="${esc(s.id)}">Показать файл</button></div></div>`
  const web = s.kind === 'browser'
  const run = s.kind === 'run'
  if (!web && !run && !remote) return changeLedger(s)
  return `<div class="review" role="region" tabindex="-1" aria-labelledby="reviewTitle"><div class="reviewHeader">${icon(web ? 'Globe' : run ? 'SquareTerminal' : 'FilePenLine', 16)}<div><b id="reviewTitle">${web ? 'Действие в браузере' : run ? 'Запрос на запуск команды' : 'Правка на проверку'}</b>${run || web ? '' : `<code>${esc(s.title)}</code>`}</div></div>
  ${run || web ? '' : '<p class="reviewExplanation">Файл не изменится, пока вы не примените правку.</p>'}
  <pre tabindex="0" aria-label="${run || web ? 'Предложенное действие' : 'Предложенное изменение'}">${run || web ? esc(web ? message(s.title) : s.title) : difftxt(s.diff)}</pre>
  ${web ? '<small>Модель получит видимый текст и список элементов страницы. Проверьте адрес и само действие.</small>' : run ? '<small>' + esc(s.runtime) + ' · Копия проекта без сети. Изменения команды будут удалены.</small>' : ''}
  <div class="line"><button class="secondary" data-do="deny" data-value="${esc(s.id)}">Отклонить</button><button class="solid" data-do="approve" ${s.required ? 'disabled' : ''} data-value="${esc(s.id)}">${web ? 'Разрешить' : run ? 'Запустить' : 'Применить'}</button></div></div>`
}

function changeLedger(s) {
  const id = esc(s.id)
  return `<section class="review changeLedger" data-file="${esc(s.title)}" tabindex="-1" aria-labelledby="reviewTitle">
    <div class="ledgerHeading">
      <span id="reviewTitle">Правка на проверку</span>
      <div class="ledgerPath"><code>${esc(s.title)}</code></div>
    </div>
    <pre tabindex="0" aria-label="Предложенное изменение">${difftxt(s.diff.replace(/^--- original\n\+\+\+ modified\n/, ''))}</pre>
    <section class="ledgerProof" aria-label="Проверка правки">
      <div class="ledgerProofHeading"><span>Сравнение тестов</span>
        <button class="labCompare" data-do="lab" data-value="${id}">Открыть Lab</button>
      </div>
      <div class="labSummary" aria-live="polite">
        <p class="ledgerHint">Та же команда на исходнике и на правке.</p>
      </div>
    </section>
    <section class="ledgerDecision" aria-label="Решение по правке">
      <p class="ledgerVerdict">${s.required ? 'Нужна обязательная проверка' : 'Файл ещё не изменён'}</p>
      <div class="line">
        <button class="secondary" data-do="deny" data-value="${id}">Отклонить</button>
        <button class="solid" data-do="approve" ${s.required ? 'disabled' : ''} data-value="${id}">Применить</button>
      </div>
    </section>
  </section>`
}
