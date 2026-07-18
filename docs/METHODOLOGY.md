# Benchmark methodology

The matrix varies one independent record scale and one client-concurrency level while keeping a
deterministic data distribution. Each concurrent client starts at a barrier, executes the same
number of operations, and uses a deterministic mixed seed. Every client is warmed concurrently;
warmups are excluded. Trial order is rotated and reversed to reduce fixed-order bias. HDR Histogram
stores microsecond observations and raw output reports p50, p95, p99, maximum, aggregate throughput,
and failures.

The default uses three trials and at least 200 measured operations per atomic cell. It is useful
for comparative direction, not confidence intervals. Before a production decision, use a fixed
duration of at least 30 minutes, randomize engine order, isolate the host and storage, flush or
explicitly preserve cache between runs, and report variance. The report publishes median p95 and
relative median absolute deviation (MAD).

The billion-row simulation fits `log10(p95)` against `log10(records)` per engine, workload, and
concurrency. It reports R² and labels every value `projected`. This is a capacity-planning hint only:
one billion rows crosses cache, index-height, checkpoint, compaction, vacuum, partitioning, and
possibly single-node boundaries that a short curve cannot model.

The scorecard is relative to engines in the same raw result. For each `(workload, records, users)`
cell, trials are reduced to median p95 and median throughput. Latency efficiency is best p95 divided
by engine p95; throughput efficiency is engine throughput divided by best throughput. Their
geometric mean is the cell efficiency. Each of the ten real workloads receives `10 ×` the geometric
mean of its cell efficiencies, and the ten values are summed to 100. This equalizes workloads and
prevents a workload with more samples from quietly gaining weight. Ingest and storage are reported
separately using semantic entities, not scored as if they were request latency. Projected data never
contributes.

Any operation error, missing repetition, or divergent sampled result count fails the decision gate.
It does not receive a negotiable point penalty. Query-result validation uses multiple deterministic
seeds and the exact same ordering and limits in every port. Count equality is necessary but not a
proof of byte-identical payloads, so source and captured plans remain part of the audit.

The isolated lab assigns each server an 8-CPU/8-GiB container ceiling and a 2-GiB engine cache.
PostgreSQL `shared_buffers`, MariaDB's InnoDB buffer pool, MongoDB's WiredTiger cache, and ArangoDB's
RocksDB block cache are set explicitly. Embedded reruns are restricted to eight CPUs; DuckDB has a
2-GiB memory limit, while SQLite uses a 2-GiB mmap ceiling and 16 MiB per connection (about 2 GiB
at the 128-connection ceiling). The OS page cache is still shared, so this is controlled single-host
A/B evidence rather than a hardware-independent result.
