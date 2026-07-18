use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;

use crate::model::{BenchmarkRun, Counts, Projection, Workload, linear_log_projection};

#[derive(Clone, Debug)]
struct Cell {
    engine: String,
    records: u64,
    users: u32,
    workload: Workload,
    p95_ms: f64,
    throughput: f64,
    p95_relative_mad: f64,
}

#[derive(Clone, Debug)]
struct ScoredCell {
    cell: Cell,
    combined_efficiency: f64,
}

type ProfilePredicate = Box<dyn Fn(&Cell) -> bool>;

pub fn generate(run: &BenchmarkRun) -> Result<String> {
    let engines = engines(run);
    anyhow::ensure!(!engines.is_empty(), "run has no engines");
    let cells = median_cells(run);
    let scored = score_cells(&cells);
    let validation_mismatches = validation_mismatches(run);
    let errors = error_counts(run);
    let complete = completeness(run, &cells);

    let mut workload_scores = BTreeMap::<Workload, BTreeMap<String, f64>>::new();
    for workload in Workload::ALL {
        workload_scores.insert(
            workload,
            profile_scores(&scored, |c| c.workload == workload),
        );
    }
    let totals: BTreeMap<String, f64> = engines
        .iter()
        .map(|engine| {
            let total = Workload::ALL
                .iter()
                .filter_map(|workload| workload_scores[workload].get(engine))
                .map(|score| score / 10.0)
                .sum();
            (engine.clone(), total)
        })
        .collect();
    let mut ranking: Vec<_> = totals.iter().collect();
    ranking.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let score_is_decisive = !run.validations.is_empty()
        && validation_mismatches.is_empty()
        && errors.values().all(|count| *count == 0)
        && complete.values().all(|ok| *ok)
        && run.configuration.repetitions >= 3
        && run.configuration.record_scales.len() >= 3
        && [1, 10, 100]
            .iter()
            .all(|users| run.configuration.user_concurrency.contains(users));
    let winner = ranking
        .first()
        .map(|(engine, score)| ((*engine).clone(), **score));

    let mut out = String::new();
    out.push_str("# Remux DBMS benchmark: fairness-audited results\n\n");
    if let Some((engine, score)) = winner {
        let qualifier = if score_is_decisive {
            "decision-eligible"
        } else {
            "provisional; correctness/completeness gate is not satisfied"
        };
        out.push_str(&format!(
            "The balanced Remux performance leader is **{engine} ({score:.2}/100)** for this host and measured matrix. The result is **{qualifier}**, not a universal DBMS ranking.\n\n"
        ));
    }

    out.push_str("## What changed in the fairness audit\n\n");
    out.push_str("The previous scorecard is superseded. It hid scale/concurrency niches inside one geometric mean, used single trials in a fixed order, warmed only one client, and accidentally loaded PostgreSQL with about one relation per root while the other engines received about nineteen. This revision gives every engine identical logical cardinalities, deterministic ordering and limits, rotates workload/client order, warms every client, runs repeated trials, compares returned row counts, and scores medians at the atomic `(workload, records, users)` level.\n\n");
    out.push_str("The scoring formula has no hand-awarded points. For each atomic cell:\n\n");
    out.push_str("`latency efficiency = best median p95 / engine median p95`\n\n");
    out.push_str("`throughput efficiency = engine median ops/s / best median ops/s`\n\n");
    out.push_str("`cell efficiency = sqrt(latency efficiency × throughput efficiency)`\n\n");
    out.push_str("Each of the ten actual Remux workloads is worth 10 points. Its score is `10 × geometric mean(cell efficiency)` across every measured scale and concurrency, so tiny and large cases get equal representation within that workload. The total is the literal sum of the ten workload scores. Errors, missing trials, or cross-engine result-count mismatches are hard decision gates rather than subjective bonus/penalty points.\n\n");

    out.push_str("## Experimental boundary\n\n");
    out.push_str(&format!(
        "Captured `{}` with result schema v{}. Scales: `{:?}`; concurrent clients: `{:?}`; repetitions: {}; configured operations/client: {} (the runner raises each cell to at least 200 total measured operations); warmups/client: {}. One billion rows is projection-only.\n\n",
        run.host.captured_at,
        run.schema_version,
        run.configuration.record_scales,
        run.configuration.user_concurrency,
        run.configuration.repetitions,
        run.configuration.operations_per_user,
        run.configuration.warmup_operations
    ));
    for warning in &run.warnings {
        out.push_str(&format!("- {warning}\n"));
    }
    out.push('\n');

    out.push_str("## Ten-workload scorecard\n\n");
    table_header(&mut out, "Workload (10 points)", &engines);
    for workload in Workload::ALL {
        out.push_str(&format!("| {} |", workload));
        for engine in &engines {
            match workload_scores[&workload].get(engine) {
                Some(score) => out.push_str(&format!(" {:.3} |", score / 10.0)),
                None => out.push_str(" n/a |"),
            }
        }
        out.push('\n');
    }
    out.push_str("| **Total / 100** |");
    for engine in &engines {
        out.push_str(&format!(" **{:.2}** |", totals[engine]));
    }
    out.push_str("\n\nRanking:\n\n");
    for (index, (engine, score)) in ranking.iter().enumerate() {
        out.push_str(&format!(
            "{}. **{}** — {:.2}/100\n",
            index + 1,
            engine,
            score
        ));
    }

    out.push_str("\n## Where each engine wins\n\n");
    out.push_str("These views reuse the same per-cell efficiency formula but do not contribute extra points to the total. They expose the exact niche that the old aggregate concealed.\n\n");
    let max_records = run
        .configuration
        .record_scales
        .iter()
        .copied()
        .max()
        .unwrap_or(0);
    let max_users = run
        .configuration
        .user_concurrency
        .iter()
        .copied()
        .max()
        .unwrap_or(0);
    let profiles: [(&str, ProfilePredicate); 6] = [
        (
            "Small/local (≤10k rows, ≤10 clients)",
            Box::new(|c| c.records <= 10_000 && c.users <= 10),
        ),
        (
            "Single-client reads",
            Box::new(|c| c.users == 1 && c.workload != Workload::StateWrite),
        ),
        (
            "Largest measured scale",
            Box::new(move |c| c.records == max_records),
        ),
        (
            "Highest concurrency",
            Box::new(move |c| c.users == max_users),
        ),
        (
            "Read paths",
            Box::new(|c| c.workload != Workload::StateWrite),
        ),
        (
            "Transactional state write",
            Box::new(|c| c.workload == Workload::StateWrite),
        ),
    ];
    out.push_str(
        "| Profile | Winner | Score / 100 | Runner-up | Score / 100 |\n|---|---|---:|---|---:|\n",
    );
    for (name, predicate) in profiles {
        let scores = profile_scores(&scored, |c| predicate(c));
        let mut ordered: Vec<_> = scores.iter().collect();
        ordered.sort_by(|a, b| b.1.total_cmp(a.1).then_with(|| a.0.cmp(b.0)));
        let first = ordered.first();
        let second = ordered.get(1);
        out.push_str(&format!(
            "| {name} | {} | {} | {} | {} |\n",
            first.map(|p| p.0.as_str()).unwrap_or("n/a"),
            first
                .map(|p| format!("{:.2}", p.1))
                .unwrap_or_else(|| "n/a".into()),
            second.map(|p| p.0.as_str()).unwrap_or("n/a"),
            second
                .map(|p| format!("{:.2}", p.1))
                .unwrap_or_else(|| "n/a".into()),
        ));
    }

    let wins = cell_wins(&scored);
    out.push_str("\nAtomic-cell wins split ties equally:\n\n| Engine | Wins | Median p95 relative MAD |\n|---|---:|---:|\n");
    for engine in &engines {
        let stability = geometric_mean(
            cells
                .iter()
                .filter(|cell| &cell.engine == engine)
                .map(|cell| (cell.p95_relative_mad + 1e-9).max(1e-9)),
        )
        .unwrap_or(0.0);
        out.push_str(&format!(
            "| {engine} | {:.2} | {:.2}% |\n",
            wins.get(engine).copied().unwrap_or(0.0),
            stability * 100.0
        ));
    }

    out.push_str("\n## Correctness and completeness gate\n\n");
    out.push_str("| Engine | Measured errors | Complete atomic cells/trials |\n|---|---:|---|\n");
    for engine in &engines {
        out.push_str(&format!(
            "| {engine} | {} | {} |\n",
            errors.get(engine).copied().unwrap_or(0),
            if complete.get(engine).copied().unwrap_or(false) {
                "yes"
            } else {
                "no"
            }
        ));
    }
    if run.validations.is_empty() {
        out.push_str("\nCross-engine row-count validation was unavailable in this legacy result file; scores are not decision-eligible.\n");
    } else if validation_mismatches.is_empty() {
        out.push_str("\nAll sampled read queries returned identical row counts across engines. Ordering is also standardized in adapter source, but this count gate does not prove byte-for-byte payload identity.\n");
    } else {
        out.push_str(&format!(
            "\n**FAILED:** {} sampled query keys returned different row counts. Scores are provisional until resolved.\n",
            validation_mismatches.len()
        ));
        for mismatch in validation_mismatches.iter().take(20) {
            out.push_str(&format!("- `{mismatch}`\n"));
        }
    }

    out.push_str("\n## Load and storage, reported separately\n\n");
    out.push_str("Ingest and footprint are decision data, not query-latency categories. Throughput below uses all semantic entities (media + tags + relations + states + history + popularity), avoiding the old media-only denominator. Footprint per entity is shown at the largest measured scale, where fixed seed-state cardinalities distort it least.\n\n");
    out.push_str("| Engine | Records | Load seconds | Semantic entities/s | Storage | Bytes/entity | Counts M/T/R/S/H/P |\n|---|---:|---:|---:|---:|---:|---|\n");
    for load in &run.loads {
        let entities = total_entities(&load.counts);
        let bytes_entity = load.storage_bytes.map(|v| v as f64 / entities as f64);
        out.push_str(&format!(
            "| {} | {} | {:.3} | {:.0} | {} | {} | {}/{}/{}/{}/{}/{} |\n",
            load.engine,
            load.records,
            load.elapsed_s,
            entities as f64 / load.elapsed_s,
            load.storage_bytes
                .map(human_bytes)
                .unwrap_or_else(|| "n/a".into()),
            bytes_entity
                .map(|v| format!("{v:.1}"))
                .unwrap_or_else(|| "n/a".into()),
            load.counts.media,
            load.counts.tags,
            load.counts.relations,
            load.counts.states,
            load.counts.history,
            load.counts.popularity,
        ));
    }

    let projections = projections(run, 1_000_000_000);
    out.push_str("\n## Billion-row sensitivity projection\n\n");
    out.push_str("Each scale contributes the median trial p95 before fitting in log-log space. R² measures in-sample fit, not confidence nine or more index/cache transitions away; projections never affect scores.\n\n| Engine | Workload | Users | Projected p95 | R² |\n|---|---|---:|---:|---:|\n");
    for p in projections {
        out.push_str(&format!(
            "| {} | {} | {} | {:.3} ms | {:.3} |\n",
            p.engine, p.workload, p.users, p.projected_p95_ms, p.r_squared
        ));
    }

    out.push_str("\n## Engine and index interpretation\n\n");
    out.push_str("- **SQLite** is expected to be formidable for small, local, single-process reads and light writes: it removes a network hop and has little server machinery. WAL allows readers alongside a writer, but write serialization remains the boundary to test under concurrency.\n");
    out.push_str("- **PostgreSQL** fits Remux's relational joins and concurrent transactional state. The port uses UUID/JSONB, partial and covering B-trees, and BRIN only for append-time access where selectivity supports it.\n");
    out.push_str("- **MariaDB** is tested with compact `BINARY(16)` identifiers, generated searchable/sortable columns, and InnoDB composites. Buffer-pool parity matters materially.\n");
    out.push_str("- **MongoDB** is tested as documents plus relation/history collections. Compound indexes follow equality fields before sort fields, and state plus history uses a multi-document transaction; the benchmark therefore requires a replica set rather than weakening semantics on a standalone server.\n");
    out.push_str("- **ArangoDB** embeds tags and models relations as edges, with persistent indexes covering equality and sort fields. That can win graph-shaped reads, while multi-model operations and deployment complexity remain part of the production trade.\n");
    out.push_str("- **DuckDB** is an analytical control. The adapter uses cloned connections to one shared embedded database so concurrent clients are real rather than mutex-serialized. Its OLAP-oriented planning and single-process deployment model still differ materially from an OLTP server.\n\n");
    out.push_str("Checked-in definitions: `schemas/postgres.sql`, `schemas/mariadb.sql`, `schemas/sqlite.sql`, `schemas/duckdb.sql`, `schemas/arango-indexes.json`, and `schemas/mongodb-indexes.json`. Plans are retained in raw JSON. Design references: [PostgreSQL indexes](https://www.postgresql.org/docs/current/indexes.html), [MariaDB InnoDB buffer pool](https://mariadb.com/docs/server/server-usage/storage-engines/innodb/innodb-system-variables#innodb_buffer_pool_size), [MongoDB compound index field order](https://www.mongodb.com/docs/manual/tutorial/equality-sort-range-guideline/), [MongoDB transactions](https://www.mongodb.com/docs/manual/core/transactions/), [ArangoDB index basics](https://docs.arango.ai/arangodb/3.12/indexes-and-search/indexing/basics/), [SQLite WAL](https://www.sqlite.org/wal.html), and [SQLite query planning](https://www.sqlite.org/queryplanner.html).\n\n");
    out.push_str("## Decision rule\n\n");
    out.push_str("Treat the top score as a winner only when every engine has all expected trials, zero errors, matching validation counts, intended index plans, and isolated equal-resource server configuration. For deployment, the production-snapshot Rust query replay matters more than synthetic rank, but it is not a full Remux HTTP-server benchmark. Combined with the small production request-telemetry sample, it bounds plausible database gains and prevents claiming that a DB swap improves transcoding, metadata-provider calls, or other dominant non-DB work.\n");
    Ok(out)
}

