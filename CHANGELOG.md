# Wenlan fork history

[README](README.md) · [Русский](docs/fork-history.md) · [All 201 development commits](docs/fork-commits.md) · [Upstream changelog](CHANGELOG.upstream.md)

The fork starts at [Wenlan 0.23.4](https://github.com/wenlan-app/wenlan/commit/17c4bdf2574cf8d8472b5f26fe67f0e4555e4d95). The dates below group development commits, not binary releases. Wenlan already had pages, spaces, Steep, Atlas, search and MCP. The fork connects those features to a repeatable project import and tests what an agent actually receives.

## 2026-12-16 — Local acceleration

- **Encoding.** Enabled CUDA paths for ONNX Runtime and llama.cpp on Windows. Grouped similar text lengths across encoder sessions and restored input order before storing results. This reduces padding without associating a vector with the wrong page.
- **Retrieval.** Added a local Giga encoder, model fingerprints and dimension checks to detect incompatible indexes. Added incremental exact vector search with cuBLAS and CUB. A nearby vector suggests a candidate; it cannot establish a factual relationship. See [build options](CUDA-WINDOWS.md).

## 2026-12-17 — Local processing and evidence

- Mapped transcript passages to their sources and arranged events chronologically. Added streaming response checks to distinguish completed output from an interrupted stream.
- Connected managed local synthesis to wiki generation and Steep. Added Russian instructions, accounting for input coverage, restart handling and GPU placement controls.
- Added Windows launchers, a Rust transcript smoke test and ETW profiling. The [archived utilities](archive/pilot-tools/README.md) document early experiments; use the CLI for new imports.

## 2026-12-23 — From project sources to agent answers

### Source coverage

- Moved reusable import logic into [Wenlan core](crates/wenlan-core/src/project_batch). A profile describes sources instead of requiring a new collector per project.
- Added Claude Code and Codex records, annotations, mixed conversations, compressed JSONL, Markdown sections, memory notes, research tables, issue forms and release notes. Preserved question and answer boundaries.
- Tracked pinned Git trees, submodules and GitHub issues, pull requests, comments and reopen events. A later complaint must not silently replace the earlier release record.
- Added audits for chat coverage, unreadable inputs and held material. Compared planned ranges with physical records. An audit cannot find a source that was never included in the profile.

### Cleanup and repeatable planning

- Used terminal section parsing and tokf to separate command output from conclusions and diagnostics. Added checks for secrets and embedded assets before external processing.
- Added FastCDC chunking, exact duplicate checks, compressed storage and occurrence maps. A single result can point to several origins. Similar wording alone is not a duplicate.
- Added plan verification, delta preparation, staging and adoption. Input coverage can be checked independently of response coverage.

### Provider requests and repair

- Added OpenAI Batch planning, validation and submission. Added [regular Responses](docs/project-batch.md#regular-responses-live-import) for earlier feedback without waiting for a whole batch.
- Replaced a single queue position with work, attempt and response identifiers. Independent requests can complete out of order while validation, corrections and page writes continue.
- Kept response receipts separate from accepted claims. Added bounded correction with validation feedback, refusal handling, partial results and review of uncertain network outcomes. A lost connection does not prove that the provider did not bill the request.
- Added local rechecks, duplicate tracing and a recovery plan that distinguishes missing evidence from a missing receipt. [Replaying a publication](docs/project-batch.md#replaying-a-local-projection-after-an-interrupted-publication) does not require another generation.

### Wiki integrity and storage

- Checked quotes, direction of relationships, numerical conditions, literal operators and negation. Separated proposals from active rules and marked partially supported answers.
- Tracked generated page identities and publication generations, protected edited content and queued changed pages. Bound resumed work to the verified manifest to avoid mixing different plans.
- Grouped writes, reused prepared statements and indexed exact names, sources, reverse links and page windows. Avoided rewriting unchanged links. WAL snapshots let readers inspect committed data during an import.

### Agent retrieval

- Added cited project context through the local server, a Codex UserPromptSubmit integration and [retrieval probes](docs/project-batch.md#check-the-real-retrieval-path). MCP remains available for explicit queries.
- Tested FTS5 proximity, rank fusion and Russian stemming. Reverted stemming when it failed to improve overall retrieval. A nonempty answer can still cite the wrong version of a rule.

### Desktop and web

- Added directed relationships with evidence from the same claim, navigation to source pages, graph loading stages and visibility for small groups. Deferred unused Atlas layers.
- Showed recent documents while the inventory loads and paged through spaces beyond the first window. Indexed status, date and workspace reads instead of scanning the entire library for each window.
- Retired automatically generated call edges in product spaces and separated raw code from citations in the opt-in projection. This does **not** retroactively clean every existing page or guarantee that all technical names are absent.

### How to check a result

Follow one [source through to its article](docs/project-batch.md#verify-the-path-from-a-source-to-an-article), then ask an agent a question that depends on its date or conditions. Compare the answer with the original passage. A successful API response, a page count and a graph count measure different stages; none establishes knowledge quality on its own.
