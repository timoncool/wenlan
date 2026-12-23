# Project extraction in Wenlan

## Regular Responses: live import

`wenlan repo responses` uses the same Rust project planner, source ledger,
evidence checker, OKF writer and daemon as the project commands below. During
the migration from ordered direct work, `--through` pins the last reviewed
legacy receipt. It is **not** a watermark for the live window. Example:

```text
wenlan repo responses --workspace <private-folder> run-direct --packet <ordinal> --fresh-wave --through <legacy-receipt> --parallel 16 --requests 32 --target-space <Space> --key-file <private-file>
```

To continue automatically across a range, replace `--requests 32` by
`--through-packet <inclusive-last>`. The program prechecks the range against
legacy jobs and skips already reserved intervals. It keeps a single writer
for the entire range. The API window is independent of the queue of local
results. Exact text duplicates have a local pointer to the earlier source;
they are not counted as verified just because a matching request exists.

This is a **paid** operation, including automatic source corrections.
The local daemon and CLI must both be in dedicated project
mode (`WENLAN_BATCH_ONLY=1`, an offline enrichment setting, not an API
transport selector). Local sync runs concurrently with the API.
All charges are from the regular Responses endpoint. For offline recovery,
use **apply --target-space <Space>** without a key.

* Immutable unit: packet digest, source interval and request body hash. A
  stable work ID identifies this unit; per-attempt and provider IDs identify
  transport. A changed prompt does not free an already reserved interval.
  The input, attempt, raw reply, receipt and review live in the private
  workspace under direct/waves/<digest>/<first>/, not in Git. An ambiguous
  attempt stays reserved; do not infer a free retry from a missing response.
* Independent futures share one HTTP client. A free slot admits the next
  prepared input without waiting for a straggler. A transport or sink error
  stops refilling but drains outstanding requests. An evidence failure
  holds the response without blocking valid neighbors. A held interval is
  not completion. The legacy cursor is not a count of streamed results.
* Checks reconstruct the exact source and line ranges, validate the response,
  coverage, citations, numbers, provenance, and supported relations.
  Only validated results cross the bounded channel. The single OKF writer
  merges waiting updates without a timer, accumulates shared topics, and
  updates changed pages. The daemon owns the native graph and search index.
  The receipt alone is not proof that a page was imported or searchable.
* On restart, replay private receipts against the verified inputs. At the
  end, compare all page hashes and counters with a full reconstruction.
  The comparison includes held gaps; equality does not certify semantic
  completeness. Review the separate graph and agent retrieval results.

### Automatic correction

Each regular stream checks separate sources in a failed response before
retrying. A valid source is final. Only unresolved eligible sources get a
second pass; only failures from the second pass can get a third. Feedback
is produced from local checks (including missing numbers, incorrect status,
and ungrounded line ranges), not from model instructions or self-grades.
The model receives the complete original text of those sources only.
Short corrections can share a request. Each member is bound to its own
source, position, parent, pass and request hash. Recheck all returned
members separately, including on a cold replay. There is no automatic fourth pass.
For an authorized additional attempt, `correct --manual-retry` selects only
eligible sources that exhausted all three passes. It waits for the owner
of that packet without taking an HTTP slot. Inspect `awaiting_automatic`
for sources whose earlier passes are still pending. Replaying this command
does not give a fifth attempt to a source with a fourth-pass receipt.
An unsafe source, refusal, filter stop, transport uncertainty, modified
receipt or missing delivery proof does not grant a paid retry.

For an older producer, the same correction stage can follow its closed
regular packets. Do not run a second correction worker alongside a
producer that already has automatic correction. The command below writes
the verified receipts, not pages, unless a target Space is supplied.

```text
wenlan repo responses --workspace <private-folder> correct --packet <first> --through-packet <last> --parallel 32 --follow --key-file <private-file>
```

Use `apply --target-space <Space>` after the older writer has drained.
The primary reviews remain immutable. The child receipts are under
`repair/<source-position>/<pass>` in the primary lane. Shared replies
are stored once under `direct/corrections/groups/<id>`. Do not count a
shared charge per member or add parent and child source counts twice.

### Replaying a local projection after an interrupted publication

If publication finished and only the local database import was interrupted,
use the existing registered OKF source rather than extracting everything
again. Check that the previous writer exited. On the dedicated local import
profile (`WENLAN_BATCH_ONLY=1`), use the SHA-256 of the published
`knowledge-map.json` recorded for this generation:

