# Remux DBMS benchmark: fairness-audited results

The balanced Remux performance leader is **mariadb (61.98/100)** for this host and measured matrix. The result is **decision-eligible**, not a universal DBMS ranking.

## What changed in the fairness audit

The previous scorecard is superseded. It hid scale/concurrency niches inside one geometric mean, used single trials in a fixed order, warmed only one client, and accidentally loaded PostgreSQL with about one relation per root while the other engines received about nineteen. This revision gives every engine identical logical cardinalities, deterministic ordering and limits, rotates workload/client order, warms every client, runs repeated trials, compares returned row counts, and scores medians at the atomic `(workload, records, users)` level.

The scoring formula has no hand-awarded points. For each atomic cell:

`latency efficiency = best median p95 / engine median p95`

`throughput efficiency = engine median ops/s / best median ops/s`

`cell efficiency = sqrt(latency efficiency × throughput efficiency)`

Each of the ten actual Remux workloads is worth 10 points. Its score is `10 × geometric mean(cell efficiency)` across every measured scale and concurrency, so tiny and large cases get equal representation within that workload. The total is the literal sum of the ten workload scores. Errors, missing trials, or cross-engine result-count mismatches are hard decision gates rather than subjective bonus/penalty points.

## Experimental boundary

Captured `2026-07-18T11:47:04.928591972+00:00` with result schema v2. Scales: `[10, 1000, 10000, 1000000]`; concurrent clients: `[1, 10, 100]`; repetitions: 3; configured operations/client: 20 (the runner raises each cell to at least 200 total measured operations); warmups/client: 1. One billion rows is projection-only.

- All latency measurements are warm-cache trials; cold-start behavior is reported separately when available.
- Measurements share the host with live services; inspect host and engine configuration before generalizing.
- The 1,000,000,000-record case is projected from measured scales and is never labeled measured.

## Ten-workload scorecard

| Workload (10 points) | arangodb | duckdb | mariadb | mongodb | postgres | sqlite |
|---|---:|---:|---:|---:|---:|---:|
| point_lookup | 3.570 | 0.991 | 4.015 | 5.014 | 4.215 | 10.000 |
| library_browse | 3.045 | 0.411 | 5.817 | 6.475 | 7.559 | 3.648 |
| prefix_search | 3.622 | 0.472 | 6.868 | 6.904 | 1.968 | 3.570 |
| tag_filter | 1.500 | 0.572 | 7.372 | 8.494 | 4.390 | 1.666 |
| relation_neighbors | 2.367 | 0.569 | 6.927 | 2.475 | 4.795 | 4.153 |
| hierarchy_children | 2.044 | 1.835 | 6.728 | 6.952 | 7.864 | 2.880 |
| continue_watching | 1.654 | 0.190 | 6.913 | 1.896 | 3.933 | 4.246 |
| watch_history | 2.239 | 0.233 | 5.546 | 5.405 | 7.439 | 2.886 |
| popularity_top | 1.552 | 0.481 | 6.667 | 1.662 | 6.431 | 4.742 |
| state_write | 6.702 | 0.238 | 5.129 | 3.591 | 4.564 | 1.904 |
| **Total / 100** | **28.30** | **5.99** | **61.98** | **48.87** | **53.16** | **39.70** |

Ranking:

1. **mariadb** — 61.98/100
2. **postgres** — 53.16/100
3. **mongodb** — 48.87/100
4. **sqlite** — 39.70/100
5. **arangodb** — 28.30/100
6. **duckdb** — 5.99/100

## Where each engine wins

These views reuse the same per-cell efficiency formula but do not contribute extra points to the total. They expose the exact niche that the old aggregate concealed.

| Profile | Winner | Score / 100 | Runner-up | Score / 100 |
|---|---|---:|---|---:|
| Small/local (≤10k rows, ≤10 clients) | sqlite | 58.86 | mariadb | 50.55 |
| Single-client reads | sqlite | 88.10 | mariadb | 36.09 |
| Largest measured scale | mariadb | 66.82 | postgres | 46.80 |
| Highest concurrency | mariadb | 80.87 | postgres | 62.78 |
| Read paths | mariadb | 62.28 | postgres | 50.00 |
| Transactional state write | arangodb | 67.02 | mariadb | 51.29 |

Atomic-cell wins split ties equally:

