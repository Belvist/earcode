import { navigatorFor } from './navigator.js'
import { EditorState, Compartment, StateEffect } from '@codemirror/state'
import {
  EditorView,
  ViewPlugin,
  Decoration,
  keymap,
  lineNumbers,
  highlightActiveLine,
  highlightActiveLineGutter,
} from '@codemirror/view'
import {
  syntaxHighlighting,
  HighlightStyle,
  bracketMatching,
  foldGutter,
  foldKeymap,
  StreamLanguage,
} from '@codemirror/language'
import { defaultKeymap, historyKeymap, history, indentWithTab } from '@codemirror/commands'
import { searchKeymap, highlightSelectionMatches, openSearchPanel } from '@codemirror/search'
import { tags as t } from '@lezer/highlight'
import { rust } from '@codemirror/lang-rust'
import { python } from '@codemirror/lang-python'
import { javascript } from '@codemirror/lang-javascript'
import { html } from '@codemirror/lang-html'
import { css } from '@codemirror/lang-css'
import { json } from '@codemirror/lang-json'
import { markdown } from '@codemirror/lang-markdown'
import { cpp } from '@codemirror/lang-cpp'
import { go } from '@codemirror/lang-go'
import { toml } from '@codemirror/legacy-modes/mode/toml'
import { yaml } from '@codemirror/legacy-modes/mode/yaml'
import { shell } from '@codemirror/legacy-modes/mode/shell'
import { swift } from '@codemirror/legacy-modes/mode/swift'
import { standardSQL } from '@codemirror/legacy-modes/mode/sql'
import { objectiveC, java } from '@codemirror/legacy-modes/mode/clike'

const colors = [
  { tag: [t.comment, t.meta], color: 'var(--comment)' },
  { tag: [t.keyword, t.modifier, t.operatorKeyword, t.controlKeyword], color: 'var(--violet)' },
  { tag: [t.name, t.variableName, t.propertyName], color: 'var(--normal)' },
  {
    tag: [
      t.function(t.variableName),
      t.function(t.propertyName),
      t.labelName,
      t.namespace,
      t.heading,
      t.attributeName,
    ],
    color: 'var(--blue)',
  },
  { tag: [t.typeName, t.className, t.tagName, t.macroName], color: 'var(--type)' },
  { tag: [t.string, t.regexp, t.special(t.string), t.inserted], color: 'var(--green)' },
  {
    tag: [t.bool, t.number, t.constant(t.variableName), t.null, t.escape, t.atom, t.character],
    color: 'var(--literal)',
  },
  { tag: [t.punctuation, t.operator], color: 'var(--punct)' },
  { tag: [t.link, t.url], color: 'var(--blue)', textDecoration: 'underline' },
  { tag: t.strong, fontWeight: '650' },
  { tag: t.emphasis, fontStyle: 'italic' },
  { tag: [t.invalid, t.deleted], color: 'var(--red)' },
]
const syntax = HighlightStyle.define(colors)
const indentMark = Decoration.mark({ class: 'cm-guides' })
const continuations = Array.from({ length: 13 }, (_, n) =>
  Decoration.line({ attributes: { style: `--continuation:${n + 2}ch` } }),
)
function indentation(view) {
  const ranges = []
  for (const { from, to } of view.visibleRanges) {
    const doc = view.state.doc
    for (let n = doc.lineAt(from).number, last = doc.lineAt(to).number; n <= last; n++) {
      const line = doc.line(n)
      const leading = line.text.match(/^\s+/)?.[0]
      if (leading) {
        const indent = Math.min(12, leading.replaceAll('\t', '    ').length)
        ranges.push(
          continuations[indent].range(line.from),
          indentMark.range(line.from, line.from + leading.length),
        )
      }
    }
  }
  return Decoration.set(ranges, true)
}
const guides = ViewPlugin.define(
  (view) => ({
    decorations: indentation(view),
    update(u) {
      if (u.docChanged || u.viewportChanged) this.decorations = indentation(u.view)
    },
  }),
  { decorations: (value) => value.decorations },
)