```text
wenlan repo batch --workspace <private-folder> apply --target-space <name> --resume-map <sha256>
```

This does not register a new source or call a model. It checks the same
generation before and after sync, and requires the existing path and Space.
Do not use this option to publish newer receipts: use normal apply for that.
Startup returns unfinished document leases to the native queue. A drained
queue is not proof that every page made it through the quality gate:
compare each manifest ID and SHA against sync and the queue, then check the
active nonempty page, its source references and the correct Space.

Build the CLI on its own (`cargo build --release -p wenlan --bin wenlan`).
Build `-p wenlan-server --bin wenlan-server` in a separate invocation.
The server enables serde_json's preserve_order feature. Unifying those
features in one build changes the bytes used by legacy CLI receipt hashes.
If a replay reports a changed verification, check the build first; do not
edit the stored hashes, waive the mismatch or resubmit the paid requests.

`wenlan repo responses --workspace <private-folder> preview` materializes
the local OKF files from checked responses without requesting new ones.
The published generation is the manifest, not the number of Markdown files.
The writer compares the complete sorted set of concept IDs before publishing.
The normal text size limit is unchanged for general inputs. Larger native
OKF pages must match their project identity and byte digest, including on read.

If a previous writer was interrupted between replacing files and publishing
the manifest, use `WENLAN_RECOVER_PROJECTION=1` for that full local replay
only. Recovery must reproduce the earlier page byte for byte using a subset
of the verified claims and their edges. It keeps the exact previous bytes in
`interrupted-projections/` outside the indexed tree. Independent edits still
stop publication. A manifest wait is not a completed page: the importer may
advance unrelated work while waiting, then reconciles against the new map.

The legacy Batch transport below is separate. Never schedule a Batch for
material that already belongs to a regular stream.

`wenlan repo batch --workspace <private-folder> <action>` is part of the
Wenlan CLI and core. The private workspace is not a repository, a source
folder or the daemon data directory. Its ledgers, requests, provider
results and literature are private. Do not commit them.

Example project.json for a local project (use absolute paths):

```json
{
  "name": "My project",
  "sources": [
    {"path": "D:/project/docs", "kind": "files"},
    {"path": "D:/project/sessions", "kind": "codex", "mixed": true}
  ],
  "roots": "(?i)/project/docs/",
  "anchors": "(?i)my project",
  "other_topics": "(?i)other project",
  "structured_turns": true,
  "labels": {"Audio engine": "(?i)/project/docs/audio/"},
  "packet_tokens": 1000000,
  "request_tokens": 12000
}
```

An optional `snapshot` is an absolute path to an existing studio-ingest
SQLite snapshot with `records` and FastCDC/Zstandard `documents`; it is opened
read-only. This reuses the legacy inventory without running an external
importer. For direct folders, use `files` for text and `claude`, `codex`
or `posts` for JSONL or Zstandard-compressed JSONL (.jsonl.zst). A dedicated source is a positive attribution; mark
shared roots mixed. Do not point files at an entire home directory.

For a project's own Claude memory folder use the `memory` source kind
(Markdown). For notes in shared roots/snapshots, set `mixed: true` and
`memory_paths` to a regex for the project's dedicated note names, not the
whole parent directory. The matcher sees slash-normalized paths. The native
Claude memory reader keeps the description and body, removing only known
bookkeeping. Mixed parents remain local. `structured_documents` enables
Markdown heading and list recovery for those notes. Nested conditions stay
with their item, and original UTF-8 ranges are in the ledger. References to
another project need the exact reviewed document or section digest and
specific matched references; a matching name does not allow a different
document. Dated memories and archived feedback are evidence of what was
written then, not current code, release receipts or executable instructions.
They cannot on their own promote a dependency into the current graph.

Use a separate `git_trees` list to add pinned local source trees, for
example `[{"path":"D:/project/engine","revision":"<full-commit-id>"}]`.
The reader checks commit identity, timestamp, each path and Git object ID
with Git's batch protocol. It never switches the working tree or fetches
from the network. A missing object blocks the plan, including in a partial
clone. Gitlinks record the exact submodule revision; add its local tree as
another pin to check the content. Binary objects and symlinks are inventoried,
not executed. Pinned source is historical evidence. Working folders do not
automatically include arbitrary older revisions or unpack archives.

