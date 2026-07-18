# Production-snapshot Remux DBMS replay

This isolated Rust replay copied **1,332,374 media, 157,590 tags, 3,873,346 relations, 978 state rows, 687 history rows, and 243,387 popularity rows** from production. It never queried or restarted the deployed Remux process. The read-only balanced leader is **sqlite (73.67/100)**; this score covers nine read paths and is separate from the synthetic transactional-write score.

Every cell is the median of three trials and 200 operations, using the same sampled production IDs, prefixes, tags, actor relations, parent IDs, users, and latest monthly popularity key. SQLite is the separately indexed best-chance copy; PostgreSQL and MariaDB contain the exact same cardinalities. All 243 cells completed with zero errors.

## Objective score

The formula matches the main scorecard: per cell, `sqrt((best p95 / p95) × (throughput / best throughput))`; each workload is worth 10 points, then the 90-point read total is normalized to 100.

| Workload | mariadb | postgres | sqlite |
|---|---:|---:|---:|
| point_lookup | 6.521 | 6.587 | 9.134 |
| library_browse | 6.420 | 7.950 | 4.259 |
| prefix_search | 4.909 | 2.102 | 10.000 |
| tag_filter | 6.218 | 3.671 | 8.245 |
| relation_neighbors | 7.602 | 6.176 | 8.533 |
| hierarchy_children | 5.777 | 4.927 | 9.012 |
| continue_watching | 6.067 | 4.143 | 9.680 |
| watch_history | 5.555 | 7.395 | 3.308 |
| popularity_top | 7.889 | 6.912 | 4.129 |
| **Normalized total / 100** | **63.29** | **55.40** | **73.67** |

1. **sqlite** — 73.67/100; 14 raw p95 cell wins
2. **mariadb** — 63.29/100; 7 raw p95 cell wins
3. **postgres** — 55.40/100; 6 raw p95 cell wins

## Median p95 latency (ms)

| Workload | Users | mariadb | postgres | sqlite | Best server vs SQLite |
|---|---:|---:|---:|---:|---:|
| point_lookup | 1 | 0.267 | 0.259 | 0.296 | +12.5% (+0.037 ms) |
| point_lookup | 10 | 0.545 | 0.556 | 0.821 | +33.6% (+0.276 ms) |
| point_lookup | 100 | 18.175 | 18.303 | 6.967 | -160.9% (-11.208 ms) |
| library_browse | 1 | 0.646 | 0.475 | 0.293 | -62.1% (-0.182 ms) |
| library_browse | 10 | 0.682 | 0.600 | 1.931 | +68.9% (+1.331 ms) |
| library_browse | 100 | 3.449 | 3.037 | 15.847 | +80.8% (+12.810 ms) |
| prefix_search | 1 | 0.296 | 0.575 | 0.184 | -60.9% (-0.112 ms) |
| prefix_search | 10 | 0.537 | 0.664 | 0.430 | -24.9% (-0.107 ms) |
| prefix_search | 100 | 18.703 | 16.591 | 6.047 | -174.4% (-10.544 ms) |
| tag_filter | 1 | 0.497 | 1.173 | 0.522 | +4.8% (+0.025 ms) |
| tag_filter | 10 | 0.567 | 1.554 | 1.470 | +61.4% (+0.903 ms) |
| tag_filter | 100 | 20.287 | 16.311 | 6.155 | -165.0% (-10.156 ms) |
| relation_neighbors | 1 | 0.710 | 0.962 | 0.546 | -30.0% (-0.164 ms) |
| relation_neighbors | 10 | 0.899 | 1.350 | 1.757 | +48.8% (+0.858 ms) |
| relation_neighbors | 100 | 17.327 | 18.783 | 13.071 | -32.6% (-4.256 ms) |
| hierarchy_children | 1 | 0.456 | 0.655 | 0.219 | -108.2% (-0.237 ms) |
| hierarchy_children | 10 | 0.615 | 0.703 | 1.127 | +45.4% (+0.512 ms) |
| hierarchy_children | 100 | 18.783 | 17.375 | 9.399 | -84.9% (-7.976 ms) |
| continue_watching | 1 | 0.432 | 0.949 | 0.247 | -74.9% (-0.185 ms) |
| continue_watching | 10 | 0.622 | 1.066 | 0.756 | +17.7% (+0.134 ms) |
| continue_watching | 100 | 2.673 | 3.083 | 2.423 | -10.3% (-0.250 ms) |
| watch_history | 1 | 0.582 | 0.453 | 0.215 | -110.7% (-0.238 ms) |
| watch_history | 10 | 0.807 | 0.554 | 3.225 | +82.8% (+2.671 ms) |
| watch_history | 100 | 3.667 | 2.677 | 19.935 | +86.6% (+17.258 ms) |
| popularity_top | 1 | 0.900 | 0.914 | 0.417 | -115.8% (-0.483 ms) |
| popularity_top | 10 | 1.123 | 1.422 | 3.233 | +65.3% (+2.110 ms) |
| popularity_top | 100 | 5.543 | 5.519 | 29.311 | +81.2% (+23.792 ms) |

## User-visible interpretation

At one client, SQLite has the lowest measured p95 for library browse, prefix search, relation neighbors, hierarchy children, continue watching, watch history, popularity top. That local advantage is not universal: PostgreSQL slightly wins point lookup in this run, and a server DB is not an automatic latency upgrade for every small request. The largest measured 10–100-client improvements over SQLite are: postgres cuts 100-client popularity top p95 from 29.311 ms to 5.519 ms (81.2%); postgres cuts 100-client watch history p95 from 19.935 ms to 2.677 ms (86.6%); postgres cuts 100-client library browse p95 from 15.847 ms to 3.037 ms (80.8%); postgres cuts 10-client watch history p95 from 3.225 ms to 0.554 ms (82.8%).

The snapshot contains only 25 request-telemetry rows, so the endpoint sample is directional: playback progress averaged 0.791 ms, while two playback-info calls averaged 4,729 ms. A database swap can remove milliseconds from DB-heavy endpoints, but it cannot plausibly fix seconds dominated by probing, providers, networking, or transcoding. Using Amdahl's law, an endpoint with 5 ms of DB time inside a 100 ms request cannot improve by more than 5 ms even with an infinitely fast database.

## Conclusion

For current single-host Remux, the balanced production-shaped read evidence favors sqlite at 73.67/100. MariaDB and PostgreSQL still materially reduce p95 on specific contended list, history, and ranking paths. The migration case is concurrency and operational scaling, not a blanket promise that every request becomes faster; use the main ten-workload scorecard for the transactional decision.