| Engine | Wins | Median p95 relative MAD |
|---|---:|---:|
| arangodb | 4.00 | 4.66% |
| duckdb | 0.00 | 2.87% |
| mariadb | 26.00 | 2.58% |
| mongodb | 15.00 | 2.98% |
| postgres | 27.00 | 5.41% |
| sqlite | 48.00 | 0.92% |

## Correctness and completeness gate

| Engine | Measured errors | Complete atomic cells/trials |
|---|---:|---|
| arangodb | 0 | yes |
| duckdb | 0 | yes |
| mariadb | 0 | yes |
| mongodb | 0 | yes |
| postgres | 0 | yes |
| sqlite | 0 | yes |

All sampled read queries returned identical row counts across engines. Ordering is also standardized in adapter source, but this count gate does not prove byte-for-byte payload identity.

## Load and storage, reported separately

Ingest and footprint are decision data, not query-latency categories. Throughput below uses all semantic entities (media + tags + relations + states + history + popularity), avoiding the old media-only denominator. Footprint per entity is shown at the largest measured scale, where fixed seed-state cardinalities distort it least.

| Engine | Records | Load seconds | Semantic entities/s | Storage | Bytes/entity | Counts M/T/R/S/H/P |
|---|---:|---:|---:|---:|---:|---|
| postgres | 10 | 0.066 | 30907 | 9.50 MiB | 4903.5 | 10/2/9/1000/1000/10 |
| postgres | 1000 | 4.803 | 42292 | 73.98 MiB | 381.9 | 1000/200/950/100000/100000/1000 |
| postgres | 10000 | 5.113 | 45281 | 80.72 MiB | 365.6 | 10000/2000/9500/100000/100000/10000 |
| postgres | 1000000 | 54.106 | 61916 | 1.12 GiB | 360.1 | 1000000/200000/950000/100000/100000/1000000 |
| mariadb | 10 | 0.046 | 44555 | 912.00 KiB | 459.8 | 10/2/9/1000/1000/10 |
| mariadb | 1000 | 1.354 | 150040 | 58.38 MiB | 301.3 | 1000/200/950/100000/100000/1000 |
| mariadb | 10000 | 1.728 | 133938 | 73.72 MiB | 333.9 | 10000/2000/9500/100000/100000/10000 |
| mariadb | 1000000 | 28.224 | 118693 | 884.05 MiB | 276.7 | 1000000/200000/950000/100000/100000/1000000 |
| arangodb | 10 | 0.088 | 23184 | 578.11 KiB | 291.5 | 10/2/9/1000/1000/10 |
| arangodb | 1000 | 7.279 | 27907 | 64.98 MiB | 335.4 | 1000/200/950/100000/100000/1000 |
| arangodb | 10000 | 14.262 | 16232 | 97.84 MiB | 443.2 | 10000/2000/9500/100000/100000/10000 |
| arangodb | 1000000 | 117.903 | 28413 | 1.32 GiB | 424.3 | 1000000/200000/950000/100000/100000/1000000 |
| sqlite | 10 | 0.023 | 86998 | 768.00 KiB | 387.2 | 10/2/9/1000/1000/10 |
| sqlite | 1000 | 2.012 | 100955 | 64.34 MiB | 332.1 | 1000/200/950/100000/100000/1000 |
| sqlite | 10000 | 3.140 | 73735 | 73.95 MiB | 334.9 | 10000/2000/9500/100000/100000/10000 |
| sqlite | 1000000 | 40.061 | 83622 | 1.14 GiB | 365.1 | 1000000/200000/950000/100000/100000/1000000 |
| mongodb | 10 | 0.033 | 62298 | 96.00 KiB | 48.4 | 10/2/9/1000/1000/10 |
| mongodb | 1000 | 2.464 | 82452 | 20.34 MiB | 105.0 | 1000/200/950/100000/100000/1000 |
| mongodb | 10000 | 2.621 | 88316 | 27.11 MiB | 122.8 | 10000/2000/9500/100000/100000/10000 |
| mongodb | 1000000 | 37.845 | 88519 | 560.84 MiB | 175.5 | 1000000/200000/950000/100000/100000/1000000 |
| duckdb | 10 | 0.023 | 89287 | 5.75 MiB | 2968.6 | 10/2/9/1000/1000/10 |
| duckdb | 1000 | 0.341 | 595520 | 15.25 MiB | 78.7 | 1000/200/950/100000/100000/1000 |
| duckdb | 10000 | 0.406 | 570641 | 17.00 MiB | 77.0 | 10000/2000/9500/100000/100000/10000 |
| duckdb | 1000000 | 8.502 | 394017 | 248.25 MiB | 77.7 | 1000000/200000/950000/100000/100000/1000000 |

