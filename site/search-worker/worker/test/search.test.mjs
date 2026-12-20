// Unit tests for the search Worker on a small injected index (node --test).
import { test } from 'node:test'
import assert from 'node:assert/strict'
import MiniSearch from '../vendor/minisearch.mjs'
import { INDEX_OPTIONS, MAX_STORED_BODY_CHARS, SEARCH_OPTIONS, foldTerm } from '../options.mjs'
import {
  MAX_PER_PAGE,
  MAX_QUERY_CHARS,
  MAX_QUERY_TERMS,
  MAX_RESULTS,
  SECURITY_HEADERS,
  createHandler,
  escapeHtml,
  makeSnippet,
  normaliseQuery,
  runSearch
} from '../search.mjs'

const SHELL =
  '<!doctype html><html><head><title>{{TITLE}}</title><link rel="stylesheet" href="https://curvebook.org/site.css"></head>' +
  '<body><header><a href="https://curvebook.org/">Home</a></header><main id="main">{{MAIN}}</main><footer>f</footer></body></html>'

const P = 'https://curvebook.org/manual/latest'
const SECTIONS = [
  { id: 0, url: `${P}/analyses.html#two-group`, title: 'Statistical analyses', heading: 'Two-group comparisons', body: "Welch's t test does not assume equal variances. Use it by default.", category: '', kind: 'page' },
  { id: 1, url: `${P}/analyses.html#anova`, title: 'Statistical analyses', heading: 'One-way ANOVA', body: 'Holm–Šídák and Scheffé corrections follow the ANOVA. Dunnett compares with a control.', category: '', kind: 'page' },
  { id: 2, url: `${P}/workflows/km.html#run`, title: 'Kaplan–Meier survival', heading: 'Run the analysis', body: 'Kaplan–Meier curves with log-rank tests and <script> in prose.', category: '', kind: 'page' },
  { id: 3, url: `${P}/registry/equations.html#eq-4pl`, title: '', heading: 'Four-parameter logistic <4PL>', body: '', category: 'Fit Equation (Dose-Response)', kind: 'az' },
  { id: 4, url: `${P}/registry/equations.html#eq-4pl`, title: '', heading: 'four_parameter_logistic', body: '', category: 'Fit Equation (Dose-Response)', kind: 'az' },
  { id: 5, url: `${P}/analyses.html#two-group`, title: '', heading: "Welch's t test", body: '', category: 'Analysis', kind: 'az' }
]

function makeIndex (sections = SECTIONS) {
  const index = new MiniSearch(INDEX_OPTIONS)
  index.addAll(sections)
  // Round-trip through JSON exactly as the deployed Worker does.
  return MiniSearch.loadJSON(JSON.stringify(index), INDEX_OPTIONS)
}

const handler = createHandler({ index: makeIndex(), shellHtml: SHELL })
const get = (path, init) => handler.fetch(new Request(`https://search.curvebook.org${path}`, init))
const search = async (q) => {
  const res = await get(`/search?q=${encodeURIComponent(q)}`)
  return { res, html: await res.text() }
}

test('query is trimmed, collapsed, control-stripped and capped by code points', () => {
  assert.equal(normaliseQuery('  kaplan \n\t meier  '), 'kaplan meier')
  assert.equal(normaliseQuery(null), '')
  assert.equal(normaliseQuery(' '.repeat(300) + 'welch'), 'welch')
  assert.equal(normaliseQuery('welch\x00\x07test'), 'welch test')
  assert.equal(normaliseQuery('a '.repeat(50)).split(' ').length, MAX_QUERY_TERMS)
  assert.ok(normaliseQuery('x'.repeat(1000)).length <= MAX_QUERY_CHARS)
  // Surrogate pair at the 200-code-point boundary is never split into a lone surrogate.
  const emoji = normaliseQuery('a'.repeat(MAX_QUERY_CHARS - 1) + '🧪tail')
  assert.equal(Array.from(emoji).length, MAX_QUERY_CHARS)
  assert.ok(emoji.endsWith('🧪'))
})

test('escapeHtml escapes markup and quotes', () => {
  assert.equal(escapeHtml(`<a href="x" title='y'>&</a>`), '&lt;a href=&quot;x&quot; title=&#39;y&#39;&gt;&amp;&lt;/a&gt;')
})

