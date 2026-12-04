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

export const INDEX_OPTIONS = {
  idField: 'id',
  // Named `category` (never `terms`) so stored fields never collide with MiniSearch's built-in `result.terms`.
  fields: ['title', 'heading', 'body', 'category'],
  storeFields: ['url', 'title', 'heading', 'body', 'category', 'kind'],
  // Empty fields are left out of both the index and the stored fields, so A–Z entries (no title,
  // no body) do not drag down the average field lengths that BM25 normalises against.
  extractField: (doc, field) => (doc[field] === '' ? undefined : doc[field]),
  tokenize: (text) => text.split(SEPARATORS),
  processTerm: (term) => {
    const folded = foldTerm(term)
    return folded.length > 0 ? folded : null
  }
}

/** Search options for the strict pass; `combineWith` is switched to 'OR' when it finds nothing. */
export const SEARCH_OPTIONS = {
  boost: { title: 4, heading: 3, category: 1, body: 1 },
  // Prefix matching only for the word still being typed, and never for one-letter words.
  prefix: (term, i, terms) => i === terms.length - 1 && term.length >= 2,
  // Typo tolerance only where a typo leaves enough letters to mean something.
  fuzzy: (term) => (term.length >= 4 ? 0.2 : false),
  combineWith: 'AND'
}
