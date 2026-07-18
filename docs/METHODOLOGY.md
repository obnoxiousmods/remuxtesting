# Benchmark methodology

The matrix varies one independent record scale and one client-concurrency level while keeping a
deterministic data distribution. Each concurrent client starts at a barrier, executes the same
number of operations, and uses a deterministic mixed seed. Warmups are excluded. HDR Histogram
stores microsecond observations and raw output reports p50, p95, p99, maximum, aggregate throughput,
and failures.

The default short run is useful for regression direction, not confidence intervals. Before a
production decision, increase operations or use a fixed duration of at least 30 minutes, repeat
each cell, randomize engine order, isolate the host, flush or explicitly preserve cache between
runs, and report variance. The checked-in result states whether those controls were used.

The billion-row simulation fits `log10(p95)` against `log10(records)` per engine, workload, and
concurrency. It reports R² and labels every value `projected`. This is a capacity-planning hint only:
one billion rows crosses cache, index-height, checkpoint, compaction, vacuum, partitioning, and
possibly single-node boundaries that a short curve cannot model.

The scorecard is relative to engines in the same raw result. Ten categories receive equal weight.
The best observed metric gets 10; others receive a proportional score. Latency and bytes/record are
lower-is-better. Throughput and ingest are higher-is-better. Projected data never contributes.