fn engines(run: &BenchmarkRun) -> Vec<String> {
    run.configuration
        .engines
        .iter()
        .cloned()
        .chain(run.measurements.iter().map(|m| m.engine.clone()))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn median_cells(run: &BenchmarkRun) -> Vec<Cell> {
    let mut grouped = BTreeMap::<(String, u64, u32, Workload), Vec<_>>::new();
    for measurement in &run.measurements {
        grouped
            .entry((
                measurement.engine.clone(),
                measurement.records,
                measurement.users,
                measurement.workload,
            ))
            .or_default()
            .push(measurement);
    }
    grouped
        .into_iter()
        .filter_map(|((engine, records, users, workload), trials)| {
            if trials.len() != run.configuration.repetitions as usize
                || trials.iter().any(|m| {
                    m.errors > 0
                        || m.successful_operations == 0
                        || !m.p95_ms.is_finite()
                        || !m.throughput_ops_s.is_finite()
                })
            {
                return None;
            }
            let p95_values: Vec<_> = trials.iter().map(|m| m.p95_ms).collect();
            let p95 = median(&p95_values)?;
            let mad = median(
                &p95_values
                    .iter()
                    .map(|value| (value - p95).abs())
                    .collect::<Vec<_>>(),
            )?;
            Some(Cell {
                engine,
                records,
                users,
                workload,
                p95_ms: p95,
                throughput: median(
                    &trials
                        .iter()
                        .map(|m| m.throughput_ops_s)
                        .collect::<Vec<_>>(),
                )?,
                p95_relative_mad: if p95 > 0.0 { mad / p95 } else { 0.0 },
            })
        })
        .collect()
}

fn score_cells(cells: &[Cell]) -> Vec<ScoredCell> {
    let mut best = BTreeMap::<(u64, u32, Workload), (f64, f64)>::new();
    for cell in cells {
        let entry = best
            .entry((cell.records, cell.users, cell.workload))
            .or_insert((f64::INFINITY, 0.0));
        entry.0 = entry.0.min(cell.p95_ms);
        entry.1 = entry.1.max(cell.throughput);
    }
    cells
        .iter()
        .filter_map(|cell| {
            let (best_p95, best_throughput) = best[&(cell.records, cell.users, cell.workload)];
            if best_p95 <= 0.0 || best_throughput <= 0.0 {
                return None;
            }
            let latency = (best_p95 / cell.p95_ms).clamp(0.0, 1.0);
            let throughput = (cell.throughput / best_throughput).clamp(0.0, 1.0);
            Some(ScoredCell {
                cell: cell.clone(),
                combined_efficiency: (latency * throughput).sqrt(),
            })
        })
        .collect()
}

fn profile_scores(
    cells: &[ScoredCell],
    predicate: impl Fn(&Cell) -> bool,
) -> BTreeMap<String, f64> {
    let mut grouped = BTreeMap::<String, Vec<f64>>::new();
    for scored in cells.iter().filter(|item| predicate(&item.cell)) {
        grouped
            .entry(scored.cell.engine.clone())
            .or_default()
            .push(scored.combined_efficiency);
    }
    grouped
        .into_iter()
        .filter_map(|(engine, values)| {
            geometric_mean(values.into_iter()).map(|value| (engine, value * 100.0))
        })
        .collect()
}

fn cell_wins(cells: &[ScoredCell]) -> BTreeMap<String, f64> {
    let mut grouped = BTreeMap::<(u64, u32, Workload), Vec<&ScoredCell>>::new();
    for cell in cells {
        grouped
            .entry((cell.cell.records, cell.cell.users, cell.cell.workload))
            .or_default()
            .push(cell);
    }
    let mut wins = BTreeMap::new();
    for candidates in grouped.values() {
        let best = candidates
            .iter()
            .map(|item| item.combined_efficiency)
            .fold(f64::NEG_INFINITY, f64::max);
        let winners: Vec<_> = candidates
            .iter()
            .filter(|item| (item.combined_efficiency - best).abs() <= 1e-12)
            .collect();
        let share = 1.0 / winners.len() as f64;
        for winner in winners {
            *wins.entry(winner.cell.engine.clone()).or_default() += share;
        }
    }
    wins
}

fn validation_mismatches(run: &BenchmarkRun) -> Vec<String> {
    let expected_engines = engines(run).len();
    let mut grouped = BTreeMap::<(u64, Workload, u64, u32), BTreeMap<String, u64>>::new();
    for item in &run.validations {
        grouped
            .entry((item.records, item.workload, item.seed, item.user_index))
            .or_default()
            .insert(item.engine.clone(), item.rows);
    }
    grouped
        .into_iter()
        .filter_map(|((records, workload, seed, user), values)| {
            let distinct: BTreeSet<_> = values.values().collect();
            (distinct.len() > 1 || values.len() != expected_engines).then(|| {
                format!("records={records} workload={workload} seed={seed} user={user}: {values:?}")
            })
        })
        .collect()
}

fn completeness(run: &BenchmarkRun, cells: &[Cell]) -> BTreeMap<String, bool> {
    let expected = run.configuration.record_scales.len()
        * run.configuration.user_concurrency.len()
        * Workload::ALL.len();
    engines(run)
        .into_iter()
        .map(|engine| {
            let actual = cells.iter().filter(|cell| cell.engine == engine).count();
            (engine, actual == expected)
        })
        .collect()
}

fn error_counts(run: &BenchmarkRun) -> BTreeMap<String, u64> {
    let mut errors = BTreeMap::new();
    for item in &run.measurements {
        *errors.entry(item.engine.clone()).or_default() += item.errors;
    }
    errors
}

pub fn projections(run: &BenchmarkRun, target: u64) -> Vec<Projection> {
    let cells = median_cells(run);
    let mut grouped = BTreeMap::<(String, Workload, u32), Vec<(u64, f64)>>::new();
    for cell in cells {
        grouped
            .entry((cell.engine, cell.workload, cell.users))
            .or_default()
            .push((cell.records, cell.p95_ms));
    }
    let mut out = Vec::new();
    for ((engine, workload, users), mut samples) in grouped {
        samples.sort_by_key(|point| point.0);
        if let Ok((value, r_squared)) = linear_log_projection(&samples, target) {
            out.push(Projection {
                engine,
                workload,
                users,
                target_records: target,
                projected_p95_ms: value,
                r_squared,
                run_kind: "projected".into(),
            });
        }
    }
    out
}

fn median(values: &[f64]) -> Option<f64> {
    let mut values: Vec<_> = values
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .collect();
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    Some(if values.len() % 2 == 0 {
        (values[middle - 1] + values[middle]) / 2.0
    } else {
        values[middle]
    })
}

fn geometric_mean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let values: Vec<_> = values
        .filter(|value| value.is_finite() && *value > 0.0)
        .collect();
    (!values.is_empty())
        .then(|| (values.iter().map(|value| value.ln()).sum::<f64>() / values.len() as f64).exp())
}

fn total_entities(counts: &Counts) -> u64 {
    counts.media
        + counts.tags
        + counts.relations
        + counts.states
        + counts.history
        + counts.popularity
}

fn table_header(out: &mut String, first: &str, engines: &[String]) {
    out.push_str(&format!("| {first} |"));
    for engine in engines {
        out.push_str(&format!(" {engine} |"));
    }
    out.push_str("\n|---|");
    for _ in engines {
        out.push_str("---:|");
    }
    out.push('\n');
}

fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    format!("{value:.2} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::median;

    #[test]
    fn median_handles_odd_and_even_trials() {
        assert_eq!(median(&[9.0, 1.0, 5.0]), Some(5.0));
        assert_eq!(median(&[4.0, 2.0]), Some(3.0));
    }
}
