// Request handling for search.curvebook.org. Pure: the index and the page shell are passed in,
// so tests run it in Node without Cloudflare. Search words are used only to build the response;
// nothing here stores or logs them.

import { SEARCH_OPTIONS, foldTerm } from './options.mjs'

export const MAX_QUERY_CHARS = 200
export const MAX_QUERY_TERMS = 8
export const MAX_RESULTS = 20
const SNIPPET_CHARS = 220

const SITE = 'https://curvebook.org'
const AZ_URL = `${SITE}/manual/latest/az-index.html`
const MANUAL_URL = `${SITE}/manual/latest/index.html`

export const SECURITY_HEADERS = Object.freeze({
  'Content-Security-Policy':
    "default-src 'none'; style-src https://curvebook.org; img-src https://curvebook.org; base-uri 'none'; form-action 'self'; connect-src 'none'; frame-ancestors 'none'",
  'Referrer-Policy': 'no-referrer',
  'X-Robots-Tag': 'noindex',
  'Cache-Control': 'no-store',
  'X-Content-Type-Options': 'nosniff'
})

const ROUTES = new Set(['/', '/search', '/robots.txt'])
const ALLOWED_METHODS = 'GET, HEAD'

// Used only if the loader's shell module is missing or broken.
const FALLBACK_SHELL =
  '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">' +
  '<meta name="robots" content="noindex"><title>{{TITLE}}</title><link rel="stylesheet" href="https://curvebook.org/site.css"></head>' +
  '<body><main id="main" tabindex="-1">{{MAIN}}</main></body></html>'

