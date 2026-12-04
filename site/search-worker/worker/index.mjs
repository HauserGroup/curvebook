// Worker entry for search.curvebook.org. The index and shell are ES modules written by
// build-index.mjs next to this file in the deploy bundle (out/bundle/). Loading happens once, at
// module start-up, which Cloudflare budgets separately from the per-request CPU limit.

import MiniSearch from './vendor/minisearch.mjs'
import indexData from './index-data.mjs'
import shellHtml from './shell.mjs'
import { INDEX_OPTIONS } from './options.mjs'
import { createHandler } from './search.mjs'

let index = null
try {
  index = MiniSearch.loadJSON(indexData, INDEX_OPTIONS)
} catch {
  index = null
}

const handler = createHandler({ index, shellHtml })

export default {
  fetch (request) {
    return handler.fetch(request)
  }
}