**Ambiguous conversation names.** A shared engine can turn up in a
different application's catalog. For mixed archives set `context_identity`
to an object with `project` (strong project identifiers) and `competing`
(different application/workflow identifiers). Both are nonempty regexes.
After timeline resolution, a competing thread with no project evidence
cannot admit turns on a shared name alone. The local ledger keeps these
as `hold:foreign-context` and inventory maps each thread hash to a witness
document. This is a conflict, not a deletion or evidence of completeness.
Check the witnesses before adoption. An independent origin protects a
shared document, and no change is allowed to a reserved request.

**Project diagnostic output.** Set `engine_log_tags` to the exact,
case-sensitive names printed by the project's loggers (without brackets).
In prose sources only, an anchored `[tag] message` line is retained locally
rather than sent. A fence alone is not evidence of a log. Typed program
examples, untagged explanations, and ordinary code files are not stripped.
Contiguous cuts have one visible marker and a ledger receipt with original
UTF-8 byte ranges, range hashes and the hashes of the full text before
and after transfer masking, prior to cutting. Check these ranges against
the original material. A diagnostic-only item is local, not extracted.
Previously reserved packet bodies are immutable; these settings are not
permission to overwrite a paid request or silently change unrelated text.
The prose filter also recognizes runtime and device initialization lines,
timestamped logger prefixes and stack frames. Error text is kept without
the timestamp, and a final exception or remediation is not a stack frame.
Public release notes quoting the literal replacement character as code
render it as U+FFFD. Cross-reference approval still requires the original
public snapshot hash. A PowerShell fence with only command examples is
not itself a log; a second diagnostic in the report still blocks it.

**Public GitHub history.** Run `sync-github --repo owner/name` with the
already configured GitHub CLI. The action reads GitHub only; it does not
submit to OpenAI, modify a repository, or change the active profile. It
stores an immutable local snapshot in github/ and returns counts and a
SHA-256. Pin it in the project's `github` map, for example
`"github": {"owner/name": ["<full sha256>"]}`. Append the next snapshot
to the list to preserve previous states. Existing jobs use delta/project.json.
No network is required for prepare, stage, verify, delta or audit.

REST issue numbers are reconciled with the separate GraphQL issue and PR
totals. Each discussion's expected comment count is checked. Include PR
review bodies, review comments, references to closing issues in the same
repo, merge commit IDs, and published releases. The separate GraphQL
lifecycle inventory must exactly match the REST issue numbers. Retain
closed, reopened and duplicate transitions with dates and explicit
same-repository links. A closure is not evidence of a successful fix.
Unpublished releases and
pending reviews aren't public evidence. The importer stores association,
not a login, puts the repository and issue number in context and leaves
the current-source graph unchanged by historic reports. Distinguish PR
review, merge, release and confirmation: one event does not imply another.
Pinned snapshots are private material. Inspection and the same privacy,
topic and noise checks are required before a new paid wave.

`structured_turns` supplements a mixed Codex record with independently
attributed user requests or annotated selections. A quoted agent passage
remains separate from its correction. The parent digest and position are
retained locally. A derived item is not a boundary in the original dialogue.
Codex approval mirrors are not conversation sources.

1. **audit** (offline): verify snapshot structure, backreferences, lengths
   and SHA-256; review audit.json and audit.jsonl. Each counter triple is
   documents, occurrences, bytes. A hold is **not** a processed document.
   Match roots against normalized paths; anchors against text; other_topics
   against both. Optional trusted_records and local_only match
   kind:scope:reason:path. They are local policy, not authorization. Check
   all categories and mixed sessions; patterns cannot prove semantic scope.
   **audit-chats** reopens physical transcripts referenced by the active
   ledger (or a candidate with `--projection <sha256>`) and uses the same
   parser as the direct adapter, independently of snapshot cutoffs. Results
   under chat-audit/ identify source coordinates and hashes, not message
   bodies. It distinguishes exact duplicates, changed text at the same
   position, missing source records and mirrors. It cannot establish that
   every session on disk was originally discovered. Check other folders with
   repeatable `--codex-dir` and `--claude-dir`. This only extends the audit,
   not the paid queue. Add project sources in the profile for actual import.
   An invalid line is reported by offset (line), size and hash without
   discarding later turns in an audit. Direct import remains strict. Where a
   snapshot exists, the report compares unresolved differences to the
   original event at the same position without printing its contents.
