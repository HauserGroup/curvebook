// MiniSearch options shared by the CI index build (build-index.mjs) and the Worker
// (index.mjs). MiniSearch.loadJSON requires the same options that built the index, so both
// sides import them from here.

const DIACRITICS = /\p{Diacritic}/gu
// MiniSearch's default splits on spaces and punctuation only; also split on symbols (`<`, `>`,
// `+`, `=`, `±`, `≥`), so "<4PL>" or "a+b" index as words.
const SEPARATORS = /[\n\r\p{Z}\p{P}\p{S}]+/u
/** Matches the exact non-separator token runs produced by `INDEX_OPTIONS.tokenize` (including combining marks). */
export const WORD_RUN = /[^\n\r\p{Z}\p{P}\p{S}]+/gu

/** Lower-cases and folds accents, so "sidak" matches "Šídák" and "scheffe" matches "Scheffé". */
export function foldTerm (term) {
  return term.normalize('NFKD').replace(DIACRITICS, '').toLowerCase()
}

/** Maximum number of query terms processed per search request. */
export const MAX_QUERY_TERMS = 8

/** Maximum stored body preview length (full `body` is still indexed via `bodyFull`). */
export const MAX_STORED_BODY_CHARS = 600

function capStoredBody (text) {
  if (!text) return undefined
  if (text.length <= MAX_STORED_BODY_CHARS) return text
  let end = MAX_STORED_BODY_CHARS
  // Avoid splitting a UTF-16 surrogate pair at the boundary.
  const code = text.charCodeAt(end - 1)
  if (code >= 0xD800 && code <= 0xDBFF) end -= 1
  return text.slice(0, end)
}

export const INDEX_OPTIONS = {
  idField: 'id',
  // Named `category` (never `terms`) so stored fields never collide with MiniSearch's built-in `result.terms`.
  // Full body prose is indexed under `bodyFull`, while stored `body` is capped to keep `index-data.mjs` compact.
  fields: ['title', 'heading', 'bodyFull', 'category'],
  storeFields: ['url', 'title', 'heading', 'body', 'category', 'kind'],
  // Empty fields are left out of both the index and the stored fields, so A–Z entries (no title,
  // no body) do not drag down the average field lengths that BM25 normalises against.
  extractField: (doc, field) => {
    if (field === 'bodyFull') return doc.body === '' ? undefined : doc.body
    if (field === 'body') return capStoredBody(doc.body)
    return doc[field] === '' ? undefined : doc[field]
  },
  tokenize: (text) => text.split(SEPARATORS),
  processTerm: (term) => {
    const folded = foldTerm(term)
    return folded.length > 0 ? folded : null
  }
}

/** Search options for the strict pass; `combineWith` is switched to 'OR' when it finds nothing. */
export const SEARCH_OPTIONS = {
  boost: { title: 4, heading: 3, category: 1, bodyFull: 1 },
  // Cap tokenized query terms (after splitting on punctuation/symbols too) to stay within Cloudflare's 10 ms CPU budget.
  tokenize: (text) => text.split(SEPARATORS).filter(Boolean).slice(0, MAX_QUERY_TERMS),
  // Prefix matching only for the word still being typed, and never for one-letter words.
  prefix: (term, i, terms) => i === terms.length - 1 && term.length >= 2,
  // Typo tolerance bounded to short-to-medium words and edit distance <= 2 to stay within Cloudflare's 10 ms CPU budget.
  fuzzy: (term) => (term.length >= 4 && term.length <= 24 ? 0.2 : false),
  maxFuzzy: 2,
  combineWith: 'AND'
}
