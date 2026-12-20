// Request handling for search.curvebook.org. Pure: the index and the page shell are passed in,
// so tests run it in Node without Cloudflare. Search words are used only to build the response;
// nothing here stores or logs them.

import { INDEX_OPTIONS, MAX_QUERY_TERMS, SEARCH_OPTIONS, WORD_RUN, foldTerm } from './options.mjs'

export { MAX_QUERY_TERMS }
export const MAX_QUERY_CHARS = 200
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
  WORD_RUN.lastIndex = 0
  const hasTerms = matched && matched.size > 0
  let first = null
  const recent = []
  let m
  if (hasTerms) {
    while ((m = WORD_RUN.exec(body)) !== null) {
      const wStart = m.index
      const wEnd = wStart + m[0].length
      if (matched.has(foldTerm(m[0]))) {
        first = { start: wStart, end: wEnd }
        break
      }
      recent.push({ start: wStart, end: wEnd })
      // Keep only words within SNIPPET_CHARS behind the cursor for boundary selection.
      const keepFrom = wStart - SNIPPET_CHARS
      while (recent.length > 1 && recent[0].start < keepFrom) {
        recent.shift()
      }
    }
  }

  let start = 0
  if (first && first.start > SNIPPET_CHARS / 3) {
    const ideal = Math.min(first.start - Math.floor(SNIPPET_CHARS / 3), Math.max(0, body.length - SNIPPET_CHARS))
    const boundary = recent.find((w) => w.start >= ideal)
    start = boundary ? Math.min(boundary.start, first.start) : first.start
  }

  let end = Math.min(body.length, start + SNIPPET_CHARS)
  const hitSpans = []
  if (first) {
    hitSpans.push(first)
    if (end < body.length && first.end >= end) {
      end = Math.min(first.end, start + SNIPPET_CHARS + MAX_SNIPPET_OVERRUN, body.length)
    } else {
      while ((m = WORD_RUN.exec(body)) !== null) {
        const wStart = m.index
        const wEnd = wStart + m[0].length
        let reachedEnd = false
        if (end < body.length && wEnd >= end) {
          end = Math.min(wEnd, start + SNIPPET_CHARS + MAX_SNIPPET_OVERRUN, body.length)
          reachedEnd = true
        }
        if (wStart < end && matched.has(foldTerm(m[0]))) {
          hitSpans.push({ start: wStart, end: wEnd })
        }
        if (reachedEnd || wStart >= end) break
      }
    }
  } else if (end < body.length) {
    WORD_RUN.lastIndex = 0
    while ((m = WORD_RUN.exec(body)) !== null) {
      const wEnd = m.index + m[0].length
      if (wEnd >= end) {
        end = Math.min(wEnd, start + SNIPPET_CHARS + MAX_SNIPPET_OVERRUN, body.length)
        break
      }
    }
  }

  // Avoid splitting a UTF-16 surrogate pair at the snippet cutoff.
  if (end > start && end < body.length) {
    const code = body.charCodeAt(end - 1)
    if (code >= 0xD800 && code <= 0xDBFF) end -= 1
  }

  let html = start > 0 ? '… ' : ''
  let at = start
  for (const w of hitSpans) {
    if (w.end <= start || w.start >= end) continue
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
  // Single-pass replacement with a function replacer so `{{MAIN}}` or `$` sequences inside `title`
  // are never re-scanned or interpreted.
  return shell.replace(/\{\{(TITLE|MAIN)\}\}/g, (_, key) =>
    key === 'TITLE' ? escapeHtml(title) : `<article class="overview doc-body">${main}</article>`
  )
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
function diversify (hits, limit = MAX_RESULTS) {
  const seenUrls = new Set()
  const retainedByUrl = new Map()
  const perPage = new Map()
  const kept = []
  let total = 0
  for (const h of hits) {
    if (seenUrls.has(h.url)) {
      const existing = retainedByUrl.get(h.url)
      if (existing && !existing.body && h.body) {
        existing.body = h.body
        if (!existing.title && h.title) existing.title = h.title
        if (h.terms && h.terms.length > 0) {
          for (const t of h.terms) {
            if (!existing.terms.includes(t)) existing.terms.push(t)
          }
        }
      }
      continue
    }
    seenUrls.add(h.url)
    const page = h.url.split('#')[0]
    const n = perPage.get(page) ?? 0
    if (n >= MAX_PER_PAGE) continue
    perPage.set(page, n + 1)
    total += 1
    if (kept.length < limit) {
      const copy = { ...h, terms: [...(h.terms ?? [])] }
      retainedByUrl.set(h.url, copy)
      kept.push(copy)
    }
  }
  return { hits: kept, total }
}

/** Runs the strict (all words) search, then falls back to any word (without redundant fuzzy walks). */
export function runSearch (index, query) {
  const strict = diversify(index.search(query, SEARCH_OPTIONS), MAX_RESULTS)
  if (strict.total > 0) {
    return { hits: strict.hits, total: strict.total, allWords: true }
  }
  const terms = SEARCH_OPTIONS.tokenize(query).filter((t) => INDEX_OPTIONS.processTerm(t) !== null)
  if (terms.length < 2) {
    return { hits: [], total: 0, allWords: false }
  }
  const loose = diversify(index.search(query, { ...SEARCH_OPTIONS, combineWith: 'OR', fuzzy: false }), MAX_RESULTS)
  return { hits: loose.hits, total: loose.total, allWords: false }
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
      const method = request.method
      let url
      try {
        url = new URL(request.url)
      } catch {
        return respond(
          method,
          400,
          fill(shell, 'Bad request — CurveBook search', '<h1 id="page-title" tabindex="-1">Bad request</h1>' + searchForm('') + fallbackLinks()),
          html
        )
      }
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
