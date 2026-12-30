// End-to-end test on the real bundle: the staged site → loader → build-index.mjs → index.mjs.
// CI runs it after building the bundle (SEARCH_OUT_DIR, default ../../out). Locally it is
// skipped when the bundle has not been built; in CI a missing bundle is a failure.
import { test } from 'node:test'
import assert from 'node:assert/strict'
import { existsSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const outDir = resolve(process.env.SEARCH_OUT_DIR ?? join(here, '..', '..', 'out'))
const entry = join(outDir, 'bundle', 'index.mjs')
const built = existsSync(entry)
const skip = !built && !process.env.CI ? 'bundle not built (run the loader and build-index.mjs)' : false

// Each query must return a section of one of these pages among its first three results.
const GOLDEN = {
  welch: ['manual/latest/analyses/column.html', 'manual/latest/analyses.html', 'manual/latest/workflows/two-group-comparisons.html'],
  ec50: ['manual/latest/workflows/dose-response-curve-ec50.html'],
  'kaplan meier': ['manual/latest/workflows/kaplan-meier-survival-log-rank.html'],
  rout: ['manual/latest/analyses/column.html', 'manual/latest/analyses.html', 'manual/latest/fitting.html'],
  'pzfx csv': ['manual/latest/workflows/convert-pzfx-files-to-csv.html'],
  dunnett: ['manual/latest/analyses/column.html', 'manual/latest/analyses/grouped.html', 'manual/latest/analyses.html', 'manual/latest/workflows/one-way-anova-tukey-export.html'],
  sidak: ['manual/latest/analyses/column.html', 'manual/latest/analyses/grouped.html', 'manual/latest/analyses.html'],
  'xlsx-fill-merged': ['manual/latest/registry/cli.html', 'manual/latest/automation/cli.html', 'manual/latest/tables.html'],
  'convert xlsx-fill-merged': ['manual/latest/registry/cli.html'],
  'project.audit': ['manual/latest/registry/commands.html', 'manual/latest/registry/mcp-tools.html'],
  'curvebook bright': ['manual/latest/registry/graphs.html'],
  shortcuts: ['manual/latest/registry/shortcuts.html', 'manual/latest/settings.html'],
  symlog10: ['manual/latest/registry/graphs.html'],
  'ui.navigator.toggle': ['manual/latest/registry/commands.html', 'manual/latest/registry/shortcuts.html']
}

// Keep the serialized MiniSearch index well inside Cloudflare Worker upload and start-up budgets
// even as registry pages grow (raw `<pre>` JSON Schema dumps would push this well past 3.5 MB).
const MAX_INDEX_DATA_BYTES = 2_500_000

async function topPages (fetch, q) {
  const res = await fetch(new Request(`https://search.curvebook.org/search?q=${encodeURIComponent(q)}`))
  assert.equal(res.status, 200, q)
  const html = await res.text()
  return [...html.matchAll(/<li><a href="https:\/\/curvebook\.org\/([^"#]*)/g)].slice(0, 3).map((m) => m[1])
}

test('golden queries find their pages in the top three', { skip }, async () => {
  assert.ok(built, `missing ${entry}`)
  const { default: worker } = await import(pathToFileURL(entry).href)
  for (const [q, pages] of Object.entries(GOLDEN)) {
    const top = await topPages(worker.fetch, q)
    assert.ok(top.some((p) => pages.includes(p)), `${q}: expected one of ${pages.join(', ')} in ${top.join(', ')}`)
  }
})

// The competitor names `cargo xtask brands` guards (docs/clean-room.md). They may appear only on
// the homepage's switching section, which the loader leaves out. Read from the gate itself so the
// list is not copied into this repository a second time. A word right after a dot is a file
// extension (lower-case file naming is allowed), not a product name.
function brandWords () {
  const src = readFileSync(join(here, '..', '..', '..', '..', 'xtask', 'src', 'brands', 'mod.rs'), 'utf8')
  const m = src.match(/pub\(crate\) const BRANDS: &str = "([^"]+)";/)
  assert.ok(m, 'BRANDS constant not found in xtask/src/brands/mod.rs')
  return m[1].split(/\s+/).filter(Boolean)
}

test('no competitor names in anything the Worker can serve', { skip }, () => {
  // Visible text only: URL slugs and link targets are anchors, not names shown to readers.
  const sections = JSON.parse(readFileSync(join(outDir, 'sections.json'), 'utf8'))
  const text = sections.map((s) => [s.title, s.heading, s.body, s.category].join('\n')).join('\n')
  const served = text + readFileSync(join(outDir, 'shell.html'), 'utf8').replace(/(href|src)="[^"]*"/g, '')
  for (const word of brandWords()) {
    const pattern = new RegExp(`(?<![.\\p{L}\\p{N}_])${word}(?![\\p{L}\\p{N}_])`, 'iu')
    const hit = served.match(pattern)
    assert.equal(hit, null, `${word} appears in the search output near: ${hit ? served.slice(Math.max(0, hit.index - 60), hit.index + 60) : ''}`)
  }
  assert.ok(!served.includes('cite-popover') && !served.includes('switching-title'))
})

test('index-data.mjs stays within bundle size budget and skips registry <pre> dumps', { skip }, () => {
  const indexDataPath = join(outDir, 'bundle', 'index-data.mjs')
  const { size } = statSync(indexDataPath)
  assert.ok(size > 0 && size < MAX_INDEX_DATA_BYTES, `index-data.mjs is ${size} bytes (budget < ${MAX_INDEX_DATA_BYTES})`)
  const sections = JSON.parse(readFileSync(join(outDir, 'sections.json'), 'utf8'))
  const registry = sections.filter((s) => s.kind === 'page' && s.url.startsWith('https://curvebook.org/manual/latest/registry/'))
  assert.ok(registry.length > 0, 'expected indexed sections from manual/latest/registry/')
  assert.ok(
    registry.every((s) => !s.body.includes('"$schema"')),
    'raw JSON Schema <pre> dumps must not be indexed from manual/latest/registry/'
  )
})