test('accents fold both ways', () => {
  assert.equal(foldTerm('Šídák'), 'sidak')
  const index = makeIndex()
  for (const q of ['sidak', 'Šídák', 'scheffe', 'SCHEFFÉ']) {
    assert.equal(index.search(q, SEARCH_OPTIONS)[0]?.id, 1, q)
  }
})

test('prefix matching applies only to the last word', () => {
  const index = makeIndex()
  assert.equal(index.search('kap', SEARCH_OPTIONS)[0]?.id, 2)
  assert.equal(index.search('log kap', SEARCH_OPTIONS)[0]?.id, 2)
  assert.equal(index.search('kap log', SEARCH_OPTIONS).length, 0, 'a non-final word is never a prefix')
  assert.equal(index.search('k', SEARCH_OPTIONS).length, 0, 'one letter is never a prefix')
})

test('typos are tolerated only in longer words', () => {
  const index = makeIndex()
  assert.equal(index.search('dunnet', SEARCH_OPTIONS)[0]?.id, 1)
  assert.equal(index.search('anovx', SEARCH_OPTIONS)[0]?.id, 1)
  assert.equal(index.search('tst', SEARCH_OPTIONS).length, 0)
})

test('all words first, then any word', () => {
  const index = makeIndex()
  const strict = runSearch(index, 'welch variances')
  assert.deepEqual([strict.allWords, strict.hits[0]?.id], [true, 0])
  const loose = runSearch(index, 'welch dunnett')
  assert.equal(loose.allWords, false)
  assert.deepEqual(loose.hits.map((h) => h.url).sort(), [`${P}/analyses.html#anova`, `${P}/analyses.html#two-group`])
  // Punctuation- and symbol-joined multi-term queries also fall back to OR matching.
  for (const q of ['kaplan-missing', 'welch/xyz', 'anova+foo']) {
    const fallback = runSearch(index, q)
    assert.equal(fallback.allWords, false, q)
    assert.ok(fallback.hits.length > 0, `expected OR fallback hit for ${q}`)
  }
})

test('results are unique per URL, enriched with page snippets, and capped per page and overall', () => {
  const many = []
  for (let page = 0; page < 10; page++) {
    for (let s = 0; s < 5; s++) many.push({ id: many.length, url: `${P}/p${page}.html#s${s}`, title: `Page ${page}`, heading: `Section ${s}`, body: 'common word here', category: '', kind: 'page' })
  }
  const { hits, total } = runSearch(makeIndex(many), 'common')
  assert.equal(hits.length, MAX_RESULTS)
  assert.equal(total, 10 * MAX_PER_PAGE)
  const perPage = new Map()
  for (const h of hits) perPage.set(h.url.split('#')[0], (perPage.get(h.url.split('#')[0]) ?? 0) + 1)
  assert.ok([...perPage.values()].every((n) => n <= MAX_PER_PAGE))
  const az = runSearch(makeIndex(), 'logistic').hits
  assert.equal(az.length, 1, 'two A–Z names for one target collapse to one result')
  assert.equal(az[0].category, 'Fit Equation (Dose-Response)')
  // When an A–Z entry shares a URL with a page section, the winning hit keeps the page snippet body.
  const welch = runSearch(makeIndex(), 'welch').hits
  assert.equal(welch.length, 1)
  assert.match(welch[0].body, /equal variances/)
})

test('snippets escape text, handle NFD combining marks, and mark matched words', () => {
  const snippet = makeSnippet('Use <b>Šídák</b> & friends. ' + 'filler '.repeat(80) + 'end', new Set(['sidak']))
  assert.match(snippet, /^Use &lt;b&gt;<mark>Šídák<\/mark>&lt;\/b&gt; &amp; friends\./)
  assert.ok(snippet.endsWith(' …'))
  const nfd = makeSnippet('Use ' + 'Šídák'.normalize('NFD') + ' here.', new Set(['sidak']))
  assert.equal(nfd, 'Use <mark>' + 'Šídák'.normalize('NFD') + '</mark> here.')
  const late = makeSnippet('lead '.repeat(100) + 'target tail', new Set(['target']))
  assert.ok(late.startsWith('… ') && late.includes('<mark>target</mark>'))
  assert.equal(makeSnippet('', new Set(['x'])), '')
})

