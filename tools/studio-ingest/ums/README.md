# Offline snapshot audit

For new imports, use the [Wenlan CLI](../../../docs/project-batch.md). These tools inspect earlier snapshot formats. They do not run the server or publish pages.

## Inspect an existing snapshot first

Use results.json (latest overall), archive-check.json, source-check.json, missing-versions.json, worktrees.json, extra-trees.json, legacy-trees.json, related-trees.json and corpus.sqlite. Other metrics such as totals.json and coverage.json are checkpoint-specific, **not** final. A nonempty SQLite file is not proof a stage completed. Check verification, stage counts and the independent source checks. Preserve existing snapshots; never delete or overwrite an input. Do not import the conversation, handoffs or answer keys into the corpus.

records stores occurrences (stage, path, pos, actor, stamp, digest, reason, scope, raw hash, metadata); inventory stores source decisions and evidence for excluded files. aligned keeps alternative events. credential_refs holds variable/file references only; not values. issues includes earlier errors; some are resolved in later stages. documents is a dictionary of distinct cleaned texts with ordered byte recipes, **not complete prompts**. The document scope describes first storage, not every occurrence. For clean retrieval consider the record's scope and origin: quarantine review/reference material and raw data dumps; use linked only after topic checks. Never treat all rows, or even the canonical view, as authorized input to a model. A timestamp may be filesystem mtime rather than the event date.

Verify the joined corpus with verify.verify_documents from this directory. It rebuilds each entry in ID order by combining its own Zstandard payload ranges with references to verified earlier ranges. Match SHA-256, then use records.digest to address the complete text. Ranges are not semantic chunks or training examples. Identical fragments are a storage optimization only. Never infer coverage of the original universe, semantic quality or user approval from a successful round trip.
