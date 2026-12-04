// Request handling for search.curvebook.org. Pure: the index and the page shell are passed in,
// so tests run it in Node without Cloudflare. Search words are used only to build the response;
// nothing here stores or logs them.

import { SEARCH_OPTIONS, WORD_RUN, foldTerm } from './options.mjs'

export const MAX_QUERY_CHARS = 200
export const MAX_QUERY_TERMS = 8
export const MAX_RESULTS = 20
const SNIPPET_CHARS = 220
const MAX_SNIPPET_OVERRUN = 40
const MAX_RAW_INPUT = 4096
const CONTROL_CHARS = /[\u0000-\u001F\u007F]+/g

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

const ROUTES = new Set(['/', '/search', '/search/', '/robots.txt'])
const ALLOWED_METHODS = 'GET, HEAD'

// Used only if the loader's shell module is missing or broken.
const FALLBACK_SHELL =
  '<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">' +
  '<meta name="robots" content="noindex"><title>{{TITLE}}</title><link rel="stylesheet" href="https://curvebook.org/site.css"></head>' +
  '<body><div class="site-shell"><main id="main" tabindex="-1">{{MAIN}}</main></div></body></html>'

export function escapeHtml (value) {
  return String(value)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
}

/** Strips control characters, trims, collapses whitespace, and caps terms and Unicode code points. */
export function normaliseQuery (raw) {
  const clean = String(raw ?? '').trim().slice(0, MAX_RAW_INPUT).replace(CONTROL_CHARS, ' ')
  const words = clean.split(/\s+/u).filter(Boolean).slice(0, MAX_QUERY_TERMS)
  return Array.from(words.join(' ')).slice(0, MAX_QUERY_CHARS).join('').trim()
}

/**
 * Escaped snippet of `body` around the first word that matched, with matched words in <mark>.
 * `matched` holds index terms (already folded), as MiniSearch reports them.
 */
export function makeSnippet (body, matched) {
  if (!body) return ''
  const words = [...body.matchAll(WORD_RUN)].map((m) => ({
    start: m.index,
    end: m.index + m[0].length,
    hit: matched.has(foldTerm(m[0]))
  }))
  const first = words.find((w) => w.hit)
  let start = 0
  if (first && first.start > SNIPPET_CHARS / 3) {
    const ideal = Math.min(first.start - Math.floor(SNIPPET_CHARS / 3), Math.max(0, body.length - SNIPPET_CHARS))
    const boundary = words.find((w) => w.start >= ideal)
    start = boundary ? Math.min(boundary.start, first.start) : first.start
  }
  let end = Math.min(body.length, start + SNIPPET_CHARS)
  if (end < body.length) {
    const cut = words.find((w) => w.end >= end)
    if (cut) end = Math.min(cut.end, start + SNIPPET_CHARS + MAX_SNIPPET_OVERRUN, body.length)
  }
  let html = start > 0 ? '… ' : ''
  let at = start
  for (const w of words) {
    if (w.end <= start || w.start >= end) continue
    if (!w.hit) continue
    const ws = Math.max(w.start, at)
    const we = Math.min(w.end, end)
    if (we <= ws) continue
    html += escapeHtml(body.slice(at, ws)) + '<mark>' + escapeHtml(body.slice(ws, we)) + '</mark>'
    at = we
  }
  html += escapeHtml(body.slice(at, end))
  if (end < body.length) html += ' …'
  return html
}

function fill (shell, title, main) {
  // Function replacers, so `$` sequences in the inserted text are never interpreted.
  return shell.replace('{{TITLE}}', () => escapeHtml(title)).replace('{{MAIN}}', () => `<article class="overview doc-body">${main}</article>`)
}