test('every response carries the security headers and no cookie', async () => {
  for (const path of ['/search?q=welch', '/', '/robots.txt', '/nope']) {
    const res = await get(path)
    for (const [k, v] of Object.entries(SECURITY_HEADERS)) assert.equal(res.headers.get(k), v, `${path} ${k}`)
    assert.equal(res.headers.get('set-cookie'), null)
  }
  assert.match(SECURITY_HEADERS['Content-Security-Policy'], /frame-ancestors 'none'/)
})

test('status codes: 404 for unknown paths, 405 with Allow, HEAD without a body, /search/ accepted', async () => {
  assert.equal((await get('/favicon.ico')).status, 404)
  assert.equal((await get('/search/?q=welch')).status, 200)
  const post = await get('/search', { method: 'POST', body: 'q=x' })
  assert.deepEqual([post.status, post.headers.get('allow')], [405, 'GET, HEAD'])
  const head = await get('/search?q=welch', { method: 'HEAD' })
  assert.equal(head.status, 200)
  assert.equal(await head.text(), '')
})

test('robots.txt disallows everything', async () => {
  const res = await get('/robots.txt')
  assert.equal(await res.text(), 'User-agent: *\nDisallow: /\n')
  assert.match(res.headers.get('content-type'), /^text\/plain/)
})

test('query text is escaped everywhere it appears', async () => {
  const { html } = await search('<script>alert(1)</script> "x" $& $1')
  assert.ok(!html.includes('<script>'))
  assert.ok(html.includes('&lt;script&gt;alert(1)&lt;/script&gt;'))
  assert.ok(html.includes('value="&lt;script&gt;alert(1)&lt;/script&gt; &quot;x&quot; $&amp; $1"'))
  assert.ok(html.includes('<title>&lt;script&gt;'))
})

test('stored text is escaped in results', async () => {
  const { html } = await search('4pl')
  assert.ok(html.includes('Four-parameter logistic &lt;4PL&gt;'))
  const km = (await search('kaplan')).html
  assert.ok(!km.includes('<script>') && km.includes('&lt;script&gt;'))
})

test('results page: one form, prefilled, inside the shell article card, with links out', async () => {
  const { res, html } = await search('welch')
  assert.equal(res.status, 200)
  assert.equal(html.match(/<form/g).length, 1)
  assert.ok(html.includes('<article class="overview doc-body">'))
  assert.ok(html.includes('action="/search"') && html.includes('value="welch"'))
  assert.ok(html.includes(`<a href="${P}/analyses.html#two-group">`))
  assert.ok(html.includes("<mark>Welch</mark>'s") || html.includes('<mark>Welch</mark>&#39;s'))
  assert.ok(html.startsWith('<!doctype html>') && html.includes('<footer>f</footer>'))
  assert.ok(!/http-equiv="Content-Security-Policy"/i.test(html))
  assert.ok(!html.includes('{{'))
  const azHtml = (await search('4pl')).html
  assert.ok(azHtml.includes('<span class="badge">Fit Equation (Dose-Response)</span>'))
})

test('empty and no-result pages point to the A–Z index', async () => {
  for (const q of ['', '   ', 'zzqxv']) {
    const { res, html } = await search(q)
    assert.equal(res.status, 200)
    assert.ok(html.includes('https://curvebook.org/manual/latest/az-index.html'), q)
    assert.equal(html.match(/<form/g).length, 1)
  }
  assert.match((await search('zzqxv')).html, /No pages matched/)
})

test('a missing index answers 503 with the A–Z link', async () => {
  const broken = createHandler({ index: null, shellHtml: SHELL })
  const res = await broken.fetch(new Request('https://search.curvebook.org/search?q=welch'))
  assert.equal(res.status, 503)
  assert.ok((await res.text()).includes('az-index.html'))
  const robots = await broken.fetch(new Request('https://search.curvebook.org/robots.txt'))
  assert.equal(robots.status, 200)
})

test('a broken shell falls back to a minimal page', async () => {
  const h = createHandler({ index: makeIndex(), shellHtml: '<html>no slots</html>' })
  const html = await (await h.fetch(new Request('https://search.curvebook.org/search?q=welch'))).text()
  assert.ok(html.includes('https://curvebook.org/site.css') && html.includes('<mark>Welch</mark>'))
})

test('a 1,000-character query is handled', async () => {
  const { res } = await search('welch '.repeat(170))
  assert.equal(res.status, 200)
})

test('malformed request.url returns 400 with security headers', async () => {
  const res = await handler.fetch({ url: 'not-a-valid-url', method: 'GET' })
  assert.equal(res.status, 400)
  for (const [k, v] of Object.entries(SECURITY_HEADERS)) {
    assert.equal(res.headers.get(k), v, k)
  }
})

