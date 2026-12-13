import errors from './errors.json'
const prefixes = Object.keys(errors).sort((a, b) => b.length - a.length)
export function message(text) {
  if (document.documentElement.lang !== 'en' || typeof text !== 'string') return text
  if (Object.hasOwn(errors, text)) return errors[text]
  const key = prefixes.find((x) => text.startsWith(x + ' ') || text.startsWith(x + '\n'))
  return key ? errors[key] + text.slice(key.length) : text
}
