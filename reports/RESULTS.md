# Remux DBMS benchmark report

Benchmark sessions began on 2026-07-18T09:42:00.389733374+00:00 using result schema v1. The measured winner is **mariadb (77.7/100)** for this host, dataset, configuration, and workload mix. This is not a universal DBMS ranking.

## Experimental boundary

Measured record scales: `[10, 1000, 10000, 1000000]`. Measured client concurrency: `[1, 10, 100]`. Every measured cell runs at least 100 total operations and at least 10 operations per client after 3 warmups. The 1,000,000,000-row values below are log-linear projections, not executed tests. The raw JSON retains engine versions, p50/p95/p99/max latency, throughput, errors, counts, storage, query plans, and the host fingerprint.

- ArangoDB 3.12.7 ran as an isolated single server with default engine settings; authentication and server statistics were disabled for the local benchmark endpoint.
- DuckDB 1.5.4 used one serialized native embedded connection; SQLite 3.46.0 used WAL, synchronous=NORMAL, a 256 MiB page cache, and an 8 GiB mmap ceiling.
- MariaDB 12.3.2 used a 128 MiB InnoDB buffer pool, max_connections=151, and innodb_flush_log_at_trx_commit=1.
- Measurements share the host with live services; inspect host and engine configuration before generalizing.
- PostgreSQL 18.4 used shared_buffers=2 GiB, effective_cache_size=16 GiB, and max_connections=100.
- The 1,000,000,000-record case is projected from measured scales and is never labeled measured.

## Ten-category scorecard

All categories are equally weighted at 10 points. Latency categories use the geometric mean of measured p95 latency; throughput uses the maximum-concurrency cells; ingest and storage use all measured scales. Storage is live allocated engine pages after checkpointing, excluding reusable free pages. A best-in-category result receives 10, and other scores are proportional to the best observed value.

| Category | arangodb | duckdb | mariadb | postgres | sqlite |
|---|---:|---:|---:|---:|---:|
| Point reads | 10.00 (0.727 ms) | 1.19 (6.108 ms) | 9.51 (0.764 ms) | 8.17 (0.890 ms) | 7.00 (1.038 ms) |
| Browse and filtering | 1.87 (4.712 ms) | 0.32 (27.492 ms) | 10.00 (0.881 ms) | 5.20 (1.695 ms) | 1.98 (4.451 ms) |
| Prefix search | 7.30 (1.317 ms) | 0.38 (25.461 ms) | 10.00 (0.961 ms) | 2.58 (3.723 ms) | 4.24 (2.266 ms) |
| Relations and hierarchy | 4.96 (1.830 ms) | 0.59 (15.406 ms) | 8.27 (1.098 ms) | 10.00 (0.907 ms) | 3.07 (2.958 ms) |
| Per-user state and history | 3.89 (2.434 ms) | 0.11 (88.945 ms) | 7.94 (1.191 ms) | 10.00 (0.946 ms) | 3.50 (2.704 ms) |
| Popularity ranking | 2.46 (4.366 ms) | 0.21 (50.686 ms) | 8.28 (1.295 ms) | 10.00 (1.072 ms) | 4.10 (2.613 ms) |
| Transactional writes | 10.00 (1.642 ms) | 0.11 (143.307 ms) | 4.95 (3.316 ms) | 5.30 (3.097 ms) | 0.70 (23.383 ms) |
| 100-user throughput | 6.00 (20142 ops/s) | 0.10 (345 ops/s) | 9.90 (33264 ops/s) | 10.00 (33593 ops/s) | 1.38 (4627 ops/s) |
| Bulk ingest | 1.01 (827 ops/s) | 10.00 (8195 ops/s) | 3.06 (2509 ops/s) | 1.85 (1517 ops/s) | 1.83 (1501 ops/s) |
| Storage efficiency | 4.02 (20311 B/record) | 10.00 (8162 B/record) | 5.74 (14219 B/record) | 2.76 (29549 B/record) | 5.47 (14934 B/record) |
| **Total / 100** | **51.49** | **23.01** | **77.65** | **65.86** | **33.27** |

Ranking:

1. **mariadb** — 77.65/100
2. **postgres** — 65.86/100
3. **arangodb** — 51.49/100
4. **sqlite** — 33.27/100
5. **duckdb** — 23.01/100

## Measured load and footprint

