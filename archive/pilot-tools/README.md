# Recovered pilot utilities — historical sources, not startup scripts

Recovered from recorded patches and file transformations after deletion of the local pilot. These are not a byte-verified snapshot. There are multiple versions of individual experiments. No runner is registered. Do not run these against a live archive: some modify files, schemas, server settings, or launch local GPU processes. Historical selection limits in these experiments do not meet a full-coverage requirement.

* Import and reconciliation: prepare, studios_import, census, expand, independent, ingest. The production Rust importer is in ../../tools/studio-ingest.
* Search, embeddings and performance experiments: top5, kvu5, giga, bench, split.
* Worker and server helpers: Start-*, Switch-*, Wiki-Phase, Review-AfterDigest, command wrappers.
* Extraction, quality checks and evaluation: wiki*, typed*, retest*, issue*, ticket_topics.
* legacy-vault is an earlier, separate set of import experiments.

Paths refer to the original Windows layout (kb-audit-1216, F:/AI/Wenlan) and are not portable. No database, conversations, credentials, private fixture packs, binaries or model weights are included. Profile and session identifiers were replaced. Local benchmark inputs need local-spec.txt and local_fixtures.py (cases and tests functions) where indicated. Some scripts depend on intermediate local files or other revisions. Syntax checks do not establish runtime equivalence.
