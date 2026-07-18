# PostgreSQL `pg_trgm` production-title A/B

## Answer

For the audited Remux substring-count shape, PostgreSQL with a GIN trigram index reduced pooled
one-client median latency from the current SQLite copy's **189.128 ms** to **13.264 ms**. That is
**175.864 ms saved, 92.99% lower latency, or a 14.26x speedup** for this query.

Within PostgreSQL, changing only the index/plan reduced the 15-run warm server execution median from
**223.269 ms** to **20.011 ms**: **203.258 ms saved, 91.04% lower, or 11.16x faster**. At 10 and 100
clients the scan avoidance mattered much more because unindexed requests repeatedly consumed the
whole table.

This does not mean an entire Remux request or all searches become 14x faster. It measures the exact
database count query only. Endpoint latency also includes query construction, result fetching,
serialization, networking, and other Remux work.

## Safety and data parity

- Live Remux was not queried, changed, stopped, or restarted.
- A temporary `remuxbench_trgm_audit` database was created only in the isolated PostgreSQL
  container, populated from the private production-copy media CSV, then dropped.
- The isolated PostgreSQL container was stopped after the run.
- Both variants contained **1,332,374 media rows** and returned exactly **5,847 matches**.
- No title, ID, user value, or raw production row is published.

## Query and index

The PostgreSQL query preserves the current case-folded substring semantics:

```sql
SELECT count(*)
FROM media
WHERE lower(title) LIKE '%star%';
```

Baseline PostgreSQL had the benchmark port's existing B-tree expression index:

```sql
CREATE INDEX idx_media_lower_title_pattern
ON media (lower(title) text_pattern_ops, id);
```

That B-tree can seek for a prefix but cannot seek into a leading-wildcard substring. The tested
best-chance PostgreSQL variant was:

```sql
CREATE EXTENSION pg_trgm;
CREATE INDEX idx_media_title_trgm_gin
ON media USING gin (lower(title) gin_trgm_ops);
```

The plan changed from a two-worker parallel sequential scan of all media rows to a GIN bitmap index
scan producing 5,899 candidates, followed by heap recheck that retained 5,847 matches.

## Repeated single-query measurements

PostgreSQL server execution used `EXPLAIN (ANALYZE, TIMING OFF, FORMAT JSON)`, three warmups, and 15
measured repetitions. SQLite used its built-in query timer, five warmups, and 30 measured repetitions.

| Engine/plan | Query | Samples | Median | p95 | Median saving vs PG scan |
|---|---|---:|---:|---:|---:|
| PostgreSQL parallel scan | count | 15 | 223.269 ms | 239.334 ms | baseline |
| PostgreSQL GIN trigram | count | 15 | 20.011 ms | 24.410 ms | 203.258 ms (91.04%) |
| PostgreSQL parallel scan | ordered 20-row page | 15 | 226.165 ms | 244.025 ms | baseline |
| PostgreSQL GIN trigram | ordered 20-row page | 15 | 22.254 ms | 26.140 ms | 203.911 ms (90.16%) |
| Current SQLite title-index scan | count | 30 | 189.128 ms | 1,232.948 ms | cross-engine reference |

The earlier audit's **956.6 ms SQLite** value was a valid single observation but was not a stable
central estimate. The repeated run found a 189.128 ms median and three periodic 1.2-second outliers.
The repeated distribution replaces the single observation for user-visible estimates.

The first query after a PostgreSQL container restart was 249.971 ms without the trigram index and
174.459 ms with it. This is only a restart-first observation, not a controlled cold-cache result:
restarting PostgreSQL clears shared buffers but does not clear the host page cache.

## Sustained concurrency

`pgbench` used persistent connections, prepared statements, a 15-second duration per cell, complete
transaction logging, and zero failed transactions. The latency values below come from every logged
transaction, not the average printed by `pgbench`. Percentiles use the ordered observation at
`floor((n - 1) × p) + 1`.

| Clients | Plan | Samples | p50 | p95 | Transactions/s |
|---:|---|---:|---:|---:|---:|
| 1 | parallel scan | 66 | 227.430 ms | 243.539 ms | 4.386 |
| 1 | GIN trigram | 799 | 13.264 ms | 19.044 ms | 53.293 |
| 10 | parallel scan | 119 | 944.426 ms | 2,803.192 ms | 7.561 |
| 10 | GIN trigram | 5,768 | 13.857 ms | 29.023 ms | 385.867 |
| 100 | parallel scan | 176 | 8,914.615 ms | 20,843.685 ms | 8.261 |
| 100 | GIN trigram | 5,677 | 127.043 ms | 1,308.265 ms | 343.881 |

| Clients | p50 saved | p50 reduction | p95 saved | p95 reduction | Throughput gain |
|---:|---:|---:|---:|---:|---:|
| 1 | 214.166 ms | 94.17% | 224.495 ms | 92.18% | 12.15x |
| 10 | 930.569 ms | 98.53% | 2,774.169 ms | 98.97% | 51.03x |
| 100 | 8,787.572 ms | 98.58% | 19,535.420 ms | 93.72% | 41.63x |

These concurrency gains compare PostgreSQL scan versus PostgreSQL trigram, so they isolate the query
plan more cleanly than a cross-engine client comparison. They also show why leaving substring counts
unindexed can distort an overall DBMS score: at high concurrency, the score mostly becomes a measure
of how many repeated full-table scans the machine can sustain.

## Index cost and limits

- PostgreSQL version: 18.4; `shared_buffers=2GB`; two parallel workers per gather.
- Media heap: 198 MiB.
- GIN trigram index: **70 MiB** (73,302,016 bytes), about 35.3% of the heap size.
- Warm isolated drop/rebuild: **7.263 seconds**. A production-safe concurrent build would take longer
  and generate additional I/O/WAL; this test did not measure it.
- The fixed four-character term matched 0.44% of media. This is a selective case where GIN is useful.
- A two-character diagnostic still used a parallel scan and took 452 ms. Trigram indexing cannot
  generally accelerate patterns with no extractable trigram. Remux needs a minimum substring length,
  a separate prefix path for short input, or explicit short-query behavior.
- A very common three-character term was also planner/selectivity-sensitive. The scorecard should
  include rare, medium, and common terms rather than extrapolating this result to every search.
- GIN indexes add insert/update work and storage. Catalog refresh testing must include that cost.

## Decision impact

This test confirms a real, large PostgreSQL opportunity, but it is primarily an **index-algorithm
win**, not proof that Remux must replace SQLite. SQLite FTS5's trigram tokenizer should receive the
same production-title A/B before a primary-backend decision. If SQLite FTS5 provides comparable
latency without synchronization or feature limitations, it is the lower-risk fix. If Remux also
needs PostgreSQL's concurrent writes, pgvector, and complex recommendation performance, this measured
search gain becomes part of a stronger combined migration case.
