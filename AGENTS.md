# infi-G — agent notes

infi-G (local working folder: `NANOBEATS 2.0`): Rust core + Compose Multiplatform, MIT-licensed dependencies only.

## Web research

Live web access is the `exa` MCP server (`mcp.json`), which exposes:

| Tool | Use for |
| --- | --- |
| `web_search_exa` | Default. Semantic search, returns highlights per result. |
| `web_fetch_exa` | Known URLs, or when highlights are too thin. Batch URLs in one call. |
| `agent_run` | Multi-step research, list-building, enrichment. Async: set `effort`, then poll the returned `runId` and check how the run ended before reading output. |

Rules (from the `build-with-exa` skill):

- Write the query as a description of the ideal page, not keywords.
- This MCP build takes no separate `objective` parameter, so fold the ranking intent into the query: which sources should come first, what to exclude, which facts or figures to pull.
- Leave `numResults` alone unless a specific count is the point. No category or domain filters unless explicitly asked.
- Recency goes in the query words ("latest", "recent"). Date filters only for a stated bounded window ("last seven days").
- Do not stack `highlights`, `text` and `summary` on one call. `summary` costs one LLM call per result.
- Design/reference lookups go to the `design-inspiration` tools, not Exa.

### Calling Exa from app code (exa-js / exa-py / raw HTTP)

Recommended request, nothing more:

```json
{ "query": "...", "type": "auto", "contents": { "highlights": true } }
```

Add `objective` whenever the search is one step of a larger task. `type: "deep"` only for wide schemas or multi-search synthesis; `lite` only for latency-critical paths (it rejects freshness options). Structured extraction belongs in `outputSchema` with keep/drop rules in `systemPrompt` — never in the query text.

### If the app exposes search to an LLM

The tool must take `objective` as a required string alongside `query`, with this description verbatim:

```text
Goal for this search turn; say which documents should rank first, which should be excluded, and what specific facts or figures to pull from them.
```

And the app's system prompt must carry:

```text
Call web_search before answering unless you're certain the answer can't have changed since your training cutoff.
```

## Secrets

`mcp.json` holds `EXA_API_KEY` and `SERPER_API_KEY` in server `env` blocks. It is gitignored on purpose — do not commit it, and do not paste keys into source files.
