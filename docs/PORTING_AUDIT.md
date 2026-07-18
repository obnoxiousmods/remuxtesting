# Remux DBMS porting audit

## Scope

The source inventory was taken from the live working tree at
`/home/s/remux-server-wip/crates/remux-server/src/db`, its SQLx migrations, and task queries.
That tree was read-only and had unrelated modifications. This benchmark is not a drop-in server
backend: it is an executable port of the critical data model and query behavior needed to make an
evidence-based backend choice before refactoring Remux's concrete `SqlitePool` types.

Covered entities are `media`, tags, directed media relations, users, per-user media state,
append-only watch history, and popularity aggregates. Covered semantics include case-insensitive
title/tag behavior, nullable release dates with a stable sentinel, deterministic ordering, bounded
pagination, idempotent state upsert, and history append.

Not yet covered by the benchmark schema: addons, devices, API keys, images, OpenDAL scan state,
task scheduling, IPTV EPG tables, filter-rule JSON compilation, audio features, related artists,
and the full migration ledger. Those matter to implementation effort and compatibility, but they
are not the dominant hot query paths represented by this performance matrix.

## Engine mappings

### PostgreSQL

- Remux text UUIDs become native `uuid`; JSON configuration/payload becomes `jsonb`.
- SQLite `INSERT OR REPLACE` is expressed as `ON CONFLICT DO UPDATE`, avoiding delete/reinsert
  semantics.
- SQLite date functions become typed `timestamptz` expressions.
- Case-folded prefix search uses a `lower(title) text_pattern_ops` expression index.
- Covering `INCLUDE`, partial indexes, and BRIN are used only where the workload supports them.

### MariaDB

- UUIDs use `BINARY(16)`, not 36-byte strings.
- `title_folded` and `available_at` are stored generated columns so B-tree indexes can support the
  exact query expression.
- JSON remains validated JSON; array/tag membership stays normalized because MariaDB's JSON index
  semantics do not replace the simple selective join cleanly.
- Upsert uses `ON DUPLICATE KEY UPDATE`.

### ArangoDB

- Media are documents; relations are a true edge collection.
- Tags are embedded arrays with a persistent array index, eliminating the relational tag join.
- Playback state and history remain separate collections to preserve update versus append behavior.
- `_from`/`_to` automatic edge indexes are supplemented by vertex-centric role/weight indexes.
- Multi-collection writes use one AQL request. Production code should use an explicit stream
  transaction if strict cross-collection atomicity is required and test its conflict behavior.

### SQLite

- The baseline retains WAL, `WITHOUT ROWID` composite-key tables, expression/partial indexes, and
  covering composites close to the source migrations.
- It deliberately preserves the single-writer boundary that should appear under 100-client writes.

### DuckDB

- The schema and reads are semantically equivalent, but the adapter serializes one embedded
  connection. This is intentional: DuckDB is evaluated as an analytical/offline candidate, not
  disguised as a concurrent OLTP server.
- A dual-store proposal would need refresh/CDC correctness and staleness benchmarks beyond this
  suite.

## Correctness gates

Every load checks the exact media count and records all related cardinalities. Every operation
returns an error into the raw result rather than disappearing from latency statistics. A valid
decision requires zero errors and inspection of captured query plans. Result-value equivalence can
be extended once a production fixture snapshot is sanitized and its expected Jellyfin API outcomes
are available.
