// Builds the Worker bundle from the loader output:
//   node build-index.mjs <loader-out-dir>
// reads <dir>/sections.json and <dir>/shell.html, and writes <dir>/bundle/ with the Worker
// modules plus index-data.mjs (the serialised MiniSearch index) and shell.mjs.

import { mkdirSync, readFileSync, writeFileSync, copyFileSync, renameSync, realpathSync, rmSync } from 'node:fs'
import { join, dirname } from 'node:path'
import { fileURLToPath } from 'node:url'
import { gzipSync } from 'node:zlib'
import MiniSearch from './vendor/minisearch.mjs'
import { INDEX_OPTIONS } from './options.mjs'

export const WORKER_MODULES = ['index.mjs', 'search.mjs', 'options.mjs', 'vendor/minisearch.mjs']

function writeAtomic (path, text) {
  const tmp = `${path}.${process.pid}.tmp`
  try {
    writeFileSync(tmp, text)
    renameSync(tmp, path)
  } catch (err) {
    rmSync(tmp, { force: true })
    throw err
  }
}

export function buildBundle (outDir) {
  const here = dirname(fileURLToPath(import.meta.url))
  const sections = JSON.parse(readFileSync(join(outDir, 'sections.json'), 'utf8'))
  if (!Array.isArray(sections) || sections.length === 0) throw new Error('sections.json is empty')
  const shell = readFileSync(join(outDir, 'shell.html'), 'utf8')
  if (!shell.includes('{{TITLE}}') || !shell.includes('{{MAIN}}')) throw new Error('shell.html lacks its slots')

  const index = new MiniSearch(INDEX_OPTIONS)
  index.addAll(sections)
  const bundle = join(outDir, 'bundle')
  mkdirSync(join(bundle, 'vendor'), { recursive: true })
  for (const m of WORKER_MODULES) copyFileSync(join(here, m), join(bundle, m))
  writeAtomic(join(bundle, 'index-data.mjs'), `export default ${JSON.stringify(JSON.stringify(index))}\n`)
  writeAtomic(join(bundle, 'shell.mjs'), `export default ${JSON.stringify(shell)}\n`)

  const files = [...WORKER_MODULES, 'index-data.mjs', 'shell.mjs']
  const sizes = files.map((f) => {
    const bytes = readFileSync(join(bundle, f))
    return { file: f, bytes: bytes.length, gzip: gzipSync(bytes).length }
  })
  return { sections: sections.length, sizes }
}

const isMain = process.argv[1] && realpathSync(fileURLToPath(import.meta.url)) === realpathSync(process.argv[1])
if (isMain) {
  const outDir = process.argv[2]
  if (!outDir) {
    console.error('usage: node build-index.mjs <loader-out-dir>')
    process.exit(2)
  }
  const { sections, sizes } = buildBundle(outDir)
  const total = sizes.reduce((a, s) => ({ bytes: a.bytes + s.bytes, gzip: a.gzip + s.gzip }), { bytes: 0, gzip: 0 })
  for (const s of sizes) console.log(`bundle: ${s.file} ${s.bytes} bytes (${s.gzip} gzipped)`)
  console.log(`bundle: ${sections} sections; total ${total.bytes} bytes, ${total.gzip} gzipped`)
}