test('long body text is fully indexed while stored body is bounded', () => {
  const longBody = 'alpha '.repeat(200) + 'uniquetailtoken'
  assert.ok(longBody.length > MAX_STORED_BODY_CHARS)
  const index = makeIndex([
    { id: 0, url: `${P}/long.html#s0`, title: 'Long page', heading: 'Section', body: longBody, category: '', kind: 'page' }
  ])
  const { hits } = runSearch(index, 'uniquetailtoken')
  assert.equal(hits.length, 1)
  assert.ok(hits[0].body.length <= MAX_STORED_BODY_CHARS)
})

test('adversarial long unknown multi-term query stays under 10 ms CPU budget', () => {
  const vocab = []
  for (let i = 0; i < 600; i++) {
    const words = []
    for (let j = 0; j < 10; j++) words.push(`metric${i}word${j}value`)
    vocab.push({
      id: i,
      url: `${P}/p${i}.html#s0`,
      title: `Page ${i}`,
      heading: `Heading ${i}`,
      body: words.join(' '),
      category: '',
      kind: 'page'
    })
  }
  const index = makeIndex(vocab)
  // Warm up JIT once before measuring.
  runSearch(index, 'metric0word0value')
  const adversarial = Array.from({ length: MAX_QUERY_TERMS }, (_, i) => `z${String(i).repeat(23)}`).join(' ')
  const t0 = performance.now()
  const result = runSearch(index, adversarial)
  const elapsedMs = performance.now() - t0
  assert.equal(result.hits.length, 0)
  assert.equal(SEARCH_OPTIONS.maxFuzzy, 2)
  assert.ok(elapsedMs < 10, `expected adversarial query < 10 ms, took ${elapsedMs.toFixed(2)} ms`)
})

test('query containing {{MAIN}} does not inject article markup into <title>', async () => {
  const { res, html } = await search('{{MAIN}}')
  assert.equal(res.status, 200)
  const titleMatch = html.match(/<title>([\s\S]*?)<\/title>/)
  assert.ok(titleMatch)
  assert.ok(titleMatch[1].includes('{{MAIN}}'))
  assert.ok(!titleMatch[1].includes('<article'))
  const mainMatch = html.match(/<main id="main">([\s\S]*?)<\/main>/)
  assert.ok(mainMatch)
  assert.ok(mainMatch[1].includes('<article class="overview doc-body">'))
  assert.ok(mainMatch[1].includes('<form'))
})

test('punctuation-separated queries are capped at MAX_QUERY_TERMS', () => {
  const tokens = SEARCH_OPTIONS.tokenize('---' + Array.from({ length: 40 }, (_, i) => `term${i}`).join('-'))
  assert.equal(tokens.length, MAX_QUERY_TERMS)
  assert.deepEqual(tokens, ['term0', 'term1', 'term2', 'term3', 'term4', 'term5', 'term6', 'term7'])
  // A punctuation-joined query with 10 terms ignores terms beyond MAX_QUERY_TERMS.
  const index = makeIndex()
  const q = Array.from({ length: MAX_QUERY_TERMS }, (_, i) => `miss${i}`).join('-') + '-welch'
  const res = runSearch(index, q)
  assert.equal(res.hits.length, 0)
})

test('makeSnippet never splits UTF-16 surrogate pairs at cutoff', () => {
  // Mathematical italic sigma (U+1D70E) is a UTF-16 surrogate pair (2 code units).
  const body = 'a'.repeat(259) + '\u{1D70E}' + 'b'.repeat(20)
  const snippet = makeSnippet(body, new Set())
  assert.ok(snippet.endsWith(' …'))
  // No unpaired high surrogate (0xD800..=0xDBFF) or low surrogate (0xDC00..=0xDFFF).
  for (let i = 0; i < snippet.length; i++) {
    const code = snippet.charCodeAt(i)
    if (code >= 0xD800 && code <= 0xDBFF) {
      const next = snippet.charCodeAt(i + 1)
      assert.ok(next >= 0xDC00 && next <= 0xDFFF, `lone high surrogate at index ${i}`)
      i += 1
    } else {
      assert.ok(code < 0xDC00 || code > 0xDFFF, `lone low surrogate at index ${i}`)
    }
  }
})