## Billion-row sensitivity projection

Each scale contributes the median trial p95 before fitting in log-log space. R² measures in-sample fit, not confidence nine or more index/cache transitions away; projections never affect scores.

| Engine | Workload | Users | Projected p95 | R² |
|---|---|---:|---:|---:|
| arangodb | point_lookup | 1 | 0.292 ms | 0.022 |
| arangodb | point_lookup | 10 | 0.683 ms | 0.978 |
| arangodb | point_lookup | 100 | 3.363 ms | 0.232 |
| arangodb | library_browse | 1 | 1.410 ms | 0.678 |
| arangodb | library_browse | 10 | 1.596 ms | 0.388 |
| arangodb | library_browse | 100 | 26.196 ms | 0.597 |
| arangodb | prefix_search | 1 | 0.832 ms | 0.247 |
| arangodb | prefix_search | 10 | 1.458 ms | 0.188 |
| arangodb | prefix_search | 100 | 24.138 ms | 0.413 |
| arangodb | tag_filter | 1 | 84.126 ms | 0.870 |
| arangodb | tag_filter | 10 | 189.919 ms | 0.865 |
| arangodb | tag_filter | 100 | 2563.811 ms | 0.956 |
| arangodb | relation_neighbors | 1 | 1.806 ms | 0.290 |
| arangodb | relation_neighbors | 10 | 1.909 ms | 0.077 |
| arangodb | relation_neighbors | 100 | 29.796 ms | 0.324 |
| arangodb | hierarchy_children | 1 | 9.994 ms | 0.077 |
| arangodb | hierarchy_children | 10 | 2.947 ms | 0.155 |
| arangodb | hierarchy_children | 100 | 193.533 ms | 0.473 |
| arangodb | continue_watching | 1 | 5.208 ms | 0.549 |
| arangodb | continue_watching | 10 | 7.000 ms | 0.355 |
| arangodb | continue_watching | 100 | 329.896 ms | 0.701 |
| arangodb | watch_history | 1 | 2.756 ms | 0.195 |
| arangodb | watch_history | 10 | 2.290 ms | 0.209 |
| arangodb | watch_history | 100 | 382.615 ms | 0.820 |
| arangodb | popularity_top | 1 | 7.942 ms | 0.606 |
| arangodb | popularity_top | 10 | 13.788 ms | 0.608 |
| arangodb | popularity_top | 100 | 472.937 ms | 0.650 |
| arangodb | state_write | 1 | 0.502 ms | 0.648 |
| arangodb | state_write | 10 | 1.120 ms | 0.094 |
| arangodb | state_write | 100 | 10.630 ms | 0.159 |
| duckdb | point_lookup | 1 | 0.944 ms | 0.348 |
| duckdb | point_lookup | 10 | 4.552 ms | 0.761 |
| duckdb | point_lookup | 100 | 39.869 ms | 0.586 |
| duckdb | library_browse | 1 | 45.126 ms | 0.960 |
| duckdb | library_browse | 10 | 221.861 ms | 0.784 |
| duckdb | library_browse | 100 | 6369.117 ms | 0.850 |
| duckdb | prefix_search | 1 | 25.987 ms | 0.992 |
| duckdb | prefix_search | 10 | 146.349 ms | 0.754 |
| duckdb | prefix_search | 100 | 5651.715 ms | 0.811 |
| duckdb | tag_filter | 1 | 91.247 ms | 0.947 |
| duckdb | tag_filter | 10 | 149.736 ms | 0.820 |
| duckdb | tag_filter | 100 | 2028.505 ms | 0.982 |
| duckdb | relation_neighbors | 1 | 38.641 ms | 0.909 |
| duckdb | relation_neighbors | 10 | 77.862 ms | 0.868 |
| duckdb | relation_neighbors | 100 | 1074.048 ms | 0.931 |
| duckdb | hierarchy_children | 1 | 2.331 ms | 0.698 |
| duckdb | hierarchy_children | 10 | 8.848 ms | 0.776 |
| duckdb | hierarchy_children | 100 | 110.945 ms | 0.833 |
| duckdb | continue_watching | 1 | 97.731 ms | 0.688 |
| duckdb | continue_watching | 10 | 217.285 ms | 0.689 |
| duckdb | continue_watching | 100 | 3767.521 ms | 0.919 |
| duckdb | watch_history | 1 | 69.614 ms | 0.573 |
| duckdb | watch_history | 10 | 156.980 ms | 0.571 |
| duckdb | watch_history | 100 | 1080.324 ms | 0.629 |
| duckdb | popularity_top | 1 | 108.026 ms | 0.932 |
| duckdb | popularity_top | 10 | 966.420 ms | 0.849 |
| duckdb | popularity_top | 100 | 13794.081 ms | 0.887 |
| duckdb | state_write | 1 | 37.999 ms | 0.369 |
| duckdb | state_write | 10 | 50.401 ms | 0.063 |
| duckdb | state_write | 100 | 921.140 ms | 0.042 |
| mariadb | point_lookup | 1 | 0.245 ms | 0.683 |
| mariadb | point_lookup | 10 | 0.441 ms | 0.002 |
| mariadb | point_lookup | 100 | 2.567 ms | 0.693 |
| mariadb | library_browse | 1 | 0.773 ms | 0.939 |
| mariadb | library_browse | 10 | 1.007 ms | 0.364 |
| mariadb | library_browse | 100 | 6.009 ms | 0.535 |
| mariadb | prefix_search | 1 | 0.568 ms | 0.937 |
| mariadb | prefix_search | 10 | 0.734 ms | 0.507 |
| mariadb | prefix_search | 100 | 5.941 ms | 0.671 |
| mariadb | tag_filter | 1 | 0.549 ms | 0.819 |
| mariadb | tag_filter | 10 | 0.769 ms | 0.630 |
| mariadb | tag_filter | 100 | 7.120 ms | 0.980 |
| mariadb | relation_neighbors | 1 | 0.535 ms | 0.862 |
| mariadb | relation_neighbors | 10 | 0.448 ms | 0.457 |
| mariadb | relation_neighbors | 100 | 3.733 ms | 0.692 |
| mariadb | hierarchy_children | 1 | 0.676 ms | 0.684 |
| mariadb | hierarchy_children | 10 | 1.207 ms | 0.603 |
| mariadb | hierarchy_children | 100 | 14.938 ms | 0.623 |
| mariadb | continue_watching | 1 | 0.509 ms | 0.826 |
| mariadb | continue_watching | 10 | 1.061 ms | 0.831 |
| mariadb | continue_watching | 100 | 8.294 ms | 0.728 |
| mariadb | watch_history | 1 | 0.684 ms | 0.532 |
| mariadb | watch_history | 10 | 1.036 ms | 0.527 |
| mariadb | watch_history | 100 | 21.190 ms | 0.800 |
| mariadb | popularity_top | 1 | 1.165 ms | 0.653 |
| mariadb | popularity_top | 10 | 1.429 ms | 0.605 |
| mariadb | popularity_top | 100 | 19.259 ms | 0.632 |
| mariadb | state_write | 1 | 1.544 ms | 0.008 |
| mariadb | state_write | 10 | 2.504 ms | 0.078 |
| mariadb | state_write | 100 | 4.441 ms | 0.456 |
| mongodb | point_lookup | 1 | 0.259 ms | 0.509 |
| mongodb | point_lookup | 10 | 0.411 ms | 0.565 |
| mongodb | point_lookup | 100 | 2.413 ms | 0.015 |
| mongodb | library_browse | 1 | 0.811 ms | 0.959 |
| mongodb | library_browse | 10 | 0.801 ms | 0.940 |
| mongodb | library_browse | 100 | 6.542 ms | 0.905 |
| mongodb | prefix_search | 1 | 0.629 ms | 0.809 |
| mongodb | prefix_search | 10 | 0.738 ms | 0.427 |
| mongodb | prefix_search | 100 | 5.021 ms | 0.851 |
| mongodb | tag_filter | 1 | 0.599 ms | 0.972 |
| mongodb | tag_filter | 10 | 0.750 ms | 0.914 |
| mongodb | tag_filter | 100 | 4.971 ms | 0.633 |
| mongodb | relation_neighbors | 1 | 1.143 ms | 0.852 |
| mongodb | relation_neighbors | 10 | 1.522 ms | 0.864 |
| mongodb | relation_neighbors | 100 | 64.657 ms | 0.348 |
| mongodb | hierarchy_children | 1 | 1.028 ms | 0.650 |
| mongodb | hierarchy_children | 10 | 1.294 ms | 0.666 |
| mongodb | hierarchy_children | 100 | 12.968 ms | 0.876 |
| mongodb | continue_watching | 1 | 3.241 ms | 0.691 |
| mongodb | continue_watching | 10 | 4.732 ms | 0.579 |
| mongodb | continue_watching | 100 | 476.218 ms | 0.654 |
| mongodb | watch_history | 1 | 1.224 ms | 0.756 |
| mongodb | watch_history | 10 | 1.962 ms | 0.737 |
| mongodb | watch_history | 100 | 13.545 ms | 0.517 |
| mongodb | popularity_top | 1 | 10.044 ms | 0.747 |
| mongodb | popularity_top | 10 | 13.526 ms | 0.694 |
| mongodb | popularity_top | 100 | 461.108 ms | 0.659 |
| mongodb | state_write | 1 | 2.370 ms | 0.093 |
| mongodb | state_write | 10 | 2.438 ms | 0.731 |
| mongodb | state_write | 100 | 12.974 ms | 0.846 |
| postgres | point_lookup | 1 | 0.305 ms | 0.207 |
| postgres | point_lookup | 10 | 0.541 ms | 0.019 |
| postgres | point_lookup | 100 | 2.849 ms | 0.737 |
| postgres | library_browse | 1 | 0.590 ms | 0.898 |
| postgres | library_browse | 10 | 0.911 ms | 0.676 |
| postgres | library_browse | 100 | 2.765 ms | 0.381 |
| postgres | prefix_search | 1 | 11.040 ms | 0.702 |
| postgres | prefix_search | 10 | 9.479 ms | 0.749 |
| postgres | prefix_search | 100 | 1353.587 ms | 0.655 |
| postgres | tag_filter | 1 | 1.839 ms | 0.699 |
| postgres | tag_filter | 10 | 2.959 ms | 0.809 |
| postgres | tag_filter | 100 | 60.099 ms | 0.584 |
| postgres | relation_neighbors | 1 | 1.678 ms | 0.779 |
| postgres | relation_neighbors | 10 | 1.911 ms | 0.830 |
| postgres | relation_neighbors | 100 | 30.021 ms | 0.898 |
| postgres | hierarchy_children | 1 | 1.185 ms | 0.738 |
| postgres | hierarchy_children | 10 | 1.496 ms | 0.351 |
| postgres | hierarchy_children | 100 | 7.285 ms | 0.647 |
| postgres | continue_watching | 1 | 1.474 ms | 0.567 |
| postgres | continue_watching | 10 | 2.011 ms | 0.678 |
| postgres | continue_watching | 100 | 246.382 ms | 0.925 |
| postgres | watch_history | 1 | 0.691 ms | 0.794 |
| postgres | watch_history | 10 | 1.030 ms | 0.416 |
| postgres | watch_history | 100 | 5.182 ms | 0.810 |
| postgres | popularity_top | 1 | 1.396 ms | 0.929 |
| postgres | popularity_top | 10 | 2.882 ms | 0.814 |
| postgres | popularity_top | 100 | 20.405 ms | 0.422 |
| postgres | state_write | 1 | 1.886 ms | 0.116 |
| postgres | state_write | 10 | 3.489 ms | 0.993 |
| postgres | state_write | 100 | 9.847 ms | 0.061 |
| sqlite | point_lookup | 1 | 0.048 ms | 0.823 |
| sqlite | point_lookup | 10 | 0.315 ms | 0.779 |
| sqlite | point_lookup | 100 | 2.203 ms | 0.204 |
| sqlite | library_browse | 1 | 0.528 ms | 0.804 |
| sqlite | library_browse | 10 | 5.659 ms | 0.655 |
| sqlite | library_browse | 100 | 67.458 ms | 0.640 |
| sqlite | prefix_search | 1 | 0.344 ms | 0.891 |
| sqlite | prefix_search | 10 | 5.178 ms | 0.558 |
| sqlite | prefix_search | 100 | 71.591 ms | 0.660 |
| sqlite | tag_filter | 1 | 611.697 ms | 0.851 |
| sqlite | tag_filter | 10 | 589.354 ms | 0.866 |
| sqlite | tag_filter | 100 | 2906.487 ms | 0.858 |
| sqlite | relation_neighbors | 1 | 0.307 ms | 0.768 |
| sqlite | relation_neighbors | 10 | 2.394 ms | 0.956 |
| sqlite | relation_neighbors | 100 | 23.233 ms | 0.703 |
| sqlite | hierarchy_children | 1 | 1.014 ms | 0.738 |
| sqlite | hierarchy_children | 10 | 13.114 ms | 0.638 |
| sqlite | hierarchy_children | 100 | 161.863 ms | 0.663 |
| sqlite | continue_watching | 1 | 0.387 ms | 0.929 |
| sqlite | continue_watching | 10 | 5.353 ms | 0.633 |
| sqlite | continue_watching | 100 | 72.240 ms | 0.642 |
| sqlite | watch_history | 1 | 0.396 ms | 0.758 |
| sqlite | watch_history | 10 | 14.894 ms | 0.670 |
| sqlite | watch_history | 100 | 200.796 ms | 0.657 |
| sqlite | popularity_top | 1 | 2.334 ms | 0.961 |
| sqlite | popularity_top | 10 | 19.363 ms | 0.686 |
| sqlite | popularity_top | 100 | 220.325 ms | 0.651 |
| sqlite | state_write | 1 | 0.311 ms | 0.914 |
| sqlite | state_write | 10 | 17.573 ms | 0.637 |
| sqlite | state_write | 100 | 79.098 ms | 0.162 |

