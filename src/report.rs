use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use crate::model::{BenchmarkRun, Projection, Workload, linear_log_projection};

#[derive(Clone, Copy)]
enum Direction {
    Lower,
    Higher,
}
struct Category {
    name: &'static str,
    direction: Direction,
    extractor: fn(&BenchmarkRun, &str) -> Option<f64>,
}

const CATEGORIES: [Category; 10] = [
    Category {
        name: "Point reads",
        direction: Direction::Lower,
        extractor: |r, e| latency(r, e, &[Workload::PointLookup]),
    },
    Category {
        name: "Browse and filtering",
        direction: Direction::Lower,
        extractor: |r, e| latency(r, e, &[Workload::LibraryBrowse, Workload::TagFilter]),
    },
    Category {
        name: "Prefix search",
        direction: Direction::Lower,
        extractor: |r, e| latency(r, e, &[Workload::PrefixSearch]),
    },
    Category {
        name: "Relations and hierarchy",
        direction: Direction::Lower,
        extractor: |r, e| {
            latency(
                r,
                e,
                &[Workload::RelationNeighbors, Workload::HierarchyChildren],
            )
        },
    },
    Category {
        name: "Per-user state and history",
        direction: Direction::Lower,
        extractor: |r, e| latency(r, e, &[Workload::ContinueWatching, Workload::WatchHistory]),
    },
    Category {
        name: "Popularity ranking",
        direction: Direction::Lower,
        extractor: |r, e| latency(r, e, &[Workload::PopularityTop]),
    },
    Category {
        name: "Transactional writes",
        direction: Direction::Lower,
        extractor: |r, e| latency(r, e, &[Workload::StateWrite]),
    },
    Category {
        name: "100-user throughput",
        direction: Direction::Higher,
        extractor: high_concurrency_throughput,
    },
    Category {
        name: "Bulk ingest",
        direction: Direction::Higher,
        extractor: ingest_rate,
    },
    Category {
        name: "Storage efficiency",
        direction: Direction::Lower,
        extractor: bytes_per_record,
    },
];