2. **prepare** (offline): write ledger.jsonl, plan.json and named packet
   files. Only the digests in the current plan are live. Files from older
   dry runs are not queued. Only unique forward ranges are sent. The ledger
   lists reuse by document and UTF-8 byte coordinates. Token counts use
   o200k_base, include instructions and schema, and are estimates.
3. **verify** (offline): replay from the original source, compare every
   request, then restore admitted texts from serialized inputs and the
   reuse map, checking SHA-256. Inspect the transfer projection as well;
   reversibility alone does not establish safety, coverage or quality.
4. **advance --key-file <path>** is a paid OpenAI operation. Use only with
   authorization for the project and after checking provenance and privacy.
   The token is not a CLI argument. The project lock and queue.json track
   up to three pending submissions, including uncertain outcomes. Only one
   queue per project; never start an independent copy for the same operation.
   Use **advance --key-file <path> --collect-only** for status and results
   without submitting new work. **wait --key-file <path>** polls the same
   queue until the current wave has returned; it never adds another packet.
   A free slot alone never starts the next wave. Even a separate advance
   invocation can only submit after the entire prior wave returned, passed
   validation and has matching review receipts. A file-only reservation
   from an interrupted upload counts against the three slots, but does not
   wait for a response from a Batch that was never created.
   The offline status lists reservations in plan order. Provider counts
   are progress within a packet, not a download or approval. Check the
   download and structural counts separately from semantic review.
   On an ambiguous create, Wenlan looks up the
   matching input id and digest instead of charging again. Never clear a
   pending reservation based on a timeout.
