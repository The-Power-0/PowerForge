// Export the reviewed Thermal Guardian artwork. No raster tools are needed
// for ordinary development, validation or packaging.
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { readFileSync, writeFileSync, mkdirSync } from 'node:fs'
import { Buffer } from 'node:buffer'
import process from 'node:process'
import assert from 'node:assert/strict'
import { fileURLToPath } from 'node:url'

process.chdir(fileURLToPath(new URL('..', import.meta.url)))
const icon = 'assets/brand/powerforge-icon.svg'
const logo = 'assets/brand/powerforge-logo.svg'
const manifest = 'assets/brand/release-icons.json'
const icons = 'src-tauri/icons/'
const pngs = new Map([
  ['32x32.png', 32], ['128x128.png', 128], ['128x128@2x.png', 256],
  ['icon.png', 512], ['StoreLogo.png', 50],
  ...[30, 44, 71, 89, 107, 142, 150, 284, 310].map(n => [`Square${n}x${n}Logo.png`, n]),
])
const text = path => readFileSync(path, 'utf8').replaceAll('\r\n', '\n')
const targets = [icon, logo, 'assets/brand/powerforge-banner.svg', 'src/assets/powerforge-wordmark.svg',
  'public/favicon.svg', 'public/favicon.png', icons + 'icon.ico', icons + 'sidebar.bmp',
  ...Array.from(pngs.keys(), name => icons + name)]
const sizes = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]

function buildIco(render) {
  const header = Buffer.alloc(6 + 16 * sizes.length)
  header.writeUInt16LE(1, 2)
  header.writeUInt16LE(sizes.length, 4)
  const parts = [header]
  let offset = header.length
  sizes.forEach((size, index) => {
    const data = render(size)
    const at = 6 + 16 * index
    header[at] = header[at + 1] = size % 256
    header.writeUInt16LE(1, at + 4)
    header.writeUInt16LE(32, at + 6)
    header.writeUInt32LE(data.length, at + 8)
    header.writeUInt32LE(offset, at + 12)
    parts.push(data)
    offset += data.length
  })
  return Buffer.concat(parts)
}

function generate() {
  for (const dir of ['public', 'src/assets', icons]) mkdirSync(dir, { recursive: true })
  const source = text(logo)
  const gradients = source.match(/<linearGradient id="type(?:White|Red)"[^>]*>.*?<\/linearGradient>/gs)
  const letters = source.match(/<g id="powerforge-wordmark".*?<\/g>/s)
  assert.equal(gradients?.length, 2)
  assert.ok(letters)
  writeFileSync('src/assets/powerforge-wordmark.svg',
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="20 648 766 76"><title>PowerForge</title><defs>${gradients.join('')}</defs>${letters[0]}</svg>\n`)
  writeFileSync('public/favicon.svg', text(icon))
  const raster = (file, width) => execFileSync('inkscape', [file, '-w', String(width),
    '--export-type=png', '--export-png-color-mode=RGBA_8', '--export-filename=-'])
  const cache = new Map()
  function render(size) {
    if (!cache.has(size)) cache.set(size, raster(icon, size))
    return cache.get(size)
  }
  for (const [name, size] of pngs) writeFileSync(icons + name, render(size))
  writeFileSync('public/favicon.png', render(64))
  writeFileSync(icons + 'icon.ico', buildIco(render))
  writeFileSync(icons + 'sidebar.bmp', execFileSync('magick', ['png:-', '-background', '#090e19',
    '-gravity', 'center', '-extent', '164x314', '-alpha', 'remove', '-alpha', 'off', '-depth', '8',
    'BMP3:-'], { input: raster(logo, 150) }))
}

function hashes() {
  return Object.fromEntries(targets.map(path => {
    const bytes = path.endsWith('.svg') ? text(path) : readFileSync(path)
    return [path, createHash('sha256').update(bytes).digest('hex')]
  }))
}

if (process.argv.includes('--generate')) {
  generate()
  writeFileSync(manifest, JSON.stringify(hashes(), null, 2) + '\n')
}
assert.deepEqual(hashes(), JSON.parse(text(manifest)), 'Generate updated Windows assets with npm run brand')
const config = JSON.parse(text('src-tauri/tauri.conf.json')).bundle
assert.ok(config.icon.includes('icons/icon.ico'))
assert.equal(config.windows.nsis.installerIcon, 'icons/icon.ico')
assert.equal(config.windows.nsis.uninstallerIcon, 'icons/icon.ico')
assert.equal(config.windows.nsis.sidebarImage, 'icons/sidebar.bmp')
assert.ok(text('src/App.tsx').includes("import powerforgeMark from '../assets/brand/powerforge-icon.svg'"))
assert.ok(text('index.html').includes('href="/favicon.svg"'))
for (const [name, size] of pngs) {
  const data = readFileSync(icons + name)
  assert.equal(data.readUInt32BE(16), size)
  assert.equal(data.readUInt32BE(20), size)
  assert.equal(data[25], 6, 'Tauri icons require RGBA')
}
const ico = readFileSync(icons + 'icon.ico')
assert.equal(ico.readUInt16LE(4), sizes.length)
sizes.forEach((size, index) => {
  const offset = ico.readUInt32LE(18 + 16 * index)
  assert.equal(ico.readUInt32BE(offset + 16), size)
  assert.equal(ico.readUInt32BE(offset + 20), size)
})
process.stdout.write('Verified PowerForge Thermal Guardian release artwork.\n')