pub fn generate(run: &BenchmarkRun) -> Result<String> {
    let engines: Vec<String> = run
        .configuration
        .engines
        .iter()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    anyhow::ensure!(!engines.is_empty(), "run has no engines");
    let mut category_scores: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    let mut category_values: BTreeMap<String, BTreeMap<String, f64>> = BTreeMap::new();
    for category in &CATEGORIES {
        let values: BTreeMap<String, f64> = engines
            .iter()
            .filter_map(|e| (category.extractor)(run, e).map(|v| (e.clone(), v)))
            .collect();
        if values.is_empty() {
            continue;
        }
        let best = match category.direction {
            Direction::Lower => values.values().copied().fold(f64::INFINITY, f64::min),
            Direction::Higher => values.values().copied().fold(f64::NEG_INFINITY, f64::max),
        };
        let scores = values
            .iter()
            .map(|(engine, value)| {
                let relative = match category.direction {
                    Direction::Lower => best / value,
                    Direction::Higher => value / best,
                };
                (engine.clone(), (relative * 10.0).clamp(0.0, 10.0))
            })
            .collect();
        category_values.insert(category.name.into(), values);
        category_scores.insert(category.name.into(), scores);
    }
    let mut totals: BTreeMap<String, f64> = engines.iter().map(|e| (e.clone(), 0.0)).collect();
    for scores in category_scores.values() {
        for (engine, score) in scores {
            *totals.entry(engine.clone()).or_default() += score;
        }
    }
    let winner = totals
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map(|(e, s)| (e.clone(), *s))
        .unwrap();
    let projections = projections(run, 1_000_000_000);
    let mut out = String::new();
    out.push_str("# Remux DBMS benchmark report\n\n");
    out.push_str(&format!("Benchmark sessions began on {} using result schema v{}. The measured winner is **{} ({:.1}/100)** for this host, dataset, configuration, and workload mix. This is not a universal DBMS ranking.\n\n",run.host.captured_at,run.schema_version,winner.0,winner.1));
    out.push_str("## Experimental boundary\n\n");
    out.push_str(&format!("Measured record scales: `{:?}`. Measured client concurrency: `{:?}`. Every measured cell runs at least 100 total operations and at least {} operations per client after {} warmups. The 1,000,000,000-row values below are log-linear projections, not executed tests. The raw JSON retains engine versions, p50/p95/p99/max latency, throughput, errors, counts, storage, query plans, and the host fingerprint.\n\n",run.configuration.record_scales,run.configuration.user_concurrency,run.configuration.operations_per_user,run.configuration.warmup_operations));
    for warning in &run.warnings {
        out.push_str(&format!("- {warning}\n"));
    }
    out.push('\n');
    out.push_str("## Ten-category scorecard\n\nAll categories are equally weighted at 10 points. Latency categories use the geometric mean of measured p95 latency; throughput uses the maximum-concurrency cells; ingest and storage use all measured scales. Storage is live allocated engine pages after checkpointing, excluding reusable free pages. A best-in-category result receives 10, and other scores are proportional to the best observed value.\n\n");
    out.push_str("| Category |");
    for e in &engines {
        out.push_str(&format!(" {e} |"));
    }
    out.push('\n');
    out.push_str("|---|");
    for _ in &engines {
        out.push_str("---:|");
    }
    out.push('\n');
    for category in &CATEGORIES {
        out.push_str(&format!("| {} |", category.name));
        for e in &engines {
            let score = category_scores.get(category.name).and_then(|m| m.get(e));
            let value = category_values.get(category.name).and_then(|m| m.get(e));
            match (score, value) {
                (Some(s), Some(v)) => out.push_str(&format!(
                    " {:.2} ({}) |",
                    s,
                    format_value(category.name, *v)
                )),
                _ => out.push_str(" n/a |"),
            }
        }
        out.push('\n');
    }
    out.push_str("| **Total / 100** |");
    for e in &engines {
        out.push_str(&format!(" **{:.2}** |", totals[e]));
    }
    out.push_str("\n\n");
    out.push_str("Ranking:\n\n");
    let mut ranking: Vec<_> = totals.iter().collect();
    ranking.sort_by(|a, b| b.1.total_cmp(a.1));
    for (index, (engine, total)) in ranking.iter().enumerate() {
        out.push_str(&format!(
            "{}. **{}** — {:.2}/100\n",
            index + 1,
            engine,
            total
        ));
    }
    out.push('\n');
    out.push_str("## Measured load and footprint\n\n| Engine | Records | Load seconds | Records/s | Storage | Media/tags/relations/state/history/popularity |\n|---|---:|---:|---:|---:|---|\n");
    for l in &run.loads {
        out.push_str(&format!(
            "| {} | {} | {:.3} | {:.0} | {} | {}/{}/{}/{}/{}/{} |\n",
            l.engine,
            l.records,
            l.elapsed_s,
            l.records_s,
            l.storage_bytes
                .map(human_bytes)
                .unwrap_or_else(|| "n/a".into()),
            l.counts.media,
            l.counts.tags,
            l.counts.relations,
            l.counts.states,
            l.counts.history,
            l.counts.popularity
        ));
    }
    out.push('\n');
    out.push_str("## Billion-record projection\n\nThese figures extrapolate measured p95 curves in log-log space. R² describes fit to the available points, not confidence at one billion rows. Cache transitions, planner changes, index depth, compaction, vacuum, checkpointing, and distribution can invalidate the curve. No projected value contributes to the winner.\n\n| Engine | Workload | Users | Projected p95 | R² |\n|---|---|---:|---:|---:|\n");
    for p in &projections {
        out.push_str(&format!(
            "| {} | {} | {} | {:.3} ms | {:.3} |\n",
            p.engine, p.workload, p.users, p.projected_p95_ms, p.r_squared
        ));
    }
    out.push('\n');
    out.push_str("## Engine interpretation\n\n");
    out.push_str("- **PostgreSQL** is the primary scale-out candidate for Remux's relational, join-heavy, concurrent OLTP workload. The port uses UUID/JSONB, partial and covering B-trees, a BRIN append-time index, and statistics-driven planning. Partition `watch_history` by time only when its size and retention pattern justify it; PostgreSQL explicitly warns that partitioning has planning and operational tradeoffs.\n");
    out.push_str("- **MariaDB** is a credible relational alternative. The port uses compact `BINARY(16)` keys, generated columns for case-folded title and available date, and InnoDB covering composites. Its score is configuration-sensitive, especially buffer-pool size.\n");
    out.push_str("- **SQLite** remains the strongest low-operations single-host option and the least disruptive Remux migration path. WAL lets reads coexist with a writer, but SQLite still has one writer at a time; 100-client write pressure is the important boundary.\n");
    out.push_str("- **ArangoDB** maps relations naturally to edge collections and uses vertex-centric persistent indexes. Embedded tag arrays eliminate a join, but duplicating SQL semantics and multi-collection transaction behavior raises porting and operational risk.\n");
    out.push_str("- **DuckDB** is included to test the analytical alternative. It is valuable for offline popularity/recommendation analytics, but the embedded adapter serializes access and it should not replace an OLTP store for multi-user playback state. A dual-store architecture is a separate design requiring CDC/refresh testing.\n\n");
    out.push_str("## Functionality and index audit\n\nThe benchmark ports the source shapes for point lookup, library filters and date sorting, case-insensitive prefix search, tags, directed media relations, parent hierarchy, continue-watching state, append-only history, popularity ordering, and transactional state writes. Each schema is checked into `schemas/`; Arango AQL lives in `src/adapters/arango.rs`. Query plans are embedded in the raw JSON so an apparent win can be rejected if it came from a scan, stale statistics, or failed operations.\n\n");
    out.push_str("Index design follows the engines' own guidance: [PostgreSQL indexes](https://www.postgresql.org/docs/current/indexes.html), [PostgreSQL partitioning](https://www.postgresql.org/docs/current/ddl-partitioning.html), [ArangoDB index basics](https://docs.arango.ai/arangodb/3.12/indexes-and-search/indexing/basics/), [ArangoDB traversal indexes](https://docs.arango.ai/arangodb/3.12/aql/graph-queries/traversals/), [SQLite WAL concurrency](https://www.sqlite.org/wal.html), and [SQLite query planning](https://www.sqlite.org/queryplanner.html).\n\n");
    out.push_str("## Decision rule\n\nUse the winner above only if correctness counts match, errors are zero, query plans use the intended indexes, and repeated isolated runs preserve the ranking. For a production decision, rerun on dedicated storage with production cardinalities and read/write ratios, cold and warm caches, realistic payload widths, crash/recovery tests, backup/restore timings, replica/failover tests, and at least 30-minute steady-state workloads.\n");
    Ok(out)
}

