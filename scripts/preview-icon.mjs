import { Resvg } from '@resvg/resvg-js'
import assert from 'node:assert/strict'
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs'

const catalog = 'ios/Melody/Assets.xcassets'
const out = 'ios/build/preview'
const svg = readFileSync(catalog + '/MelodyMark.imageset/Note.svg', 'utf8')
assert(
  svg.length < 64000 &&
    !/<!|<\?|&|(?:href|url|style|on\w+)\s*[=(]|<(?!\/?(?:svg|rect|path|circle)\b)/i.test(svg),
  'Expected a self-contained flat SVG',
)
const render = (source, size) =>
  new Resvg(source, { fitTo: { mode: 'width', value: size }, font: { loadSystemFonts: false } }).render()
const note = render(svg, 256)
assert.equal(note.height, 256)
mkdirSync(out, { recursive: true })
writeFileSync(out + '/note.png', note.asPng())
const body = svg.slice(svg.indexOf('>') + 1, svg.lastIndexOf('</svg>'))
const tile = (x, y, s) =>
  '<svg x="' +
  x +
  '" y="' +
  y +
  '" width="' +
  s +
  '" height="' +
  s +
  '" viewBox="0 0 1024 1024">' +
  body +
  '</svg>'
const sheet =
  '<svg xmlns="http://www.w3.org/2000/svg" width="432" height="208"><rect width="216" height="208" fill="#ebedf1"/><rect x="216" width="216" height="208" fill="#1c1c1e"/>' +
  [0, 216]
    .map(
      (x) =>
        tile(x + 44, 16, 128) + tile(x + 36, 152, 40) + tile(x + 96, 160, 32) + tile(x + 164, 176, 16),
    )
    .join('') +
  '</svg>'
writeFileSync(out + '/sizes.png', render(sheet, 432).asPng())

function color(name, dark = false) {
  const { colors } = JSON.parse(readFileSync(catalog + '/' + name + '.colorset/Contents.json', 'utf8'))
  const swatch = colors.find((c) =>
    dark
      ? c.appearances?.some((a) => a.appearance === 'luminosity' && a.value === 'dark')
      : !c.appearances,
  )?.color
  assert.equal(swatch?.['color-space'], 'srgb')
  assert.equal(Number(swatch.components.alpha), 1)
  return ['red', 'green', 'blue'].map((k) => Number(swatch.components[k]))
}

const blue = color('NoteBlue'),
  ink = color('NoteInk')
assert.deepEqual(blue, [0, 157, 212])
assert.deepEqual(ink, [0, 36, 64])
assert.deepEqual(color('AccentColor', true), blue)
assert.deepEqual(color('AccentColor'), [0, 118, 169])
const luma = (rgb) =>
  rgb
    .map((x) => x / 255)
    .map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4))
    .reduce((s, x, i) => s + x * [0.2126, 0.7152, 0.0722][i], 0)
assert((luma(blue) + 0.05) / (luma(ink) + 0.05) >= 4.5)
assert(1.05 / (luma(color('AccentColor')) + 0.05) >= 4.5)

const { pixels, width, height } = note
const mask = new Uint8Array(width * height)
let area = 0,
  xSum = 0,
  ySum = 0
for (let i = 0; i < mask.length; i++) {
  const matches = (rgb) => rgb.every((v, c) => Math.abs(v - pixels[4 * i + c]) <= 4)
  assert.equal(pixels[4 * i + 3], 255, 'Expected an opaque background')
  const x = i % width,
    y = Math.floor(i / width)
  if (Math.min(x, y, width - 1 - x, height - 1 - y) < 20)
    assert(matches([255, 255, 255]), 'Expected white margins')
  mask[i] = matches(blue) ? 1 : matches(ink) ? 2 : 0
  if (mask[i]) {
    area++
    xSum += x + 0.5
    ySum += y + 0.5
  }
}
const parts = [[], [], []]
for (let i = 0; i < mask.length; i++) {
  const target = mask[i]
  if (!target) continue
  const queue = [i]
  mask[i] = 0
  for (const p of queue) {
    for (const n of [p - width, p + width, p - 1, p + 1])
      if (mask[n] === target) {
        mask[n] = 0
        queue.push(n)
      }
  }
  parts[target].push(queue.length)
}
assert.equal(parts[1].length, 1, 'Expected one continuous blue shape')
assert.equal(parts[2].length, 2, 'Expected two separate eyes')
assert(parts[2].every((size) => size >= 120 && size <= 400))
assert(area > mask.length * 0.2 && area < mask.length * 0.27)
assert(
  [xSum, ySum].every((total) => Math.abs(total / area / width - 0.5) < 0.04),
  'Note is not centered',
)
console.log('Icon, eyes, contrast and alignment verified · ' + out + '/sizes.png')