| Engine | Records | Load seconds | Records/s | Storage | Media/tags/relations/state/history/popularity |
|---|---:|---:|---:|---:|---|
| arangodb | 10 | 0.076 | 132 | 962.28 KiB | 10/2/9/1000/1000/10 |
| arangodb | 1000 | 4.687 | 213 | 160.57 MiB | 1000/200/950/100000/100000/1000 |
| arangodb | 10000 | 5.382 | 1858 | 75.28 MiB | 10000/2000/9500/100000/100000/10000 |
| arangodb | 1000000 | 111.621 | 8959 | 1.21 GiB | 1000000/200000/950000/100000/100000/1000000 |
| postgres | 10 | 0.039 | 254 | 9.64 MiB | 10/2/9/1000/1000/10 |
| postgres | 1000 | 2.956 | 338 | 74.08 MiB | 1000/200/950/100000/100000/1000 |
| postgres | 10000 | 3.218 | 3108 | 80.25 MiB | 10000/2000/9500/100000/100000/10000 |
| postgres | 1000000 | 50.488 | 19807 | 1.07 GiB | 1000000/200000/950000/100000/100000/1000000 |
| mariadb | 10 | 0.045 | 223 | 912.00 KiB | 10/2/9/1000/1000/10 |
| mariadb | 1000 | 1.339 | 747 | 58.39 MiB | 1000/200/950/100000/100000/1000 |
| mariadb | 10000 | 1.666 | 6002 | 73.72 MiB | 10000/2000/9500/100000/100000/10000 |
| mariadb | 1000000 | 25.253 | 39599 | 882.02 MiB | 1000000/200000/950000/100000/100000/1000000 |
| sqlite | 10 | 0.073 | 136 | 768.00 KiB | 10/2/9/1000/1000/10 |
| sqlite | 1000 | 2.333 | 429 | 64.33 MiB | 1000/200/950/100000/100000/1000 |
| sqlite | 10000 | 4.974 | 2011 | 73.83 MiB | 10000/2000/9500/100000/100000/10000 |
| sqlite | 1000000 | 23.095 | 43299 | 1.13 GiB | 1000000/200000/950000/100000/100000/1000000 |
| duckdb | 10 | 0.025 | 400 | 5.75 MiB | 10/2/9/1000/1000/10 |
| duckdb | 1000 | 0.243 | 4123 | 15.00 MiB | 1000/200/950/100000/100000/1000 |
| duckdb | 10000 | 0.442 | 22625 | 17.25 MiB | 10000/2000/9500/100000/100000/10000 |
| duckdb | 1000000 | 8.281 | 120757 | 246.75 MiB | 1000000/200000/950000/100000/100000/1000000 |

## Billion-record projection

These figures extrapolate measured p95 curves in log-log space. R² describes fit to the available points, not confidence at one billion rows. Cache transitions, planner changes, index depth, compaction, vacuum, checkpointing, and distribution can invalidate the curve. No projected value contributes to the winner.

