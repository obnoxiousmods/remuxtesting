# Remux backend-specific performance audit

## Scope and safety

This is a read-only audit of Remux revision `0242e386cac34e01fce51be481f66d8b5ff65fa4`
on 2026-07-18. No Remux source, live database, service, or deployed artifact was changed. All
measurements used either the isolated `remuxtesting` databases or the ignored private snapshot at
`.runtime/realworld/remux-production-snapshot.sqlite`. Only aggregate counts and timings are
published here.

The audit reviewed 22 SQLite migrations, 11 database modules, every Rust file that constructs SQL,
the catalog import and purge tasks, recommendation code, telemetry, and the production-copy replay.
The current implementation is not backend-neutral: 34 Rust files refer to `SqlitePool` or
`sqlx::Sqlite`, and the Rust source contains 174 occurrences of SQLite-specific primitives such as
PRAGMAs, JSON1/date functions, `INSERT OR REPLACE`, `RANDOM()`, `sqlite_master`, and blob literals.

The principal source paths were:

| Remux source | Audited behavior |
|---|---|
| `crates/remux-server/src/db/mod.rs` and `lib.rs` | SQLite connection options, five-connection default, WAL policy, and recorded pool A/B observations |
| `crates/remux-server/src/db/media.rs` | dynamic filters, hierarchy, search, tags/relations, recommendation batches, upserts, and planner-specific choices |
| `crates/remux-server/src/api/instantmix.rs` | feature-distance ranking and random candidate ordering |
| `crates/remux-server/src/tasks/catalog_import_shared.rs` | bind-limited chunks, serialized writes, and WAL checkpoints |
| `crates/remux-server/src/tasks/purge_media.rs` and `purge_iptv.rs` | SQLite-specific survivor-copy/truncate/rebuild algorithms |
| `crates/remux-server/src/db/user_media_state.rs`, `watch_history.rs`, and `telemetry.rs` | playback upserts, append history, time-series storage, rollups, and retention |
| `crates/remux-server/migrations/` | complete schema/index ledger and SQLite dialect dependencies |

## Verdict

**Keep SQLite as the Remux primary database today.** The existing production-shaped replay still
favors optimized SQLite overall, especially at one client. A wholesale backend migration is not a
general latency shortcut.

**PostgreSQL has the largest code-specific upside if Remux eventually needs one server backend.**
That conclusion is not based on its current total score. It comes from three concrete Remux query
families that PostgreSQL can execute with a different indexed algorithm: trigram substring search,
vector nearest-neighbor Instant Mix, and complex concurrent CTE/windowed recommendation work.
PostgreSQL also offers the cleanest type mapping for JSON, timestamps, and UUIDs.

**MariaDB remains a strong raw OLTP and bulk-ingest competitor.** It performed well on indexed
production-shaped reads and synthetic load, and MariaDB 11.7+ has a native HNSW vector index. Its
high benchmark score is not proof that all Remux code should move to MariaDB: it does not remove the
need for query rewrites, generated columns, type conversion, and different upsert semantics.

**ArangoDB is not a good primary-backend fit for current Remux code.** The 3.87 million production
relations look graph-like, but present queries are mostly selective one-hop or two-hop joins followed
by aggregation and ranking. They are not path-finding traversals. ArangoDB becomes interesting only
if Remux adopts genuinely multi-hop recommendation or discovery algorithms; that would be a new
algorithm and repository adapter, not a port of the existing SQL.

## Measured code-specific opportunities

The following are diagnostic measurements, not additions to the ten-workload score. Each was run to
identify missing workload families. Single observations are intentionally reported as such and must
not be treated as stable benchmark distributions.

