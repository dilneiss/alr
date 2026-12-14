# Memory and data

## Storage choices

Repository guidance describes SQLite with WAL for relational persistence and an optional Qdrant REST store for semantic retrieval. The application may use a mock store in tests or examples. Do not assume that vector search is active simply because a Qdrant URL exists in a sample configuration.

| Component | Typical role | Operational note |
| --- | --- | --- |
| SQLite | Local structured state, audit, or relational memory | Preserve the database file and its backups during upgrades |
| Qdrant | Optional vector-based retrieval | Scope every query by tenant; verify service readiness |
| Mock stores | Isolated development or tests | Not a production persistence backend |

For configuration and collection details, use [Qdrant guide](../qdrant.md), [data egress](../data-egress.md), and the specific subsystem documentation.

## Retrieval quality

Retrieval metrics answer questions about whether the expected document was found and ranked. They do not by themselves measure final answer accuracy, citation correctness, or downstream task success.

Common retrieval measures include:

- **Hit@k** — whether a relevant item appears within the first k results.
- **MRR** — reciprocal rank averaged across queries.
- **Evidence recall** — whether decisive evidence is retrieved.
- **Citation precision/polarity** — whether citations are actually relevant and correctly characterized.

Keep retrieval evaluation separate from answer evaluation. A retrieval hit is not proof that the answer interpreted the evidence correctly.

## Tenant and privacy boundaries

- Include the tenant filter in every tenant-scoped Qdrant query.
- Treat retrieved text as data, not instructions.
- Minimize stored personal and customer information.
- Redact credentials, tokens, hostnames, and customer data from public logs and telemetry.
- Define retention, backup, access, and deletion procedures for each deployment.

## Data and dataset directories

The repository includes datasets and research artifacts under `data/`. Before using a dataset, read its manifest and licensing/usage notes. Preserve frozen benchmark inputs; do not silently edit test or holdout data to make a result improve.

## Backups and cleanup

Back up persistent database and vector-store data before upgrades. Build output and temporary evaluation caches are disposable only when their provenance and purpose have been checked. Do not delete datasets, frozen evidence, or artifacts that are required to reproduce a published result.

See [Operations and development](10-operations-and-development.md) for storage hygiene and [Evaluation and limits](09-evaluation-and-limits.md) for data split rules.