function searchForm (query) {
  return (
    '<form class="search-page-form" role="search" action="/search" method="get">' +
    '<label class="visually-hidden" for="search-q">Search the CurveBook website and manual</label>' +
    `<input type="search" id="search-q" name="q" maxlength="${MAX_QUERY_CHARS}" value="${escapeHtml(query)}">` +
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
  const badgeText = hit.kind === 'az' ? (hit.category || 'A–Z') : ''
  const kind = badgeText ? ` <span class="badge">${escapeHtml(badgeText)}</span>` : ''
  const snippet = makeSnippet(hit.body ?? '', new Set(hit.terms ?? []))
  return (
    `<li><a href="${escapeHtml(hit.url)}">${escapeHtml(label)}</a>${kind}` +
    `<br><small>${escapeHtml(path)}</small>` +
    (snippet ? `<p>${snippet}</p>` : '') +
    '</li>'
  )
}

export const MAX_PER_PAGE = 3

/**
 * Keeps the best-scoring hit per URL (enriching snippetless A–Z hits with the matching page
 * section's body and title when both match) and caps results at MAX_PER_PAGE sections per page.
 */
function diversify (hits) {
  const byUrl = new Map()
  const unique = []
  for (const h of hits) {
    const existing = byUrl.get(h.url)
    if (!existing) {
      const copy = { ...h, terms: [...(h.terms ?? [])] }
      byUrl.set(h.url, copy)
      unique.push(copy)
    } else if (!existing.body && h.body) {
      existing.body = h.body
      if (!existing.title && h.title) existing.title = h.title
      existing.terms = [...new Set([...existing.terms, ...(h.terms ?? [])])]
    }
  }
  const perPage = new Map()
  return unique.filter((h) => {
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
      html: fill(
        shell,
        'Search — CurveBook',
        '<h1 id="page-title" tabindex="-1">Search the documentation</h1>' +
          searchForm('') +
          '<p>Type a word or phrase, such as <em>Welch</em>, <em>EC50</em> or <em>Kaplan–Meier</em>.</p>' +
          fallbackLinks()
      )
    }
  }
  const { hits, total, allWords } = runSearch(index, query)
  const heading = `<h1 id="page-title" tabindex="-1">Results for “${escapeHtml(query)}”</h1>`
  if (hits.length === 0) {
    return {
      status: 200,
      html: fill(shell, `No results for ${query} — CurveBook search`, heading + searchForm(query) + '<p>No pages matched.</p>' + fallbackLinks())
    }
  }
  const shown = total > hits.length ? `Showing the best ${hits.length} of ${total} matches` : `${total} ${total === 1 ? 'match' : 'matches'}`
  const note = allWords ? '' : ' No section has every word, so these match some of them.'
  return {
    status: 200,
    html: fill(
      shell,
      `${query} — CurveBook search`,
      heading + searchForm(query) + `<p>${shown}.${note}</p><ol class="search-results">${hits.map(resultItem).join('')}</ol>` + fallbackLinks()
    )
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
        return respond(
          method,
          404,
          fill(shell, 'Not found — CurveBook search', '<h1 id="page-title" tabindex="-1">Not found</h1>' + searchForm('') + fallbackLinks()),
          html
        )
      }
      if (method !== 'GET' && method !== 'HEAD') {
        return respond(method, 405, 'Method not allowed\n', 'text/plain; charset=utf-8', { Allow: ALLOWED_METHODS })
      }
      if (url.pathname === '/robots.txt') {
        return respond(method, 200, 'User-agent: *\nDisallow: /\n', 'text/plain; charset=utf-8')
      }
      if (!index) {
        return respond(
          method,
          503,
          fill(shell, 'Search unavailable — CurveBook', '<h1 id="page-title" tabindex="-1">Search is unavailable</h1><p>Search is not working right now.</p>' + fallbackLinks()),
          html
        )
      }
      try {
        const page = renderSearch(index, shell, url.searchParams.get('q'))
        return respond(method, page.status, page.html, html)
      } catch {
        return respond(
          method,
          503,
          fill(shell, 'Search unavailable — CurveBook', '<h1 id="page-title" tabindex="-1">Search is unavailable</h1><p>Something went wrong with this search.</p>' + fallbackLinks()),
          html
        )
      }
    }
  }
}