| Remux path | Current query behavior | Measurement | Backend/index with real upside | Confidence and present impact |
|---|---|---:|---|---|
| title substring search and count | `title LIKE '%term%'`; current B-tree cannot seek | repeated production SQLite count: **189.1 ms median**, 5,847 matches; PostgreSQL GIN trigram: **13.3 ms pooled median** | PostgreSQL `pg_trgm` GIN/GiST, or SQLite FTS5 trigram | **Measured high** for PostgreSQL on a selective four-character term; SQLite FTS5 still needs the same A/B |
| same substring count at 1M synthetic rows | full scan on all current ports | SQLite warm **538.5 ms** (cold 5,928.0), PostgreSQL **184.1 ms**, MariaDB **483.2 ms** | native trigram/FTS index, not merely a backend swap | **High**; PostgreSQL's parallel scan already helps, but it is still the wrong asymptotic plan |
| Instant Mix feature ranking | arithmetic squared distance over all eligible rows, then `ORDER BY ... RANDOM()` | production SQLite: **75.9 ms** for 50 results across 17,044 feature rows | PostgreSQL + pgvector HNSW/IVFFlat or MariaDB native VECTOR INDEX | **High** future upside; **moderate today** because only 13,871 of 104,729 tracks have features |
| batched genre recommendation | materialized CTEs, relation joins, aggregation, and `ROW_NUMBER() OVER (PARTITION BY ...)` | production SQLite: **326.8 ms** for 500 candidates from 10 supplied genre IDs | PostgreSQL parallel/hash/window plan; MariaDB must also be tested | **Medium-high**; this exact path is absent from the current scorecard |
| catalog refresh/import | small bind-limited chunks, serialized writer, repeated WAL checkpoints | synthetic 1M load: MariaDB **118,693**, SQLite **83,622**, PostgreSQL **61,916** semantic entities/s | PostgreSQL `COPY` + staging/merge, or MariaDB bulk load/upsert | **High** for maintenance duration; current PostgreSQL adapter did not use `COPY`, so the existing load rank is not its ceiling |
| library purge | copy survivors, disable foreign keys, `BEGIN IMMEDIATE`, drop/rebuild indexes, truncate/reinsert | not yet fairly benchmarked | partition by source/kind and detach/drop on PostgreSQL or MariaDB | **High** potential during purge, but only after a schema redesign; row-by-row MVCC deletion may be worse |
| contended browse/history/ranking reads | local embedded reads queue behind a small pool and writer boundary | at 100 clients PostgreSQL reduced p95 vs SQLite by **80.8%** browse, **86.6%** history, **81.2%** popularity | PostgreSQL or MariaDB server concurrency | **High** for those measured paths at high concurrency; SQLite still won many low-concurrency paths and the overall replay |

The production snapshot has 1,332,374 media rows, 3,873,346 relations, 157,590 tags,
243,387 popularity rows, but only 978 state and 687 history rows. Those cardinalities matter: a
server backend has little current advantage for tiny user-state tables, while relation/ranking and
catalog maintenance are credible stress points.

## Code-path audit

### 1. Search is an indexing decision before it is a backend decision

`Media::get_by_filter` turns `title_contains` into a leading-wildcard `LIKE`. The limited result page
can appear fast after matching rows are found, while the separate count still scans the title index.
The private snapshot reproduced exactly that shape. An initial count observation took 956.6 ms, but
a later controlled 30-run series found a more representative 189.1 ms median with periodic 1.2-second
outliers. The follow-up PostgreSQL `pg_trgm` A/B reduced pooled one-client median count latency to
13.3 ms. See [the complete trigram A/B](POSTGRES_TRGM_AB.md); the repeated distribution supersedes
the single observation for user-visible estimates.

PostgreSQL's official `pg_trgm` operator classes support indexed `LIKE`/`ILIKE` searches. SQLite's
official FTS5 trigram tokenizer can also accelerate substring `LIKE`/`GLOB`. Therefore the fair
decision is:

1. add a semantic substring-search workload with total count;
2. give PostgreSQL `pg_trgm`, and give SQLite FTS5 trigram;
3. test index size, ingestion cost, exact result parity, Unicode/case behavior, and p95 latency;
4. migrate the primary DB only if the broader workload still justifies it.

A Rust-native Tantivy sidecar is another option if richer full-text behavior is wanted, but it adds
index synchronization and recovery work.

### 2. Instant Mix is the clearest specialized-index opportunity

`build_feature_mix` computes a nine-dimensional squared Euclidean distance in SQL for every eligible
feature row, sorts by that expression, then adds random ordering. A normal composite B-tree cannot
turn this into nearest-neighbor lookup. PostgreSQL with pgvector supports HNSW and IVFFlat indexes;
MariaDB 11.7+ provides `VECTOR(N)` and an HNSW-based vector index.

This can become a large win as feature coverage grows, but the current production snapshot has only
17,044 feature rows and the measured scan is 75.9 ms. Adding a new database service solely to save a
fraction of that on some Instant Mix calls is not justified today. First add an exact-recall versus
latency benchmark at current and projected feature counts. Also remove `ORDER BY RANDOM()` from the
large candidate plan using a stable random key or bounded sampling; changing databases does not fix
that full sort.

