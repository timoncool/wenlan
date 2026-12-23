<div align="center">

<img src="app/icons/128x128.png" alt="" width="96" height="96" />

# Wenlan

**Find out why a project decision was made, what changed later and which source your AI agent can cite.**

[![Quick start](https://img.shields.io/badge/Quick_start-CLI-7c3aed?style=for-the-badge)](#quick-start)
[![Changes](https://img.shields.io/badge/Fork-Changes-0078D6?style=for-the-badge)](CHANGELOG.md)
[![Donate](https://img.shields.io/badge/Support-Donate-ff69b4?style=for-the-badge)](DONATE.md)

[![Core](https://img.shields.io/badge/core-Apache_2.0-blue?style=flat-square)](LICENSE)
[![App](https://img.shields.io/badge/app-AGPL_3.0-blue?style=flat-square)](app/LICENSE)
[![Stars](https://img.shields.io/github/stars/timoncool/wenlan?style=flat-square)](https://github.com/timoncool/wenlan/stargazers)
[![Last commit](https://img.shields.io/github/last-commit/timoncool/wenlan?style=flat-square)](https://github.com/timoncool/wenlan/commits/main)

**English** · [Русский](README.ru.md)

![Reading a page in the Wenlan example library](docs/assets/screenshots/v019-wiki-reading.png)

</div>

## What is Wenlan?

[Wenlan](https://github.com/wenlan-app/wenlan) is a local knowledge base. This fork connects project history to the pages you read and the context your agent receives. It can follow a decision across chat transcripts, notes, issue discussions and releases.

Suppose a release note says an import bug was fixed, but someone reopened the issue a week later. You want both events, in order, with links to the evidence. A second report matters, but by itself it doesn't prove a regression.

## What changed in this fork

### Project history across sources

Define folders, archives, aliases and matching rules in `project.json`. Each project gets its own profile. The same Rust importer reads the sources, checks coverage and prepares updates.

**Conversations.** Claude Code and Codex readers handle compressed JSONL, annotations on selected text and edits. In mixed threads, Wenlan ties each passage to its original event and nearby context. An unreadable event does not end the audit.

**Documents.** Markdown headings provide section context. Issue forms keep questions with answers, comparison tables keep results with measurement conditions, and changelogs include entries before the first numbered version.

**Git and GitHub.** Read a pinned tree without switching your checkout and verify blobs and submodule revisions. Issue and pull request timelines retain comments, reviews, linked changes, closures, reopenings and duplicate status.

### Cleanup and coverage before submission

**Terminal output.** Section parsing and tokf separate commands and long logs from incident descriptions, reproduction steps and diagnostic causes. Embedded images and compiled payloads are tracked separately from text. Reports on suspected secrets omit the matched values.

**Exact repeats.** FastCDC splits large documents into chunks. Identical content retains all occurrence locations, so one quotation can be traced to multiple sources. Semantic similarity alone does not collapse two versions of a rule.

**Updates.** Compare the plan with source messages and file ranges. Stage and verify a revised plan separately from the active one. When adopting it, Wenlan checks existing paid ranges and reports what changed.

### Local inference and two OpenAI modes

**Local processing.** Wenlan manages the model worker and checks that streamed output is complete. A separate mode imports saved results without starting a model and can defer embedding generation.

**Batch.** Wenlan balances files by size while preserving source order. Inspect a plan, submit a group, then collect outstanding jobs without submitting more. Provider usage and accepted claims have separate counters.

**Responses.** The next request can start as soon as a slot opens, even across packet boundaries. Submission, validation, corrections and database writes overlap. Each attempt has an identity, so answers can arrive out of order.

### Recovering individual results

**Corrections.** Two automatic correction passes after the original attempt target rejected fragments with validation feedback. Confirmed provider refusals are isolated rather than retried or allowed to block unrelated work.

**Gap analysis.** Distinguish an unattempted request, a missing response, a provider skip and an unsupported quotation. A recovery plan does not submit paid work. Connections that drop before the outcome is known are tracked separately.

**Local replay.** Revalidate a saved response and publish it locally. Individually supported claims from partial responses retain a record of where they came from.

### From quotation to page and graph

**Evidence checks.** Wenlan matches quotes to the relevant section and checks numeric bounds, units, negation and comparison operators. Agent context distinguishes drafts and proposals from active rules.

**Pages.** Wiki pages retain source references, history and backlinks. Revision checks protect manual edits. Updates target affected records and skip links that already point to the right page.

**Atlas.** Inspect a directed relationship and the passage supporting that same claim, then open the linked page. Product spaces avoid automatic call edges. An optional publication mode references source code instead of embedding it in new pages.

### Search and agent memory

**Prompt context.** A Rust adapter for Codex queries the local server on prompt submission. Project aliases help select the right space. Retrieving cited facts does not require a running embedding model.

**Ranking.** Reciprocal rank fusion combines FTS5 results with supported statements. Ranking accounts for term coverage, provenance and duplicates. Optional proximity matching handles Russian word pairs. Retrieval probes report how far down the results the expected evidence appears.

### Large libraries: GPU, database and interface

**Windows and CUDA.** ONNX Runtime and llama.cpp support, length-grouped encoding with original order restored, a local Giga encoder and exact vector retrieval with cuBLAS and CUB. Model fingerprints and vector dimensions help detect incompatible indexes.

**SQLite.** Indexes for names, aliases, sources and backlinks replace repeated library scans. Grouped transactions reuse prepared statements. Independent WAL snapshots let readers access committed data during import.

**Interface.** Spaces page beyond the initial window. Docs shows recent pages while the inventory loads. Graph reports loading stages, displays small groups and loads extra layers on demand.

[Why each change was made](CHANGELOG.md) · [201 development commits](docs/fork-commits.md) · [Upstream releases](CHANGELOG.upstream.md)

## Quick start

**1. Build from source.** Install Git and Rust with Cargo. See the [Windows build notes](CUDA-WINDOWS.md) for GPU requirements. Build the CLI and server separately to keep verification hashes consistent.

```sh
git clone https://github.com/timoncool/wenlan.git
cd wenlan
cargo build --locked --release -p wenlan --bin wenlan
cargo build --locked --release -p wenlan-server --bin wenlan-server
```

**2. Define your sources.** Create a workspace outside the checkout and save a [project.json profile](docs/project-batch.md) there. Include old project names and archive locations if you need earlier decisions.

**3. Check the plan locally.** In PowerShell, set the workspace path and run:

```powershell
$workspace = 'D:\Knowledge\MyProject'
$cli = '.\target\release\wenlan.exe'
& $cli repo batch --workspace $workspace audit
& $cli repo batch --workspace $workspace prepare
& $cli repo batch --workspace $workspace verify
& $cli repo batch --workspace $workspace status
```

These commands do not send content to a model or publish pages. Check missing sources and held items before processing. [Responses and Batch](docs/project-batch.md#regular-responses-live-import) send selected text to an external provider and incur charges, including retries. Choose one route per input. Keep credentials, archives and responses outside Git.

## For AI agents

MCP lets an agent request information. The optional [Codex hook](docs/project-batch.md#automatic-prompt-context) supplies context when a prompt arrives. Installing MCP alone does not enable it. [Test the retrieval path](docs/project-batch.md#check-the-real-retrieval-path) with a question whose answer you can verify against the original source.

## Project status

Build this fork from source. Upstream binaries do not include these features. Publication settings apply to new pages; existing pages keep their contents until explicitly updated.

## Screenshots

Wenlan's example library: a space and its sources.

![Space](docs/assets/screenshots/v019-space.png)
![Sources](docs/assets/screenshots/v019-sources.png)

## How it works

Wenlan records where each passage came from, groups exact repeats and prepares requests. It checks returned claims against the source before writing pages and relationships. If publication stops, [replay saved results locally](docs/project-batch.md#replaying-a-local-projection-after-an-interrupted-publication) before requesting new answers.

## Authors

- **Nerual Dreming** — [Telegram](https://t.me/nerual_dreming) | [neuro-cartel.com](https://neuro-cartel.com) | [ArtGeneration.me](https://artgeneration.me)
- **[wenlan-app](https://github.com/wenlan-app/wenlan)** — original Wenlan and its contributors

## Acknowledgements

This fork builds on Wenlan 0.23.4. Its local library, Steep, Atlas and MCP server come from [upstream](README.upstream.md).

## Support the Author

I build open-source software and do AI research. Most of what I create is free and available to everyone. Your donations help me keep creating without worrying about where the next meal comes from =)

<!-- donate:start -->
<p>
<a href="https://app.lava.top/products/b2b5622d-76aa-4f3f-a551-863974877dc5/46fa7e6f-7a34-4c7c-b171-fab47d03eae0?currency=USD"><img src=".github/donate/en-lava-button-7bb523e7.svg" alt="From any country, including China. One-time donation · Monthly support. Visa · Mastercard · Apple Pay · PayPal · JCB · Diners Club · Discover · PIX · SEPA · iDEAL / Wero · Bancontact · MB WAY · Mir · SBP" width="450"></a>&nbsp;&nbsp;<a href="https://boosty.to/neuro_art"><img src=".github/donate/en-boosty-button-024a53dd.svg" alt="From Russia, Belarus or CIS. Monthly subscription. Visa / Mastercard from any country (USD, EUR) · Russian cards (Mir) · SBP · SberPay" width="370"></a>
</p>
<p>
<a href="DONATE.md"><b>All the ways to support, with instructions</b></a>
</p>
<!-- donate:end -->

## Star History

<a href="https://github.com/timoncool/wenlan/stargazers">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="docs/stars-dark.svg" />
   <source media="(prefers-color-scheme: light)" srcset="docs/stars-light.svg" />
   <img alt="Star History" src="docs/stars-light.svg" />
 </picture>
</a>

## License

Core, CLI and MCP — [Apache-2.0](LICENSE). Application and frontend — [AGPL-3.0-only](app/LICENSE).