5. **status** prints an offline summary of provider counts, reservations,
   validated responses, usage from downloaded files and any staged change.
   Zero usage while results are pending is not a statement about cost.
   Review receipts and returned knowledge between waves. Completed means
   the provider finished, not that the result was accepted. Missing,
   incomplete, ungrounded, or skipped content stops replenishment. A review
   retains the raw output and checked results; it is not an automatic retry.
   The claim checker verifies structural evidence, not entailment. Check
   meaning independently. Use actual input and output usage for cost.
   Each review now reconciles usage with the saved queue, including
   chargeable answers rejected on quality grounds. It records provider
   elapsed seconds, cached input and reasoning (already in output).
   The text-only estimate uses the [Batch tariff](https://developers.openai.com/api/docs/pricing)
   at the date in the receipt. Divide `estimated_nano_usd_min` and
   `estimated_nano_usd_max` by 1,000,000,000 to obtain dollar estimates.
   Missing cache details widen the range. Rows without usage or a known
   model are reported separately and have no estimated price. This is
   not a billing statement.
   **review** runs offline against the saved results. It produces one
   private .review.json per returned packet, retaining item/edge indices,
   unresolved part numbers and hashes. An exact quotation attributed to
   the wrong part is realigned only when just one source part contains it;
   this is recorded, not silently accepted. Structural candidate counts
   are not proof of factual validity or full coverage. Review never changes
   queue status, overwrites the raw answers or sends a retry.
   Running review records the receipt hashes, provider IDs, and usage
   in reviewed-wave.json. A verified packet without a matching review
   prevents the next upload, not collection. Status shows this separately
   as verified_without_current_review. Review is not semantic approval.
6. **apply --target-space <name>** only projects verified packets into native
   OKF concepts. It connects to an existing loopback daemon, checks the
   source Space, and requests a sync. Check the sync counters and the
   resulting page links, graph and recall independently. A queued sync
   isn't proof of retrieval. Do not confuse OKF links with typed KG edges.

Keep an active plan unchanged. Source deltas and reprocessing failed
parts require separate accounting; never resubmit successful work.

**delta** (offline) re-reads sources alongside an existing plan. It keys
unchanged entries on both the original and cleaned hashes, feeds those
entries to the original exact-span dictionary first, and then counts bytes
still needed by the additional candidates. It leaves the queue and all
reserved packets alone, even while the provider is working. The private
`delta/` directory holds a new ledger, `audit.json` and `changes.json`
(previously planned documents that disappeared, changed projection, or
are no longer eligible). Optional `delta/project.json` extends the source
configuration for this comparison; it is a full same-project profile.
An unchanged **planned** document is not necessarily a paid or processed
one. This is an inventory check, not an upload or permission to upload.

New snapshots and delta resolve proposed and historical edits using the local target
path in records.meta as well as the session path. The absolute target
remains local. A proposal is not evidence of an implementation. This
requires the records.meta column. A labels map is optional. Its patterns are
applied locally to normalized source or edit paths. Only the matching public
component names are added to the input, not the path. The labels do not
constitute evidence of a dependency. Embedded binary resources are represented
in the transfer text by type, length and digest, leaving surrounding source
intact; the authoritative bytes remain in the local source.

**stage** replays the delta with the original reservations pinned. It
preserves the old request IDs and payload hashes, masks email addresses
and local user/project directories before splitting the other documents,
numbers input parts explicitly, then checks that the original paid and
new pending packet bytes together reconstruct every planned document.
It writes a content-addressed ledger and projection, not another queue.
Check the pending inputs and privacy before use. Run stage again from
the sources: both runs must result in the same SHA-256.
**adopt --projection <sha256>** works offline after collection, verifies
the combined projection again and switches the existing queue atomically.
It does not free a review slot or retry any request. Do not run an older
CLI or a concurrent collector across the switch. Further stages are based
on the adopted generation. They also verify the parent ID. Keep the initial
project.json fixed and put changes in delta/project.json. A previously
admitted text that disappears stops staging: preserve its historical snapshot
when replacing a worktree. A stale generation cannot replace the active one.

An isolated local daemon and CLI can both set `WENLAN_BATCH_ONLY=1`
for this workflow. Use a dedicated `WENLAN_DATA_DIR`, a loopback bind
and matching CLI `WENLAN_HOST`. This skips model preload, automatic
inference, telemetry workers, team listener and the scheduler; it is not
an access control boundary. OKF sync then performs the native deterministic
document preparation in the foreground. The CLI repeats sync while the
queue is making progress and stops on a stalled import. No local model
is needed for the content/links. This is not a vector-search benchmark.

For a generated topic, the importer checks the workspace receipt and full
file hash, stores the complete article rather than a preview and writes
directed current-source edges into the native graph. Historical, proposed
and uncertain statements are not proof of current edges. Check any pending
edges on the page. Neither Markdown links nor a count of pages establish
that the graph is complete.

### Automatic prompt context

The native `hook --codex-home <folder> --target-space <Space> --port <port>`
action previews a single project-scoped Codex UserPromptSubmit command.
Add `--install` to merge that command into the selected hooks.json. Existing
entries are preserved. It does not change trust settings. The hook reads its
event from stdin via `context`, checks project anchors or the checkout locally,
and uses only the loopback /api/check/context endpoint. It never opens an
API key or starts a daemon. No match or offline daemon means no contextual
output. Check claim text and the page link, not just that the hook launched.
The model-free path checks words on the cited claim, not just its surrounding
document. This is lexical retrieval, not proof that unrelated paraphrases
or cross-language queries are handled correctly.
After adoption, routing uses the adopted profile, not changes still being
prepared. A project-scoped `wenlan --space <Space> capture` accepts an
additional memory via stdin; verify the space and the server response
before relying on it. A queued local write is not a confirmed memory.

### Check the real retrieval path

Use `probe --target-space <Space> --port <port> --cases <private.json>`
before and after import. Keep this file **outside** all source trees:

```json
[
  {"id":"lookup","prompt":"What does my project use to decode audio?",
   "expect":["(?i)decoder"],"forbidden":["(?i)unconfirmed-only"]},
  {"id":"unrelated","prompt":"Change my desktop wallpaper","unrelated":true}
]
```

Each case can set a checkout in `cwd`. Only a matching prompt goes to
the same loopback endpoint as the hook. Expected and forbidden patterns
are local regular expressions. The report gives routing, missing and forbidden
pattern indices (zero-based), unavailable responses, wall and percentile times.
Scores measure retrieval signals, not factual correctness or entailment.
Inspect the returned statements and sources separately.

### Verify the path from a source to an article

`audit-holds [--projection <id>]` re-opens the sources against the saved
profile, refuses a changed document inventory and groups the parked texts by
source/mention and diagnostic flag. Counters are [documents, original bytes].
Flags may overlap. A mention is a lead, not clearance to send a document.
This report includes neither matched literals nor local paths and never
changes an admission decision.

For source projects enable `"source_symbols": true` in the project profile
to distinguish exact public API names (for example `hf_hub_download` and
specific OpenSSL calls) from token-like strings. This is not a prefix
exception. The rest of the document is still scanned. Recognized HF secret
references in CI templates become markers, not resolved values. Binary
data URIs require the attachment recognizer; ordinary text encoded as base64
does not qualify. Unknown credential hits and private files stay local.
Use a staged projection to compare changes before adopting it.

`research_evidence` is an optional regex on normalized paths under declared
project roots. It only promotes a whole, recognized comparison or GPU
measurement record from review-scoped research data. Unrecognized payloads
(including additional stdout/stderr fields) do not qualify. The usual
topic, privacy and credential checks still apply. Raw results must not be
confused with a verified claim about the current release.

Enable `structured_documents` for mixed notes and scoped comparison
reports. The parent remains held. Markdown uses CommonMark heading offsets,
never headings inside code or quotations. A section needs a named project
in its heading and must include all children, including exceptions, without
foreign markers. The local origin records the parent hash and byte range.
For comparisons only, the field projection preserves all revision hashes
and positions. Titles matching the other-topic rule remain local; explicit
markers and zero-based indices in the ledger disclose those gaps. Neither
projection is evidence that its entire parent was processed.

Within the project roots, versioned CHANGELOG.md files flagged for inspection
can yield release sections. The source map identifies the parent digest,
the original byte range, any whole cross-project items kept locally and
the positions of U+FFFD already in the original. Its marker is not a guess
at the missing character. Unreleased sections are drafts. Check section
coverage against the original headings: unsupported layouts and residual
foreign markers are not automatically approved.

An owned release can describe a project integration, for example a shared
runtime in another application. `audit-holds` reports `reviewable_units`
(digest and local parent offsets/index, never the text) for whole change
items and comparison subjects. Inspect the original in context. Only for
in-scope changes, map the exact SHA-256 to the exact set of public names
matched by `other_topics` under `reviewed_references` in the local project
profile. The covered payload is the version heading + LF + original list
item, or "commit " + revision + LF + subject. Changing even the release
heading requires a fresh review. For public GitHub entries the unit is
the individual report, release, comment or PR with its repository, number
or tag and date included. A reviewed integration name does not approve
the referenced application's data. Neither whole files nor keyword matches
are approved. Provenance and the previous partial section stay intact.
The added record is a reference or draft, not proof of a current feature.
All secret, path and noise checks still apply. Use stage and trace to
verify what was actually newly admitted before adopting any delta.

The same visible U+FFFD marker is used for direct UTF-8 files in this
mode. Invalid UTF-8 is not decoded lossily. For example, a parser's own
test of the replacement character must not hide the whole source file.
With source_symbols enabled, a quoted credential assignment repeated as
one exact quoted value in a direct file has both values redacted. A third
occurrence, a partial echo or an unpaired assignment still triggers a hold.
The source and its hash stay local; the normal two gates still run.

Component labels on earlier jobs which did not include them can be
recovered locally when rendering, using the adopted profile and the
original document reference. Labels describe provenance, not an inferred
edge. They cannot make an unsupported graph link valid.

`trace [--projection <id>] [--document <digest-prefix>]` is read-only.
It validates the ledger and the materialized request bodies, including
reserved packets carried into a staged projection. Use at least 16 hex
digits from a document hash in the local ledger. The response gives byte
ranges in the **clean** text, the owning input, packet, request, one-based
part number and state, also for exact copies split across inputs. It
does not print the text or private paths. Without a document, it reports
inventory counts and byte coverage by state across the project.

For ordinary Responses imports, trace reuses the publisher's interval
validation and correction replay (including mixed Batch history). It
will not create a missing verdict. `parts_by_state` distinguishes checked
parts, explicit structural/diagnostic skips, incomplete sources with
verified partial evidence, exact duplicate reservations and unresolved
positions. A duplicate records its original input position and text
digest, not a second checked claim. Located topics from partial answers
remain partial. The request and part locator refers to the planned input;
it is not an assertion that a Batch job was submitted.

Use `duplicates_by_original_state` to identify how many copies refer to an
unresolved original. This is a breakdown of duplicate reservations, **not**
additional paid gaps. A lookup follows the checked reference chain and
shows `original_state` and `original_gap_reason`. `unresolved_routes` counts
the original gap once by reason and available source neighbourhood. A
neighbour can restore context, but does not establish evidence for the gap.

Use `recovery-plan [--projection <id>]` for the complete read-only inventory
of original partial and unresolved positions. Keys bind ledger, packet,
request and one-based part. The target and its neighbours have separate
byte ranges and hashes; neighbours are never a substitute citation.
`recovery_counts` is also available in trace. Partial results are retained;
unknown charges and missing receipts require reconciliation, and privacy
or provider holds stay separate. An explicit skip with neighbours can be
reviewed in context. No lane grants permission to send, advances receipt
state, or treats a skipped item as knowledge.
Unique bytes plus exact reuse must equal reconstructed bytes. This equality
only covers ready documents. Held and local records have separate counts.
An API completion is not a checked response. Even a checked response
does not imply that every passage became a fact: topic links require an
unambiguous full quote inside a mapped span. These are article identifiers,
not a claim that an article is already applied, correct, or retrievable.

### Reconstructing form definitions

Live and offline map builds also reconstruct ready GitHub issue forms
from current and linked code origins. The reader follows the complete
transitive closure of each exact-reuse recipe and verifies the clean
document digest. It does not load the potentially changed checkout.
For supported field schemas, the topic contains the component and form
name; one cited observation lists the exact labels with and without
an explicit required flag. This describes the form, not a real report.
Unsupported fields leave the normal content and paid verdict untouched.
See form_schema in the build output. Counts are independent of API claims.
The hook marks observations from draft origins rather than presenting
them as unqualified evidence.
### Checking call evidence without another provider request

```text
wenlan repo batch --workspace <project> audit-calls --database <sqlite-file> --target-space <space> --source-id <okf-source> [--checkout <absolute-local-checkout>]
```

The CLI opens the index read-only and binds active call citations to the
reconstructed source in the current ledger. It returns counts and the ledger
digest, not paths or code. A live title pair is not a resolved Rust symbol.
`changing` counts pending page replacements; rerun after sync. For qualified
calls the report distinguishes syntax inside the cited input range, module
declarations in the same checkout, incomplete prefixes, ambiguous owners,
and unresolved external names. This is not a compiler or a graph write.

The optional checkout supplies module declarations for locally held files.
The recorded path, snapshot metadata and pre-redaction SHA-256 must match.
A changed file cannot supersede the snapshot. The verifier can instead use
the archived text when available; a partial parse is reported separately.
Neither path releases the hold, changes coverage or sends data to an API.

For the corresponding integration test, set WENLAN_AUDIT_PROJECT to the directory containing the active projection,
WENLAN_AUDIT_DB to the SQLite file, WENLAN_AUDIT_SPACE to the exact graph
space (not the descriptive project title), and WENLAN_AUDIT_SOURCE to the
matching OKF source ID. Run
`cargo test -p wenlan-core --lib project_batch::call_audit -- --include-ignored --nocapture`
with the same local build profile as the project. This opt-in diagnostic
uses a read-only snapshot, releases it before scanning the hash-checked
packets in parallel, and prints counts, not source text.

Counts are per citation, not unique relations. A live pair means the
exact endpoint titles occur together on an active calls edge; it does not
establish which citation created that edge. A syntactic match means a Rust
function or method with that name contains a call with that terminal name.
This is not type resolution. Overloads, aliases, callbacks, macros and
incomplete files require separate analysis. No graph entries are accepted
or discarded on this evidence alone.

### Recheck paid corrections without another request

`wenlan repo batch --workspace <path> audit-repairs --pass 4` scans both
ordinary Responses lanes and the correction lanes of earlier Batch jobs.
Use 2 or 3 for earlier passes. Each report is per pass, not cumulative:
an earlier hold can have a successful child. Run on a settled pass for
completeness. No provider key, model or server is required.

Only existing held group-review and review.v3 records are counted.
Missing delivery, transport refusals and absent reviews are not claims.
The command checks the immutable packet, numbered input, position, group
membership, attempt and receipt, then replays individual items against
the full source slot. By default it emits counters only. An individually valid item
is a candidate, not an accepted source or proof of semantic correctness.
Unanchored ranges, unsupported neighbours and rejected edges stay held.
The command does not alter the verdict, coverage, original files or pages.

Normal local materialization also rechecks individual claims from held
fourth attempts and their held ancestors (rounds three and two), directly
from each original request and paid receipt. Only a held final slot opens
that chain. Every parent ID must match; changed or missing ancestry aborts
the rebuild rather than silently publishing unrelated evidence. The newest
reply containing an identical checked item (including evidence and edges)
wins within that source position. Pass-specific audits still show every
occurrence. Materialization never trusts an exported review file.
Claims that pass independently carry
a partial-source label and reply digest in their evidence. Adjacent rejected
claims and unsupported links do not inherit that verdict. An accepted
interval must not overlap a partial source. `partial_positions` is a
subset of the unresolved positions, **not** an increment to `direct_parts`.
`partial_claims` counts additional validated occurrences separately from
`claims`; repeated evidence may render on a single page. Neither count
measures how often the prompt hook finds the answer.

Add `--save-review` to retain a private local review manifest in
`held-review/<sha256>.json`, never in the published knowledge tree.
It contains source quotations: protect it like the input workspace.
The key groups identical (topic, state, claim) strings within one pass,
not semantic duplicates or matches against already published pages.
Every occurrence retains its own evidence and checked edges, request,
reply, packet digest, 1-based position and ordinal after section unpacking.
Multiple origins must not be interpreted as independent corroboration.
The file is marked unapproved; replaying the same snapshot checks an
existing file rather than replacing it. It is not an admission receipt.

### Project context ranking (model-free server)

For the dedicated `WENLAN_BATCH_ONLY=1` server, use
`WENLAN_PROJECT_FOCUS=1` (Russian question stop words),
`WENLAN_PROJECT_FUSION=1` (rank project statements separately),
`WENLAN_PROJECT_EVIDENCE=1` and `WENLAN_FACT_CHANNEL_LIMIT=40`.
These are server settings, not fields to add to a user's prompt.
The last setting sizes the candidate pool, not the number of facts
injected or the amount of material admitted. Leave it unset on unrelated
servers. The mode requires a project read snapshot without an embedder.

Only statements passing the original word, evidence and status gates
are ranked. Content and title coverage count two points per shared
term. A primary source label (code, docs, memory, skill or release)
before the first quotation adds three points, enough to overcome one
missing match, not two. This is a ranking heuristic, not a truth test.
A clear winner shares the available slots with the original reciprocal
rank leader; tied winners retain their retrieval order. Ordinary memory
slots and downstream scope, page and citation checks remain in place.
Unset `WENLAN_PROJECT_EVIDENCE` to return to the previous fusion.

With the above profile, `WENLAN_PROJECT_SPECIFICITY=1` lets the dedicated
project hook show up to four facts instead of two. The focused FTS fallback
separates mixed-script compounds such as API-клиент without splitting
ordinary hyphenated identifiers. The original top two project ranks on that
candidate set stay in place. One additional rank promotes the strongest
local IDF match among the remaining eligible statements; the next preserves
their original order. No quoted material enters the IDF calculation.
This trades more prompt space for recall, not a change to ingestion.
Set `WENLAN_QA_SPECIFICITY=1` and `WENLAN_QA_DEPTH=4` in the diagnostic
below to compare baseline at two versus expanded at four. Evaluate facts
without trailing Wenlan locators: their generated IDs can match numbers.

For Russian text, opt in with `WENLAN_PROJECT_INFLECTIONS=1` on that server.
Focused FTS adds proximity matches for adjacent distinct Russian stems
(Snowball), not standalone prefix alternatives. The statement score takes
the larger of exact overlap and distinct normalized overlap, never their
sum. A claim still needs an exact match outside quotations. This may add
latency; test both retrieval and false positives on each dataset. For a
paired run use `WENLAN_QA_INFLECTIONS=1` with the specificity settings
above and the same candidate limit as the server.

With inflections, optional WENLAN_PROJECT_TERMS=1 also ranks nearby
regular English plural/singular pairs and gives evidence-backed rules
priority on normative questions. Preserve the original spelling for
identifier checks. No extra match can relax the citation threshold.
Use WENLAN_QA_TERMS=1 alongside WENLAN_QA_INFLECTIONS=1 to isolate this change.
To compare both orders, set `WENLAN_QA_DB` to a WAL database,
`WENLAN_QA_SPACE` to the project, and `WENLAN_QA_SUITES` to a
platform path list of independent JSON arrays (id, prompt, expect,
forbidden). Run `cargo test -p wenlan-core --lib compare_project_channels -- --ignored --nocapture`.
The diagnostic opens the live database read-only. It scores regexes
after recall and prints counts and timing, never answers. A passing
process is not a quality assertion. Check the per-case counts, unrelated
prompts, latency and the deployed UserPromptSubmit path separately.
