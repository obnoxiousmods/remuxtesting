# Remux DBMS porting audit

## Scope

The source inventory was taken read-only from the Remux DB layer, SQLx migrations, and task
queries. No benchmark work was performed in that source tree. This benchmark is not a drop-in server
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

### MongoDB

- Media and tags are documents; relations, playback state, history, and popularity remain separate
  collections so their update and retention behavior stays explicit.
- UUIDs use BSON UUID binary subtype rather than strings.
- Compound indexes use equality fields before the common sort fields, with deterministic ID
  tiebreakers in the same direction as every other port.
- State upsert plus history append uses a multi-document transaction. The lab therefore runs a
  single-node replica set instead of weakening write semantics on a standalone MongoDB process.

### SQLite

- The baseline retains WAL, `WITHOUT ROWID` composite-key tables, expression/partial indexes, and
  covering composites close to the source migrations.
- It deliberately preserves the single-writer boundary that should appear under 100-client writes.

### DuckDB

- The schema and reads are semantically equivalent. The adapter clones 128 connections from one
  shared embedded database handle, preventing an artificial global mutex bottleneck while keeping
  DuckDB's actual in-process concurrency semantics.
- The popularity query ranks the first 100 IDs before joining media. This equivalent native form
  avoids 100 simultaneous million-row hash joins under the common 2-GiB memory envelope.
- DuckDB remains an analytical/offline candidate rather than a server-style OLTP deployment.
- A dual-store proposal would need refresh/CDC correctness and staleness benchmarks beyond this
  suite.

## Correctness gates

Every load checks the exact media count and records all related cardinalities. Sampled reads compare
returned row counts across engines at multiple deterministic seeds. Every operation and task failure
is counted rather than disappearing from latency statistics. A valid decision requires zero errors,
all repeated cells, matching row counts, and inspection of captured plans.

The private production-copy replay adds a stronger compatibility gate. It exposed stale state rows
that are legal in Remux, so the PostgreSQL port no longer invents foreign keys on state or popularity.
It also replaced synthetic zero-row `similar` relations with the real `actor` role and uses the latest
monthly popularity key. Exported production rows and DB copies remain under ignored `.runtime/`;
only aggregate timings/cardinalities are published.
