# Archived Windows utilities

For new imports use the [Wenlan CLI](../../docs/project-batch.md). These are historical tools, not startup scripts. Some modify databases and files or start GPU workers. Use isolated copies only.

* Import and reconciliation: prepare, studios_import, census, expand, independent, ingest. The production Rust importer is in ../../tools/studio-ingest.
* Search, embeddings and performance experiments: top5, kvu5, giga, bench, split.
* Worker and server helpers: Start-*, Switch-*, Wiki-Phase, Review-AfterDigest, command wrappers.
* Extraction, quality checks and evaluation: wiki*, typed*, retest*, issue*, ticket_topics.
* legacy-vault is an earlier, separate set of import experiments.

Some tools require external fixtures, local path configuration or specific versions of dependencies.