### 3. Recommendation batches favor a mature relational optimizer

The genre candidate batch uses materialized CTEs, joins over `media_relations`, grouping, and a
partitioned window rank. This is a materially better PostgreSQL candidate than the scorecard's
simple relation-neighbor query. The production-equivalent SQLite query took 326.8 ms. That is enough
to warrant an A/B test, but not enough to declare PostgreSQL the winner without matching plans and
repeated p95 measurements on PostgreSQL and MariaDB.

ArangoDB would gain leverage only if the recommendation changes from bounded joins into multi-hop
graph traversal or path scoring. For the current aggregate-and-rank shape, moving data into edges
does not eliminate ranking, filtering, or user-state joins.

### 4. Imports and purge need native algorithms

Catalog import currently chunks relations and tags around SQLite's bind-variable limits, serializes
writes with a global semaphore, and checkpoints WAL between chunks. PostgreSQL deserves a fair
`COPY`-to-staging plus set-based merge implementation. MariaDB deserves bulk insert or `LOAD DATA`
plus a native upsert implementation. Reusing ordinary batched inserts penalizes both server engines.

The purge task is even more backend-specific. It disables foreign keys, opens `BEGIN IMMEDIATE`,
copies non-library survivors, snapshots indexes from `sqlite_master`, empties tables, reinserts the
survivors, and rebuilds indexes. PostgreSQL/MariaDB should instead be tested with source/kind
partitioning so a catalog generation can be detached or dropped. A literal port using large
`DELETE`s could create more WAL, dead tuples, and cleanup work than SQLite's current strategy.

### 5. Full library filtering benefits from concurrency, not automatic SQL translation

`Media::get_by_filter` is a large dynamic builder covering hierarchy CTEs, relations, tags, user
state, smart filters, popularity, and many sort modes. It contains SQLite-specific planner choices:
`CROSS JOIN` loop-order fences, prefetching IDs for primary-key lookup, correlated `EXISTS` choices,
and derived popularity joins. Source comments record cases where a seemingly cleaner rewrite made a
full endpoint roughly twice as slow. A PostgreSQL or MariaDB port needs backend-native query
templates and plan tests for representative filter combinations; a common lowest-denominator SQL
string would be neither fair nor safe.

The current SQLite pool defaults to five connections. Source A/B notes on a 1.3-million-row library
found that increasing it to 8 or 24 connections made a 39-request `/items` burst slower, and another
13-request burst inflated per-request time through queueing. This is consistent with the replay:
server databases materially win selected 10/100-client list and ranking paths, while SQLite often
wins short one-client reads by avoiding network and server overhead.

### 6. Telemetry, history, and popularity are future scale/sidecar candidates

Telemetry and history are append/time-range data. PostgreSQL partitioning and BRIN indexes are a
natural fit at high volume; TimescaleDB or ClickHouse could fit long-retention analysis. DuckDB is
already the strongest offline analytics/load candidate in the synthetic suite. Popularity refresh
could similarly move to a PostgreSQL materialized/partitioned design or an offline DuckDB rollup.

That is future-facing, not a current migration case: the private snapshot contains only 25 request
telemetry events and 687 watch-history rows. Playback-progress telemetry averaged 0.791 ms in the
small available sample, while two playback-info requests averaged 4.729 seconds. A DB swap cannot
plausibly remove seconds dominated by provider calls, probing, networking, or transcoding.

## Compatibility and implementation cost

| Backend | Current-query fit | Required Remux work | Principal risk | Appropriate role |
|---|---|---|---|---|
| SQLite | exact current implementation | add targeted FTS/vector strategy and keep tuning | single writer and burst queueing | **primary today** |
| PostgreSQL | strongest fit for recursive/CTE/window SQL; best specialized extensions | feature-selected repository layer, all migrations and SQL variants, canonical UUID/JSONB/timestamptz migration | a naive port loses SQLite-specific tuning and can be slower on small reads | **best server-primary candidate** |
| MariaDB | strong indexed OLTP/bulk fit; native vectors | separate dialect, generated columns, binary UUID conversion, upsert and null-order rewrites | translating complex dynamic SQL and preserving exact semantics | **credible server-primary challenger** |
| ArangoDB | good only for real graph traversals/doc search | complete AQL repository and transaction redesign | current joins/ranks do not become cheap merely by storing edges | **experimental graph sidecar** |
| MongoDB | document/JSON fit, weaker normalized relation fit | complete repository, aggregation, transaction, and consistency redesign | denormalization/update fanout or many cross-collection operations | **not favored as primary** |
| DuckDB | excellent scans, load, compression, aggregation | refresh/CDC pipeline and staleness contract | not an OLTP multi-writer primary | **offline analytics sidecar** |

