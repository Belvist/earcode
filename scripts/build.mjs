// Compile application literals only. Never translate user content or source text at runtime.
import { build } from 'esbuild'
import { readFile, writeFile } from 'node:fs/promises'
const strings = JSON.parse(await readFile('ui/en.json', 'utf8'))
function translate(source) {
  return source
    .replace(/[А-Яа-яЁё](?:[А-Яа-яЁёa-zA-Z0-9 ,.?!—·+()«»@/@%:-]*[А-Яа-яЁё])?/g, (phrase) => {
      if (!Object.hasOwn(strings, phrase)) throw Error('Add translation to ui/en.json for ' + phrase)
      return strings[phrase]
    })
    .replaceAll("'ru-RU'", "'en-US'")
    .replaceAll("toLocaleTimeString('ru'", "toLocaleTimeString('en'")
    .replaceAll("toLocaleDateString('ru'", "toLocaleDateString('en'")
    .replace('Language · Language', 'Language')
}
const options = {
  entryPoints: ['ui/app.js'],
  bundle: true,
  loader: { '.svg': 'base64' },
  target: ['safari16', 'chrome110'],
  legalComments: 'eof',
  minify: true,
}
await build({ ...options, outfile: 'ui/bundle.js' })
await build({
  ...options,
  outfile: 'ui/bundle.en.js',
  plugins: [
    {
      name: 'english',
      setup(es) {
        es.onLoad({ filter: /[\\/]ui[\\/][^\\/]+\.js$/ }, async (args) => ({
          contents: translate(await readFile(args.path, 'utf8')),
          loader: 'js',
        }))
      },
    },
  ],
})
const page = translate(await readFile('ui/index.html', 'utf8'))
  .replace('lang="ru"', 'lang="en"')
  .replace('/app.js', '/app.en.js')
await writeFile('ui/index.en.html', page)