export function escapeHtml (value) {
  return String(value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

/** Trims, collapses whitespace, and caps the query at MAX_QUERY_CHARS and MAX_QUERY_TERMS. */
export function normaliseQuery (raw) {
  const words = String(raw ?? '').slice(0, MAX_QUERY_CHARS).split(/\s+/u).filter(Boolean)
  return words.slice(0, MAX_QUERY_TERMS).join(' ')
}

const WORD = /[\p{L}\p{N}]+/gu

/**
 * Escaped snippet of `body` around the first word that matched, with matched words in <mark>.
 * `matched` holds index terms (already folded), as MiniSearch reports them.
 */
export function makeSnippet (body, matched) {
  if (!body) return ''
  const words = [...body.matchAll(WORD)].map((m) => ({ start: m.index, end: m.index + m[0].length, hit: matched.has(foldTerm(m[0])) }))
  const first = words.find((w) => w.hit)
  let start = 0
  if (first && first.start > SNIPPET_CHARS / 3) {
    const want = first.start - Math.floor(SNIPPET_CHARS / 3)
    const boundary = words.find((w) => w.start >= want)
    start = boundary ? boundary.start : first.start
  }
  let end = Math.min(body.length, start + SNIPPET_CHARS)
  if (end < body.length) {
    const cut = words.find((w) => w.end >= end)
    end = cut ? cut.end : end
  }
  let html = start > 0 ? '… ' : ''
  let at = start
  for (const w of words) {
    if (w.end <= start || w.start >= end) continue
    if (!w.hit) continue
    html += escapeHtml(body.slice(at, w.start)) + '<mark>' + escapeHtml(body.slice(w.start, w.end)) + '</mark>'
    at = w.end
  }
  html += escapeHtml(body.slice(at, end))
  if (end < body.length) html += ' …'
  return html
}

function fill (shell, title, main) {
  // Function replacers, so `$` sequences in the inserted text are never interpreted.
  return shell.replace('{{TITLE}}', () => escapeHtml(title)).replace('{{MAIN}}', () => main)
}

function searchForm (query) {
  return (
    '<form class="search-page-form" role="search" action="/search" method="get">' +
    '<label for="search-q">Search the CurveBook website and manual</label> ' +
    `<input type="search" id="search-q" name="q" maxlength="${MAX_QUERY_CHARS}" value="${escapeHtml(query)}"> ` +
    '<button type="submit">Search</button>' +
    '</form>' +
    '<p class="search-note">Search runs on Cloudflare. Your search words are used only to build this page and are not stored.</p>'
  )
}

function fallbackLinks () {
  return `<p>Browse the <a href="${AZ_URL}">A–Z index</a> or the <a href="${MANUAL_URL}">online manual</a> instead.</p>`
}

function resultItem (hit) {
  const title = hit.title ?? ''
  const heading = hit.heading ?? ''
  const label = title && heading ? `${title} — ${heading}` : title || heading
  const path = hit.url.replace(/^https:\/\/curvebook\.org/, '') || '/'
  const kind = hit.kind === 'az' ? ' <span class="badge">A–Z</span>' : ''
  const snippet = makeSnippet(hit.body ?? '', new Set(hit.terms))
  return (
    `<li><a href="${escapeHtml(hit.url)}">${escapeHtml(label)}</a>${kind}` +
    `<br><small>${escapeHtml(path)}</small>` +
    (snippet ? `<p>${snippet}</p>` : '') +
    '</li>'
  )
}

export const MAX_PER_PAGE = 3

/**
 * Keeps the best-scoring hit per URL (the A–Z index lists some targets under two names) and at
 * most MAX_PER_PAGE sections of any one page, so one long page cannot fill the results.
 */
function diversify (hits) {
  const seen = new Set()
  const perPage = new Map()
  return hits.filter((h) => {
    if (seen.has(h.url)) return false
    seen.add(h.url)
    const page = h.url.split('#')[0]
    const n = perPage.get(page) ?? 0
    perPage.set(page, n + 1)
    return n < MAX_PER_PAGE
  })
}

/** Runs the strict (all words) search, then falls back to any word. */
export function runSearch (index, query) {
  const strict = diversify(index.search(query, SEARCH_OPTIONS))
  const hits = strict.length > 0 ? strict : diversify(index.search(query, { ...SEARCH_OPTIONS, combineWith: 'OR' }))
  return { hits: hits.slice(0, MAX_RESULTS), total: hits.length, allWords: strict.length > 0 }
}

function renderSearch (index, shell, rawQuery) {
  const query = normaliseQuery(rawQuery)
  if (!query) {
    return {
      status: 200,
      html: fill(shell, 'Search — CurveBook', searchForm('') + '<h1 id="page-title">Search the documentation</h1><p>Type a word or phrase, such as <em>Welch</em>, <em>EC50</em> or <em>Kaplan–Meier</em>.</p>' + fallbackLinks())
    }
  }
  const { hits, total, allWords } = runSearch(index, query)
  const heading = `<h1 id="page-title">Results for “${escapeHtml(query)}”</h1>`
  if (hits.length === 0) {
    return { status: 200, html: fill(shell, `No results for ${query} — CurveBook search`, searchForm(query) + heading + '<p>No pages matched.</p>' + fallbackLinks()) }
  }
  const shown = total > hits.length ? `Showing the best ${hits.length} of ${total} matches` : `${total} ${total === 1 ? 'match' : 'matches'}`
  const note = allWords ? '' : ' No section has every word, so these match some of them.'
  return {
    status: 200,
    html: fill(shell, `${query} — CurveBook search`, searchForm(query) + heading + `<p>${shown}.${note}</p><ol class="search-results">${hits.map(resultItem).join('')}</ol>` + fallbackLinks())
  }
}

function respond (method, status, body, contentType, extra = {}) {
  const headers = { ...SECURITY_HEADERS, 'Content-Type': contentType, ...extra }
  return new Response(method === 'HEAD' ? null : body, { status, headers })
}

/**
 * Builds the request handler. `index` is a loaded MiniSearch instance, or null when loading
 * failed (then every search answers 503 with links to the A–Z index).
 */
export function createHandler ({ index, shellHtml }) {
  const shell = typeof shellHtml === 'string' && shellHtml.includes('{{TITLE}}') && shellHtml.includes('{{MAIN}}') ? shellHtml : FALLBACK_SHELL
  const html = 'text/html; charset=utf-8'
  return {
    fetch (request) {
      const url = new URL(request.url)
      const method = request.method
      if (!ROUTES.has(url.pathname)) {
        return respond(method, 404, fill(shell, 'Not found — CurveBook search', '<h1 id="page-title">Not found</h1>' + searchForm('') + fallbackLinks()), html)
      }
      if (method !== 'GET' && method !== 'HEAD') {
        return respond(method, 405, 'Method not allowed\n', 'text/plain; charset=utf-8', { Allow: ALLOWED_METHODS })
      }
      if (url.pathname === '/robots.txt') {
        return respond(method, 200, 'User-agent: *\nDisallow: /\n', 'text/plain; charset=utf-8')
      }
      if (!index) {
        return respond(method, 503, fill(shell, 'Search unavailable — CurveBook', '<h1 id="page-title">Search is unavailable</h1><p>Search is not working right now.</p>' + fallbackLinks()), html)
      }
      try {
        const page = renderSearch(index, shell, url.searchParams.get('q'))
        return respond(method, page.status, page.html, html)
      } catch {
        return respond(method, 503, fill(shell, 'Search unavailable — CurveBook', '<h1 id="page-title">Search is unavailable</h1><p>Something went wrong with this search.</p>' + fallbackLinks()), html)
      }
    }
  }
}