Important semantic traps include `INSERT OR REPLACE`'s delete/reinsert behavior, SQLite date and JSON1
expressions, `COLLATE NOCASE`, `RANDOM()`, `NULLS LAST`, `LIMIT -1`, `WITHOUT ROWID`, binary/text ID
representations, placeholder syntax, and transaction/foreign-key PRAGMAs. SQLx's concrete backend
types also make a runtime `AnyPool` conversion unattractive: it would weaken type checking without
solving dialect or planner differences. Feature-selected builds or explicit repositories with
backend-owned SQL are safer designs.

## Required additions before rescoring a backend decision

The present score remains valid for the ten workloads it measures, but it omits the code paths most
likely to change the migration decision. Add these as a separate Remux-path scorecard before changing
the primary recommendation:

| New workload | Correct fairness contract |
|---|---|
| `substring_search_with_count` | exact parity; PostgreSQL `pg_trgm`; SQLite FTS5 trigram; native best-chance MariaDB implementation |
| `instant_mix_vector_topk` | exact and approximate variants; recall@50, build/load cost, index bytes, filtered-query behavior |
| `recommendation_batch_rank` | actual supplied genre IDs and production cardinalities; repeated p50/p95/p99 and plan capture |
| `catalog_bulk_refresh` | PostgreSQL `COPY` staging/merge; MariaDB native bulk load; SQLite transactional optimized path |
| `purge_catalog_generation` | current SQLite survivor rebuild versus server partition detach/drop; include recovery and disk growth |
| `mixed_playback_read_write` | simultaneous browse/search, progress upserts, and history append with transactional parity |
| `telemetry_rollup_retention` | ingest, time-window aggregation, retention delete/drop, storage, and recovery |
| `get_by_filter_templates` | captured common and worst-case production filter/sort shapes, not one simplified browse query |

Do not fold these into the old total until every backend has its native best-chance implementation,
matching result semantics, identical logical data, warm/cold policy, repeated trials, and resource
limits. Report specialized index build time and storage separately from steady-state latency.

## Decision

1. **Near term:** retain SQLite; implement and A/B test SQLite FTS5 trigram before considering a
   primary migration for search. Optimize random candidate selection independently.
2. **Targeted experiment:** implement PostgreSQL and MariaDB ports of substring count, Instant Mix,
   recommendation batch, native catalog refresh, and mixed playback traffic in this repository.
3. **Migration trigger:** prefer PostgreSQL only if those native ports show material end-to-end gains
   under realistic concurrent traffic and the operational need justifies the larger compatibility
   surface. Keep MariaDB in that A/B because its current OLTP/bulk evidence is competitive.
4. **Do not select ArangoDB as the primary** unless Remux's product algorithm actually becomes
   multi-hop graph traversal and an AQL prototype proves a gain on the production relation shape.

The best likely architecture is not automatically one database. For the current single-host workload,
SQLite plus a proper substring index is the lowest-risk performance move. At higher concurrency or
feature coverage, PostgreSQL as primary (with `pg_trgm` and pgvector) has the broadest code-specific
headroom; DuckDB or a dedicated analytical store remains better isolated from request-path OLTP.

## Primary technical references

- [PostgreSQL `pg_trgm`](https://www.postgresql.org/docs/current/pgtrgm.html)
- [pgvector](https://github.com/pgvector/pgvector)
- [MariaDB vector overview](https://mariadb.com/docs/server/reference/sql-structure/vectors/vector-overview)
- [SQLite FTS5 trigram tokenizer](https://www.sqlite.org/fts5.html)
- [PostgreSQL BRIN indexes](https://www.postgresql.org/docs/current/brin.html)
- [PostgreSQL table partitioning](https://www.postgresql.org/docs/current/ddl-partitioning.html)
- [PostgreSQL `COPY`](https://www.postgresql.org/docs/current/sql-copy.html)
- [ArangoDB Community Edition graph features](https://docs.arangodb.com/3.12/about-arangodb/features/community-edition/)