| Engine | Workload | Users | Projected p95 | R² |
|---|---|---:|---:|---:|
| arangodb | point_lookup | 1 | 0.275 ms | 0.359 |
| arangodb | point_lookup | 10 | 1.084 ms | 0.173 |
| arangodb | point_lookup | 100 | 4.248 ms | 0.364 |
| arangodb | library_browse | 1 | 0.007 ms | 0.607 |
| arangodb | library_browse | 10 | 0.035 ms | 0.521 |
| arangodb | library_browse | 100 | 0.930 ms | 0.464 |
| arangodb | prefix_search | 1 | 0.577 ms | 0.337 |
| arangodb | prefix_search | 10 | 1.371 ms | 0.729 |
| arangodb | prefix_search | 100 | 10.721 ms | 0.928 |
| arangodb | tag_filter | 1 | 60.086 ms | 0.775 |
| arangodb | tag_filter | 10 | 108.927 ms | 0.903 |
| arangodb | tag_filter | 100 | 427.486 ms | 0.768 |
| arangodb | relation_neighbors | 1 | 0.838 ms | 0.153 |
| arangodb | relation_neighbors | 10 | 1.380 ms | 0.219 |
| arangodb | relation_neighbors | 100 | 7.770 ms | 0.557 |
| arangodb | hierarchy_children | 1 | 1.160 ms | 0.530 |
| arangodb | hierarchy_children | 10 | 2.563 ms | 0.863 |
| arangodb | hierarchy_children | 100 | 11.985 ms | 0.611 |
| arangodb | continue_watching | 1 | 2.047 ms | 0.474 |
| arangodb | continue_watching | 10 | 4.235 ms | 0.535 |
| arangodb | continue_watching | 100 | 26.757 ms | 0.707 |
| arangodb | watch_history | 1 | 2.645 ms | 0.573 |
| arangodb | watch_history | 10 | 3.569 ms | 0.238 |
| arangodb | watch_history | 100 | 18.627 ms | 0.561 |
| arangodb | popularity_top | 1 | 8.125 ms | 0.579 |
| arangodb | popularity_top | 10 | 11.534 ms | 0.441 |
| arangodb | popularity_top | 100 | 73.789 ms | 0.545 |
| arangodb | state_write | 1 | 1.008 ms | 0.764 |
| arangodb | state_write | 10 | 1.050 ms | 0.113 |
| arangodb | state_write | 100 | 6.726 ms | 0.495 |
| duckdb | point_lookup | 1 | 1.396 ms | 0.897 |
| duckdb | point_lookup | 10 | 5.837 ms | 0.111 |
| duckdb | point_lookup | 100 | 64.641 ms | 0.676 |
| duckdb | library_browse | 1 | 15.807 ms | 0.892 |
| duckdb | library_browse | 10 | 164.186 ms | 0.985 |
| duckdb | library_browse | 100 | 1767.002 ms | 0.955 |
| duckdb | prefix_search | 1 | 17.061 ms | 0.970 |
| duckdb | prefix_search | 10 | 181.139 ms | 0.977 |
| duckdb | prefix_search | 100 | 1439.309 ms | 0.928 |
| duckdb | tag_filter | 1 | 71.466 ms | 0.845 |
| duckdb | tag_filter | 10 | 867.831 ms | 0.975 |
| duckdb | tag_filter | 100 | 7149.981 ms | 0.927 |
| duckdb | relation_neighbors | 1 | 46.671 ms | 0.944 |
| duckdb | relation_neighbors | 10 | 392.263 ms | 0.935 |
| duckdb | relation_neighbors | 100 | 3348.566 ms | 0.897 |
| duckdb | hierarchy_children | 1 | 2.515 ms | 0.680 |
| duckdb | hierarchy_children | 10 | 25.637 ms | 0.903 |
| duckdb | hierarchy_children | 100 | 220.884 ms | 0.836 |
| duckdb | continue_watching | 1 | 86.437 ms | 0.635 |
| duckdb | continue_watching | 10 | 722.366 ms | 0.623 |
| duckdb | continue_watching | 100 | 11980.662 ms | 0.710 |
| duckdb | watch_history | 1 | 55.352 ms | 0.533 |
| duckdb | watch_history | 10 | 643.938 ms | 0.562 |
| duckdb | watch_history | 100 | 13202.279 ms | 0.747 |
| duckdb | popularity_top | 1 | 583.220 ms | 0.861 |
| duckdb | popularity_top | 10 | 3662.010 ms | 0.827 |
| duckdb | popularity_top | 100 | 56444.155 ms | 0.874 |
| duckdb | state_write | 1 | 27.256 ms | 0.330 |
| duckdb | state_write | 10 | 149.718 ms | 0.005 |
| duckdb | state_write | 100 | 1765.937 ms | 0.054 |
| mariadb | point_lookup | 1 | 0.785 ms | 0.626 |
| mariadb | point_lookup | 10 | 0.047 ms | 0.575 |
| mariadb | point_lookup | 100 | 1.534 ms | 0.680 |
| mariadb | library_browse | 1 | 0.621 ms | 0.663 |
| mariadb | library_browse | 10 | 1.175 ms | 0.230 |
| mariadb | library_browse | 100 | 4.392 ms | 0.336 |
| mariadb | prefix_search | 1 | 1.830 ms | 0.833 |
| mariadb | prefix_search | 10 | 2.982 ms | 0.880 |
| mariadb | prefix_search | 100 | 5.224 ms | 0.477 |
| mariadb | tag_filter | 1 | 0.650 ms | 0.838 |
| mariadb | tag_filter | 10 | 0.884 ms | 0.243 |
| mariadb | tag_filter | 100 | 5.223 ms | 0.107 |
| mariadb | relation_neighbors | 1 | 1.136 ms | 0.647 |
| mariadb | relation_neighbors | 10 | 1.207 ms | 0.508 |
| mariadb | relation_neighbors | 100 | 3.822 ms | 0.021 |
| mariadb | hierarchy_children | 1 | 1.290 ms | 0.800 |
| mariadb | hierarchy_children | 10 | 2.369 ms | 0.876 |
| mariadb | hierarchy_children | 100 | 9.119 ms | 0.846 |
| mariadb | continue_watching | 1 | 0.367 ms | 0.054 |
| mariadb | continue_watching | 10 | 5.727 ms | 0.925 |
| mariadb | continue_watching | 100 | 39.609 ms | 0.864 |
| mariadb | watch_history | 1 | 0.369 ms | 0.061 |
| mariadb | watch_history | 10 | 1.629 ms | 0.655 |
| mariadb | watch_history | 100 | 8.732 ms | 0.659 |
| mariadb | popularity_top | 1 | 0.866 ms | 0.114 |
| mariadb | popularity_top | 10 | 1.516 ms | 0.206 |
| mariadb | popularity_top | 100 | 10.087 ms | 0.683 |
| mariadb | state_write | 1 | 1.142 ms | 0.595 |
| mariadb | state_write | 10 | 3.334 ms | 0.043 |
| mariadb | state_write | 100 | 6.209 ms | 0.502 |
| postgres | point_lookup | 1 | 2.872 ms | 0.634 |
| postgres | point_lookup | 10 | 0.140 ms | 0.129 |
| postgres | point_lookup | 100 | 7.826 ms | 0.173 |
| postgres | library_browse | 1 | 14.298 ms | 0.420 |
| postgres | library_browse | 10 | 168.391 ms | 0.659 |
| postgres | library_browse | 100 | 645.132 ms | 0.575 |
| postgres | prefix_search | 1 | 7.758 ms | 0.840 |
| postgres | prefix_search | 10 | 116.332 ms | 0.935 |
| postgres | prefix_search | 100 | 157.656 ms | 0.925 |
| postgres | tag_filter | 1 | 5.542 ms | 0.875 |
| postgres | tag_filter | 10 | 5.270 ms | 0.995 |
| postgres | tag_filter | 100 | 33.921 ms | 0.979 |
| postgres | relation_neighbors | 1 | 1.642 ms | 0.599 |
| postgres | relation_neighbors | 10 | 4.091 ms | 0.336 |
| postgres | relation_neighbors | 100 | 3.326 ms | 0.958 |
| postgres | hierarchy_children | 1 | 0.608 ms | 0.948 |
| postgres | hierarchy_children | 10 | 1.140 ms | 0.701 |
| postgres | hierarchy_children | 100 | 4.488 ms | 0.434 |
| postgres | continue_watching | 1 | 0.706 ms | 0.311 |
| postgres | continue_watching | 10 | 1.421 ms | 0.923 |
| postgres | continue_watching | 100 | 5.959 ms | 0.980 |
| postgres | watch_history | 1 | 0.302 ms | 0.828 |
| postgres | watch_history | 10 | 1.058 ms | 0.873 |
| postgres | watch_history | 100 | 2.428 ms | 0.056 |
| postgres | popularity_top | 1 | 0.970 ms | 0.980 |
| postgres | popularity_top | 10 | 1.441 ms | 0.642 |
| postgres | popularity_top | 100 | 12.307 ms | 0.948 |
| postgres | state_write | 1 | 1.584 ms | 0.226 |
| postgres | state_write | 10 | 3.323 ms | 0.694 |
| postgres | state_write | 100 | 9.321 ms | 0.395 |
| sqlite | point_lookup | 1 | 3.973 ms | 0.682 |
| sqlite | point_lookup | 10 | 0.019 ms | 0.647 |
| sqlite | point_lookup | 100 | 0.778 ms | 0.646 |
| sqlite | library_browse | 1 | 0.494 ms | 0.004 |
| sqlite | library_browse | 10 | 2.319 ms | 0.212 |
| sqlite | library_browse | 100 | 48.479 ms | 0.608 |
| sqlite | prefix_search | 1 | 0.334 ms | 0.913 |
| sqlite | prefix_search | 10 | 3.335 ms | 0.654 |
| sqlite | prefix_search | 100 | 53.826 ms | 0.668 |
| sqlite | tag_filter | 1 | 1186.416 ms | 0.846 |
| sqlite | tag_filter | 10 | 127.473 ms | 0.574 |
| sqlite | tag_filter | 100 | 1103.303 ms | 0.943 |
| sqlite | relation_neighbors | 1 | 0.182 ms | 0.265 |
| sqlite | relation_neighbors | 10 | 1.911 ms | 0.027 |
| sqlite | relation_neighbors | 100 | 21.286 ms | 0.349 |
| sqlite | hierarchy_children | 1 | 0.530 ms | 0.013 |
| sqlite | hierarchy_children | 10 | 3.874 ms | 0.427 |
| sqlite | hierarchy_children | 100 | 110.298 ms | 0.609 |
| sqlite | continue_watching | 1 | 0.343 ms | 0.586 |
| sqlite | continue_watching | 10 | 5.444 ms | 0.317 |
| sqlite | continue_watching | 100 | 37.936 ms | 0.530 |
| sqlite | watch_history | 1 | 0.702 ms | 0.231 |
| sqlite | watch_history | 10 | 13.859 ms | 0.533 |
| sqlite | watch_history | 100 | 159.551 ms | 0.625 |
| sqlite | popularity_top | 1 | 0.326 ms | 0.277 |
| sqlite | popularity_top | 10 | 10.846 ms | 0.587 |
| sqlite | popularity_top | 100 | 145.156 ms | 0.575 |
| sqlite | state_write | 1 | 83.874 ms | 0.729 |
| sqlite | state_write | 10 | 61.574 ms | 0.295 |
| sqlite | state_write | 100 | 36.839 ms | 0.615 |

