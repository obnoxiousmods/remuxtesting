# remuxtesting

Rust A/B benchmark suite for choosing a database backend for Remux. It ports the high-value
query shapes from `/home/s/remux-server-wip/crates/remux-server/src/db` to PostgreSQL,
MariaDB, ArangoDB, SQLite, and DuckDB, validates fixture cardinalities, captures query plans,
and scores every engine in ten equally weighted categories.

This repository deliberately distinguishes three things:

- **Measured:** 10, 1,000, 10,000, and 1,000,000 media records at 1, 10, and 100 concurrent clients.
- **Projected:** 1,000,000,000 records, fitted from measured p95 latency curves and clearly labeled.
- **Not claimed:** production readiness based on a short synthetic benchmark. The report lists the
  long-running, recovery, replication, and production-cardinality tests still required.

The driver is Rust. SQL engines use SQLx, ArangoDB uses async HTTP/AQL, and DuckDB uses its native
Rust library. This keeps client/runtime effects close to the Remux implementation instead of
benchmarking through a Python abstraction.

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
  --engines sqlite,postgres,mariadb,arangodb,duckdb \
  --scales 10,1000,10000,1000000 \
  --users 1,10,100 \
  --operations-per-user 10 \
  --output results/raw/latest.json

cargo run --release -- report \
  --input results/raw/latest.json \
  --output reports/RESULTS.md
```

For an isolated reproducible lab, `docker compose up -d` starts all three server databases with
dedicated ports. Point PostgreSQL at port `25432`, MariaDB at `23306`, and ArangoDB at `28529`
using the credentials in `compose.yaml`; use `_system` for that isolated ArangoDB container or
create a `remuxbench` database before running. The embedded engines write under `.runtime/`.

## Result contract

Raw JSON is the source of truth. Each cell contains engine/version, record scale, concurrency,
operation count, p50/p95/p99/max, throughput, errors, and a `run_kind`. Each cell runs at least
100 total measured operations even when `operations-per-user` is lower. Load results include
cardinality and storage checks. Query plans are retained per workload and scale. The Markdown
report is generated entirely from that JSON and assigns ten relative 0–10 scores (100 total).

Projected billion-row values never contribute to the score or winner.

Long engine runs may be executed independently and combined without losing raw evidence:

```bash
cargo run --release -- merge \
  --inputs results/raw/server-engines.json results/raw/embedded-engines.json \
  --output results/raw/latest.json
```

When an engine occurs in more than one input, the later input replaces that engine's earlier
load, measurement, and plan records. This makes corrected per-engine reruns composable.