const languages = [
  ['rs', 'Rust', rust],
  ['py pyw', 'Python', python],
  ['js cjs mjs', 'JavaScript', javascript],
  ['ts mts cts', 'TypeScript', () => javascript({ typescript: true })],
  ['jsx tsx', 'JSX', () => javascript({ jsx: true, typescript: true })],
  ['htm html', 'HTML', html],
  ['css', 'CSS', css],
  ['json webmanifest', 'JSON', json],
  ['md markdown', 'Markdown', markdown],
  ['cpp cc c h hpp', 'C/C++', cpp],
  ['go', 'Go', go],
  ['toml', 'TOML', () => StreamLanguage.define(toml)],
  ['yaml yml', 'YAML', () => StreamLanguage.define(yaml)],
  ['sh zsh bash', 'Shell', () => StreamLanguage.define(shell)],
  ['swift', 'Swift', () => StreamLanguage.define(swift)],
  ['sql', 'SQL', () => StreamLanguage.define(standardSQL)],
  ['m', 'Objective-C', () => StreamLanguage.define(objectiveC)],
  ['java', 'Java', () => StreamLanguage.define(java)],
]
const byExtension = new Map(languages.flatMap((spec) => spec[0].split(' ').map((ext) => [ext, spec])))
const plain = ['', 'Текст', () => []]
export const languageFor = (path) => byExtension.get(path.split('.').pop().toLowerCase()) || plain

const phrases = EditorState.phrases.of({
  Find: 'Найти',
  next: 'Далее',
  previous: 'Назад',
  all: 'Все',
  'match case': 'Регистр',
  'by word': 'Целые слова',
  regexp: 'Рег. выражение',
  replace: 'Заменить',
  'replace all': 'Заменить все',
  Replace: 'Замена',
  close: 'Закрыть',
  'Fold line': 'Свернуть блок',
  'Unfold line': 'Развернуть блок',
  'Go to line': 'Перейти к строке',
  go: 'Перейти',
})

export function mountEditor(parent, file, edit, wrap, position, update, draft) {
  const wrapping = new Compartment()
  const wrapMode = (value) => (value ? EditorView.lineWrapping : [])
  const eol = file.content.match(/\r\n|\r|\n/)?.[0] || '\n'
  const original = file.content.replace(/\r\n?/g, '\n')
  let navigation
  const extensions = [
    phrases,
    languageFor(file.path)[2](),
    syntaxHighlighting(syntax),
    lineNumbers(),
    guides,
    foldGutter(),
    wrapping.of(wrapMode(wrap)),
    bracketMatching(),
    highlightSelectionMatches(),
    EditorState.readOnly.of(!edit),
    EditorView.editable.of(edit),
    EditorView.contentAttributes.of({
      'aria-label': edit ? 'Редактор' : 'Просмотр кода',
      tabindex: '0',
      spellcheck: 'false',
      autocorrect: 'off',
      autocapitalize: 'off',
      'aria-readonly': String(!edit),
    }),
    edit ? history() : [],
    highlightActiveLineGutter(),
    highlightActiveLine(),
    keymap.of([
      ...searchKeymap,
      ...foldKeymap,
      ...(edit ? [...defaultKeymap, ...historyKeymap, indentWithTab] : []),
    ]),
    EditorView.updateListener.of((u) => {
      if (u.docChanged || u.selectionSet) update(u.state, u.docChanged)
      if (u.docChanged || u.selectionSet || u.viewportChanged) navigation?.update(u.docChanged)
    }),
  ]
  // Replacing the view's extensions keeps the document, selection and undo history
  // while binding the callbacks and line wrapping to the new editor.
  const state = draft
    ? draft.update({ effects: StateEffect.reconfigure.of(extensions) }).state
    : EditorState.create({ doc: file.content, extensions })
  const view = new EditorView({ parent, state })
  navigation = navigatorFor(view, colors)
  if (edit) view.contentDOM.classList.add('editor')
  if (position) {
    const max = view.state.doc.length
    view.dispatch({
      selection: { anchor: Math.min(position.anchor, max), head: Math.min(position.head, max) },
    })
    view.scrollDOM.scrollTo(position.left, position.top)
  }
  if (edit) view.focus()
  update(view.state, true)
  return {
    edit,
    snapshot: () => view.state,
    navigation,
    text: () => {
      const text = view.state.doc.toString()
      return text === original ? file.content : text.replaceAll('\n', eol)
    },
    selected: () => {
      const { from, to } = view.state.selection.main
      const doc = view.state.doc
      return {
        text: doc.sliceString(from, to),
        start: doc.lineAt(from).number,
        end: doc.lineAt(Math.max(from, to - 1)).number,
      }
    },
    position: () => ({
      anchor: view.state.selection.main.anchor,
      head: view.state.selection.main.head,
      top: view.scrollDOM.scrollTop,
      left: view.scrollDOM.scrollLeft,
    }),
    wrap: (value) => view.dispatch({ effects: wrapping.reconfigure(wrapMode(value)) }),
    search: () => openSearchPanel(view),
    close: () => {
      navigation.destroy()
      view.destroy()
    },
  }
}