## Engine interpretation

- **PostgreSQL** is the primary scale-out candidate for Remux's relational, join-heavy, concurrent OLTP workload. The port uses UUID/JSONB, partial and covering B-trees, a BRIN append-time index, and statistics-driven planning. Partition `watch_history` by time only when its size and retention pattern justify it; PostgreSQL explicitly warns that partitioning has planning and operational tradeoffs.
- **MariaDB** is a credible relational alternative. The port uses compact `BINARY(16)` keys, generated columns for case-folded title and available date, and InnoDB covering composites. Its score is configuration-sensitive, especially buffer-pool size.
- **SQLite** remains the strongest low-operations single-host option and the least disruptive Remux migration path. WAL lets reads coexist with a writer, but SQLite still has one writer at a time; 100-client write pressure is the important boundary.
- **ArangoDB** maps relations naturally to edge collections and uses vertex-centric persistent indexes. Embedded tag arrays eliminate a join, but duplicating SQL semantics and multi-collection transaction behavior raises porting and operational risk.
- **DuckDB** is included to test the analytical alternative. It is valuable for offline popularity/recommendation analytics, but the embedded adapter serializes access and it should not replace an OLTP store for multi-user playback state. A dual-store architecture is a separate design requiring CDC/refresh testing.

## Functionality and index audit

