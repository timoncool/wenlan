# Historical snapshot audit — not the Wenlan ingestion workflow

The product goal is repeatable project ingestion **inside Wenlan**, in Rust. One complete project is the pilot, not a sample within that project. Source discovery, normalization, lossless deduplication, review, balanced OpenAI batches (at most three active), validation, evidence, wiki, graph and retrieval must work without a separate Python runner. These scripts are a historical inventory and a regression baseline only. Do not upload the database, assume a scope tag authorizes disclosure, or use the stage list below as end-user instructions.

Private offline evidence preparation, not a Wenlan server, search index, data export, or instruction to spend money. Run under Windows from the source parent D:/Projects/TEMP. Keep output on a private volume outside source control. Scripts read locally installed Python packages (orjson, zstandard, pymupdf and python-docx); Rust dependencies were built offline. Do not run the original archive scripts directly.

First read START-HERE-Knowledge.md and HANDOFF-UMS-corpus-20261222.md at the workspace root, then inspect:

* ../src/main.rs Session::parse and ../src/bin/compact.rs Dict::index and chunk. The bridge ../src/bin/ums.rs directly uses both; it calls parse before the historical finish filter, so selection annotations, alternative messages and mirrors can be reconciled. The old pack picker is not involved.
* ../../../crates/wenlan-cli/src/commands/terminal_sections.rs: tokf report cuts. This project's build.rs imports that implementation. The CLI uses length-prefixed local pipes, not HTTP.
* ../../../archive/pilot-tools/studios_import.py: draft_parts handles Write, Edit and MultiEdit; importing that module no longer creates the old Wenlan directory. Proposed patches are never automatically treated as released code.
* Legacy identifiers: YuE2, UMS, ACE-Step Studio (including different Python and C++ checkouts), MiniMax Music3 Studio. Keep separate identities, commits and timestamps, not a retroactive rename. Bulka, Foundation Music Lab, shared libraries, launchers and hub clients are related sources, not proofs of UMS capabilities.

## Inspect an existing snapshot first

Use results.json (latest overall), archive-check.json, source-check.json, missing-versions.json, worktrees.json, extra-trees.json, legacy-trees.json, related-trees.json and corpus.sqlite. Other metrics such as totals.json and coverage.json are checkpoint-specific, **not** final. A nonempty SQLite file is not proof a stage completed. Check verification, stage counts and the independent source checks. Preserve existing snapshots; never delete or overwrite an input. Do not import the conversation, handoffs or answer keys into the corpus.

records stores occurrences (stage, path, pos, actor, stamp, digest, reason, scope, raw hash, metadata); inventory stores source decisions and evidence for excluded files. aligned keeps alternative events. credential_refs holds variable/file references only; not values. issues includes earlier errors; some are resolved in later stages. documents is a dictionary of distinct cleaned texts with ordered byte recipes, **not complete prompts**. The document scope describes first storage, not every occurrence. For clean retrieval consider the record's scope and origin: quarantine review/reference material and raw data dumps; use linked only after topic checks. Never treat all rows, or even the canonical view, as authorized input to a model. A timestamp may be filesystem mtime rather than the event date.

Verify the joined corpus with verify.verify_documents from this directory. It rebuilds each entry in ID order by combining its own Zstandard payload ranges with references to verified earlier ranges. Match SHA-256, then use records.digest to address the complete text. Ranges are not semantic chunks or training examples. Identical fragments are a storage optimization only. Never infer coverage of the original universe, semantic quality or user approval from a successful round trip.

## Rebuilding a *separate* snapshot, only if requested

Build offline: cargo build --release --offline --manifest-path Wenlan-Recovery/tools/studio-ingest/Cargo.toml --bin ums, and cargo build --release --offline --manifest-path Wenlan-Recovery/tools/studio-ingest/ums/Cargo.toml.
Stages are invoked as python -I -B -X utf8 Wenlan-Recovery/tools/studio-ingest/ums/run.py OUTPUT STAGE. No global runner, model, keys, or network are needed.

Order for this experiment: chats (independent comparison and path scan), history (read-only state and projections), audit (original Rust on all nonexcluded sessions), more, files, extra, verify, check, finish, fields, archives, crosscheck, drafts, lineage, legacy_chats, related, combine, results. Do not substitute the first scan for the Rust audit or assume earlier snapshots contain the later stages. Never run multiple corpus writers simultaneously. Independent parsing uses all logical CPU workers. File cleanup, hashing and compression now happen before the SQLite writer. The reference dictionary and verification have dependencies; no maximum throughput is claimed.

The old Python comparison path pre-dates Rust reconciliation. Fresh runs use complete QA structures, do not reapply the old field whitelist. Until all of the entry checks agree, treat the output as a candidate archive. For ongoing use, delta scheduling, review of source scope and quality checks are separate unfinished work. Not a guarantee of stable APIs, repeated batch processing, or automatic knowledge extraction.
