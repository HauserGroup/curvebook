# Control protocol, batch format, and engine errors

<!-- Audience: Tier 2 Technical Reference (reference) — loopback --control wire protocol, curvebook.batch.v1 manifest keys, run scripts, and engine error categories belong here; keep ../get-started.md and ../../mcp-for-beginners.md concise for scientists. -->

Besides MCP, CurveBook offers three ways to script its work:

- a `--control` channel, which sends JSON lines over a loopback connection to the running desktop app;
- standalone `run` scripts;
- `curvebook.batch.v1` batch manifests.

For a standard installation or to set up an AI assistant, start with [Install CurveBook](../get-started.md) or [Using CurveBook with your AI assistant](../../mcp-for-beginners.md). Every engine command follows the stability rules in [Command IDs](../../command-ids.md).

## From the app to a script {#from-app-to-script}

You do not need to memorize command IDs to automate a desktop workflow:

1. **Find the action in the app:** Press `Cmd/Ctrl+K` to open the Command Palette and search for the analysis, graph, or export step you want to automate.
2. **Look up its command ID and parameters:** Match the action in the [Engine Command Registry](../registry/commands.html) or run `curvebook-cli commands` to see its exact `snake_case` parameter names and types.
3. **Drop it into a script or manifest:** Add the command to a `curvebook-cli run` script, a `curvebook.batch.v1` manifest (see [Batch workflow recipes](batch-recipes.md)), or an MCP `run_command` call.

## Loopback desktop control protocol (`--control`)

Start the desktop app with `--control <port>` to open a loopback TCP listener on `127.0.0.1:<port>` that accepts JSON lines. You can also add `--window` or set `CURVEBOOK_CONTROL_TOKEN`. CurveBook never listens on a non-loopback network address.

