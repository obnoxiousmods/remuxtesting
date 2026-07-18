# remuxtesting

Rust A/B benchmark suite for choosing a database backend for Remux. It ports the high-value
query shapes from the Remux server DB layer to PostgreSQL,
MariaDB, MongoDB, ArangoDB, SQLite, and DuckDB, validates fixture and query-result cardinalities,
captures query plans, and scores every engine across ten equally weighted Remux workloads.

This repository deliberately distinguishes three things:

- **Measured:** 10, 1,000, 10,000, and 1,000,000 media records at 1, 10, and 100 concurrent clients.
- **Projected:** 1,000,000,000 records, fitted from measured p95 latency curves and clearly labeled.
- **Not claimed:** production readiness based on a short synthetic benchmark. The report lists the
  long-running, recovery, replication, and production-cardinality tests still required.

The driver is Rust. SQL engines use SQLx, MongoDB uses the official async Rust driver, ArangoDB
uses async HTTP/AQL, and DuckDB uses its native Rust library. This keeps client/runtime effects
close to Remux instead of benchmarking through a Python abstraction.

## Workloads

| Remux path | Benchmark workload | Important index shape |
|---|---|---|
| `Media::get` | point lookup | primary UUID/key |
| library filters/sorts | library browse | kind, enabled, available date, id |
| search | prefix search | folded title prefix |
| `media_tags` filters | tag filter | tag → media |
| `media_relations` | relation neighbors | left/right vertex, role, weight |
| recursive/container views | hierarchy children | parent, kind, release |
| `user_media_state` | continue watching | user, last played, covered state |
| `watch_history` | recent history | user, event, created descending |
| `popularity_agg` | popularity top | period, latest, score descending |
| playback progress | state write | atomic upsert plus history append |

See [the porting audit](docs/PORTING_AUDIT.md) and [index review](docs/INDEX_REVIEW.md) for the
engine-specific semantics.

For the read-only audit of Remux code paths that could materially benefit from another backend or a
specialized index, see [the backend-specific performance audit](reports/REMUX_BACKEND_CODE_AUDIT.md).
It separates measured current behavior from future scale arguments and lists the missing native
best-chance workloads required before changing the primary database recommendation.

The production-title [`pg_trgm` A/B](reports/POSTGRES_TRGM_AB.md) follows up on the largest search
opportunity with exact-cardinality PostgreSQL scan-versus-GIN results, repeated SQLite reference
timings, 1/10/100-client measurements, index cost, and short-query limitations.

## Build and test

```bash
cargo test --no-default-features
cargo test
cargo clippy --all-targets --all-features -- -D warnings
```

The default feature builds embedded DuckDB from native sources and is intentionally heavier.

## Database safety

`matrix` is destructive **inside the configured benchmark databases**: it drops and recreates its
own tables or collections at every scale. Create databases named `remuxbench`; never point a DSN at
a Remux or other production database. The harness never creates or drops a database itself.

Copy `.env.example` values into your shell, then run:

```bash
cargo run --release -- matrix \
  --engines sqlite,postgres,mariadb,mongodb,arangodb,duckdb \
  --scales 10,1000,10000,1000000 \
  --users 1,10,100 \
  --operations-per-user 20 \
  --repetitions 3 \
  --output results/raw/latest.json

cargo run --release -- report \
  --input results/raw/latest.json \
  --output reports/RESULTS.md
```

For an isolated reproducible lab, `docker compose up -d` starts all four server databases with
dedicated ports and 2 GiB engine caches. Point PostgreSQL at `25432`, MariaDB at `23306`,
ArangoDB at `28529`, and MongoDB at `27018`. MongoDB is a single-node replica set because the
state-plus-history write must retain the same transaction boundary as the SQL ports. Use `_system`
for the isolated ArangoDB container or create a `remuxbench` database. Embedded files stay under
`.runtime/`.

## Result contract

Raw JSON is the source of truth. Each cell contains engine/version, record scale, concurrency,
operation count, trial number, p50/p95/p99/max, throughput, errors, and a `run_kind`. Each cell runs
at least 200 total measured operations even when `operations-per-user` is lower. Load results
include cardinality and storage checks; sampled reads retain returned row counts for cross-engine
validation. Query plans are retained per workload and scale. The Markdown report is generated
entirely from JSON. Every atomic cell combines relative median p95 and throughput by geometric
mean; each of the ten workloads contributes up to 10 points (100 total).

Projected billion-row values never contribute to the score or winner.

## Production-copy replay

The `snapshot_bench`, `server_replay`, and `realworld_report` binaries provide the higher-value
deployment estimate. They operate only on a private online backup under ignored `.runtime/`, never
on the live Remux database. `scripts/export_realworld.sql` exports the relevant entities;
the PostgreSQL and MariaDB import scripts load only dedicated benchmark databases. Cardinalities
must match before replay begins.

The checked-in [production replay report](reports/REALWORLD_RESULTS.md) publishes only aggregate
cardinalities and timings. The source snapshot, user names, media titles, IDs, and CSV exports are
ignored and must never be committed. It compares an optimized SQLite copy against exact-cardinality
PostgreSQL and MariaDB ports at 1, 10, and 100 clients, three trials, and 200 operations per cell.
This is a Rust query/response replay, not a claim that a database swap accelerates non-DB work such
as probing, provider calls, networking, or transcoding.

Long engine runs may be executed independently and combined without losing raw evidence:

```bash
cargo run --release -- merge \
  --inputs results/raw/server-engines.json results/raw/embedded-engines.json \
  --output results/raw/latest.json
```

When an engine occurs in more than one input, the later input replaces that engine's earlier
load, measurement, validation, and plan records. This makes corrected per-engine reruns composable.