## Engine and index interpretation

- **SQLite** is expected to be formidable for small, local, single-process reads and light writes: it removes a network hop and has little server machinery. WAL allows readers alongside a writer, but write serialization remains the boundary to test under concurrency.
- **PostgreSQL** fits Remux's relational joins and concurrent transactional state. The port uses UUID/JSONB, partial and covering B-trees, and BRIN only for append-time access where selectivity supports it.
- **MariaDB** is tested with compact `BINARY(16)` identifiers, generated searchable/sortable columns, and InnoDB composites. Buffer-pool parity matters materially.
- **MongoDB** is tested as documents plus relation/history collections. Compound indexes follow equality fields before sort fields, and state plus history uses a multi-document transaction; the benchmark therefore requires a replica set rather than weakening semantics on a standalone server.
- **ArangoDB** embeds tags and models relations as edges, with persistent indexes covering equality and sort fields. That can win graph-shaped reads, while multi-model operations and deployment complexity remain part of the production trade.
- **DuckDB** is an analytical control. The adapter uses cloned connections to one shared embedded database so concurrent clients are real rather than mutex-serialized. Its OLAP-oriented planning and single-process deployment model still differ materially from an OLTP server.

Checked-in definitions: `schemas/postgres.sql`, `schemas/mariadb.sql`, `schemas/sqlite.sql`, `schemas/duckdb.sql`, `schemas/arango-indexes.json`, and `schemas/mongodb-indexes.json`. Plans are retained in raw JSON. Design references: [PostgreSQL indexes](https://www.postgresql.org/docs/current/indexes.html), [MariaDB InnoDB buffer pool](https://mariadb.com/docs/server/server-usage/storage-engines/innodb/innodb-system-variables#innodb_buffer_pool_size), [MongoDB compound index field order](https://www.mongodb.com/docs/manual/tutorial/equality-sort-range-guideline/), [MongoDB transactions](https://www.mongodb.com/docs/manual/core/transactions/), [ArangoDB index basics](https://docs.arango.ai/arangodb/3.12/indexes-and-search/indexing/basics/), [SQLite WAL](https://www.sqlite.org/wal.html), and [SQLite query planning](https://www.sqlite.org/queryplanner.html).

## Decision rule

Treat the top score as a winner only when every engine has all expected trials, zero errors, matching validation counts, intended index plans, and isolated equal-resource server configuration. For deployment, the production-snapshot Rust query replay matters more than synthetic rank, but it is not a full Remux HTTP-server benchmark. Combined with the small production request-telemetry sample, it bounds plausible database gains and prevents claiming that a DB swap improves transcoding, metadata-provider calls, or other dominant non-DB work.