- Framing: Send one UTF-8 JSON object per line, ending with `\n`. Each line can be up to 16 MiB.
- Authentication: Supply the bearer token either in an `"auth"` handshake or in a `"token"` field on each request. The token comes from `--control-token-file <path>` (a private regular file, `0600` on Unix), `CURVEBOOK_CONTROL_TOKEN`, or the auto-generated `control-<port>.token` file. A token you choose yourself must be 16 to 512 bytes long, without spaces; use a random value, not a word or phrase. Passing a raw token via `--control-token` on the command line is rejected. Note that `CURVEBOOK_CONTROL_TOKEN` avoids cross-user `argv` exposure in process listings, but environment variables do not protect a secret from hostile processes running under the same user account.
- Authentication without sending the token: Use the two-step sign-in described [below](#challenge-response-sign-in).
- Method name: Each request names its method in `"method"` or in the alias `"op"`.

An example request and its response:

```json
{"id":1,"op":"command.run","command":"sheet.createData","params":{"kind":"xy","replicates":3,"title":"Data 1"}}
```

```json
{"id":1,"ok":true,"result":{"command_id":"sheet.createData","mutated":true,"message":"created data table sheet","payload":{"sheet_id":"data-1","title":"Data 1","kind":"xy","info_sheet_id":"info-1","graph_sheet_id":"graph-1"}},"error":null}
```

The built-in control methods are `"auth"`, `"auth_challenge"`, `"auth_response"`, `"ping"`, `"command.list"`, `"command.run"`, `"command.batch"`, `"engine.execute"`, `"doc.inspect"`, `"doc.export"`, `"render.svg"`, `"render.pdf"`, `"render.preview"`, `"ui.state"` (alias `"state.snapshot"`), and `"app.quit"`. For interactive UI actions, the protocol adds `ui.inspect`, `ui.screenshot`, `ui.pointer_gesture`, `ui.type_text`, `ui.press_key`, `ui.invoke_menu`, and `ui.switch_tab`. You can also pass the ID of any registered engine command or `ui.*` command directly as `"method"` or `"op"`.

The `doc.export` method supports `svg`, `pdf`, `emf`, `png`, `tiff`, `jpg`, `pptx`, `docx`, `csv`, `tsv`, and `json`. It accepts an optional `transparent_bg: true`, which works only for `svg`, `png`, and `tiff`. For opaque formats such as `pdf` or `emf`, `transparent_bg: true` fails with `bad_input`.

### Challenge-response sign-in {#challenge-response-sign-in}

With `"auth_challenge"` and `"auth_response"`, both sides prove that they know the token, and the token itself never crosses the socket.

1. Send a fresh random 32-byte nonce as 64 hexadecimal characters:

   ```json
   {"id":1,"op":"auth_challenge","params":{"client_nonce":"<64 hex characters>"}}
   ```

   ```json
   {"id":1,"ok":true,"result":{"server_nonce":"<64 hex characters>","server_proof":"<64 hex characters>"},"error":null}
   ```

2. Compute `HMAC-SHA256(token, "curvebook-control-v1:server" + client_nonce + server_nonce)` and compare it with `server_proof`. If they differ, close the connection.
3. Send your own proof, `HMAC-SHA256(token, "curvebook-control-v1:client" + client_nonce + server_nonce)`:

   ```json
   {"id":2,"op":"auth_response","params":{"client_proof":"<64 hex characters>"}}
   ```

   ```json
   {"id":2,"ok":true,"result":{"authenticated":true},"error":null}
   ```

In both formulas the token is the HMAC key, `+` joins bytes, and each nonce is its raw 32 bytes, not the hexadecimal text. A challenge works once: after a failed `"auth_response"`, start again with a new `"auth_challenge"`.

## Batch manifest format (`curvebook.batch.v1`) {#batch-manifest}

A `curvebook.batch.v1` manifest is a JSON document. Before anything runs, CurveBook validates it strictly against the schema (`additionalProperties: false`) in the [Formats & Schemas Registry](../registry/formats.html#schema-batch-v1). To run a manifest, use `curvebook-cli batch <manifest> [--workdir <dir>] [--json]`.

An example manifest:

```json
{"schema":"curvebook.batch.v1","project":"in.curvebook","inputs":[{"csv":"assay.csv","sheet":"data-2","kind":"xy"}],"commands":[{"cmd":"fit.run","id":"step-1","params":{"source_sheet_id":"data-2","sheet_id":"fit-1","equation_id":"log_agonist_vs_response_4pl"}}],"exports":[{"out":"out.curvebook","format":"curvebook"},{"sheet":"graph-1","out":"out.svg","format":"svg"}]}
```

The manifest has these top-level keys:

- `schema`: Required. Must be the constant `"curvebook.batch.v1"`.
- `project` / `template`: Optional. The path of a source project or `.cbtemplate` template. Use at most one of these two keys. If you omit both, the batch starts from a blank session.
- `inputs`: Optional. An ordered list of delimited-file imports. Each import names a delimited file path with `csv`, `tsv`, `path`, or `file`. It can also set `sheet`, `kind`, `subcolumn_mode`, `replicates`, `delimiter`, and `decimal_separator`. When `subcolumn_mode` is `raw_replicates`, set `replicates` to the number of replicate columns in each data set.
- `commands`: Optional. An ordered list of steps. Each step names its command in `cmd` (or the aliases `command` and `method`), and can include an `id` and a `params` object with `snake_case` keys.
- `exports`: Optional. An ordered list of project saves or table and figure exports. Each entry names its output file with `out` or `path`, and can also set `format`, `sheet`, `dpi`, `pretty`, `tab_index`, `pdf_version`, and `ttf_font`. To save the resulting project, use `format: "curvebook"` or `"curvebook.d"`.

## `run` script format

`curvebook-cli run <script> [--workdir <dir>] [--json]` reads a script of command steps, written either as newline-delimited JSON objects (NDJSON) or as a JSON array. Each step has the form `{"cmd":"...","id":"...","params":{...}}`, and the command can be named with `cmd`, `command`, or `method`. To read the script from standard input, pass `-` as the script name.

## Engine error codes and categories {#error-codes}

When the engine, the MCP server, or the CLI fails, it returns a stable `snake_case` error code and a `retryable` boolean flag. The codes fall into seven categories: `input`, `state`, `format`, `io`, `policy`, `compute`, and `internal`. The [Tables & Error Codes Registry](../registry/tables.html#error-codes) contains the complete generated table.

## Command ID stability rules

The command IDs that you use in scripts, batch manifests, and MCP `run_command` calls stay the same across minor releases. See [Command IDs](../../command-ids.md) for the naming conventions, aliases, and compatibility rules for `snake_case` parameters.