pub fn projections(run: &BenchmarkRun, target: u64) -> Vec<Projection> {
    let mut grouped: BTreeMap<(String, Workload, u32), Vec<(u64, f64)>> = BTreeMap::new();
    for m in &run.measurements {
        if m.run_kind == "measured" && m.errors == 0 && m.p95_ms > 0.0 {
            grouped
                .entry((m.engine.clone(), m.workload, m.users))
                .or_default()
                .push((m.records, m.p95_ms));
        }
    }
    let mut out = Vec::new();
    for ((engine, workload, users), mut samples) in grouped {
        samples.sort_by_key(|p| p.0);
        samples.dedup_by_key(|p| p.0);
        if let Ok((value, r2)) = linear_log_projection(&samples, target) {
            out.push(Projection {
                engine,
                workload,
                users,
                target_records: target,
                projected_p95_ms: value,
                r_squared: r2,
                run_kind: "projected".into(),
            });
        }
    }
    out
}

fn latency(run: &BenchmarkRun, engine: &str, workloads: &[Workload]) -> Option<f64> {
    geometric_mean(
        run.measurements
            .iter()
            .filter(|m| m.engine == engine && m.errors == 0 && workloads.contains(&m.workload))
            .map(|m| m.p95_ms),
    )
}
fn high_concurrency_throughput(run: &BenchmarkRun, engine: &str) -> Option<f64> {
    let max_users = *run.configuration.user_concurrency.iter().max()?;
    geometric_mean(
        run.measurements
            .iter()
            .filter(|m| m.engine == engine && m.users == max_users && m.errors == 0)
            .map(|m| m.throughput_ops_s),
    )
}
fn ingest_rate(run: &BenchmarkRun, engine: &str) -> Option<f64> {
    geometric_mean(
        run.loads
            .iter()
            .filter(|l| l.engine == engine)
            .map(|l| l.records_s),
    )
}
fn bytes_per_record(run: &BenchmarkRun, engine: &str) -> Option<f64> {
    geometric_mean(
        run.loads
            .iter()
            .filter(|l| l.engine == engine)
            .filter_map(|l| l.storage_bytes.map(|s| s as f64 / l.records as f64)),
    )
}
fn geometric_mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let values: Vec<f64> = values.filter(|v| v.is_finite() && *v > 0.0).collect();
    if values.is_empty() {
        None
    } else {
        Some((values.iter().map(|v| v.ln()).sum::<f64>() / values.len() as f64).exp())
    }
}
fn format_value(category: &str, value: f64) -> String {
    match category {
        "100-user throughput" | "Bulk ingest" => format!("{value:.0} ops/s"),
        "Storage efficiency" => format!("{value:.0} B/record"),
        _ => format!("{value:.3} ms"),
    }
}
fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.2} {}", UNITS[i])
}