The benchmark ports the source shapes for point lookup, library filters and date sorting, case-insensitive prefix search, tags, directed media relations, parent hierarchy, continue-watching state, append-only history, popularity ordering, and transactional state writes. Each schema is checked into `schemas/`; Arango AQL lives in `src/adapters/arango.rs`. Query plans are embedded in the raw JSON so an apparent win can be rejected if it came from a scan, stale statistics, or failed operations.

Index design follows the engines' own guidance: [PostgreSQL indexes](https://www.postgresql.org/docs/current/indexes.html), [PostgreSQL partitioning](https://www.postgresql.org/docs/current/ddl-partitioning.html), [ArangoDB index basics](https://docs.arango.ai/arangodb/3.12/indexes-and-search/indexing/basics/), [ArangoDB traversal indexes](https://docs.arango.ai/arangodb/3.12/aql/graph-queries/traversals/), [SQLite WAL concurrency](https://www.sqlite.org/wal.html), and [SQLite query planning](https://www.sqlite.org/queryplanner.html).

## Decision rule

Use the winner above only if correctness counts match, errors are zero, query plans use the intended indexes, and repeated isolated runs preserve the ranking. For a production decision, rerun on dedicated storage with production cardinalities and read/write ratios, cold and warm caches, realistic payload widths, crash/recovery tests, backup/restore timings, replica/failover tests, and at least 30-minute steady-state workloads.
