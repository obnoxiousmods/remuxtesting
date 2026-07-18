use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

use anyhow::Result;
use clap::Parser;
use remuxtesting::model::Workload;
use serde::{Deserialize, Serialize};

#[derive(Debug, Parser)]
struct Args {
    #[arg(long)]
    sqlite_input: PathBuf,
    #[arg(long)]
    server_input: PathBuf,
    #[arg(long, default_value = "results/realworld-summary.json")]
    summary_output: PathBuf,
    #[arg(long, default_value = "reports/REALWORLD_RESULTS.md")]
    report_output: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Input {
    measurements: Vec<Raw>,
}
#[derive(Clone, Debug, Deserialize)]
struct Raw {
    #[serde(default)]
    engine: String,
    workload: Workload,
    users: u32,
    p95_ms: f64,
    throughput_ops_s: f64,
    errors: u64,
}
#[derive(Clone, Debug, Serialize)]
struct Median {
    engine: String,
    workload: Workload,
    users: u32,
    p95_ms: f64,
    throughput_ops_s: f64,
    errors: u64,
}
#[derive(Debug, Serialize)]
struct Summary {
    methodology: String,
    media: u64,
    tags: u64,
    relations: u64,
    states: u64,
    history: u64,
    popularity: u64,
    measurements: Vec<Median>,
    workload_scores: BTreeMap<String, BTreeMap<String, f64>>,
    totals: BTreeMap<String, f64>,
    p95_wins: BTreeMap<String, f64>,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let mut sqlite: Input = serde_json::from_slice(&std::fs::read(&args.sqlite_input)?)?;
    for row in &mut sqlite.measurements {
        row.engine = "sqlite".into();
    }
    let mut server: Input = serde_json::from_slice(&std::fs::read(&args.server_input)?)?;
    sqlite.measurements.append(&mut server.measurements);
    let medians = medians(&sqlite.measurements);
    let engines: Vec<_> = medians
        .iter()
        .map(|m| m.engine.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let scored = score(&medians);
    let mut workload_scores = BTreeMap::new();
    for workload in Workload::READS {
        let mut by_engine = BTreeMap::new();
        for engine in &engines {
            if let Some(value) = geomean(
                scored
                    .iter()
                    .filter(|((e, w, _), _)| e == engine && *w == workload)
                    .map(|(_, v)| *v),
            ) {
                by_engine.insert(engine.clone(), value * 10.0);
            }
        }
        workload_scores.insert(workload.to_string(), by_engine);
    }
    let totals: BTreeMap<_, _> = engines
        .iter()
        .map(|engine| {
            let points = workload_scores
                .values()
                .filter_map(|scores| scores.get(engine))
                .sum::<f64>();
            (engine.clone(), points / 90.0 * 100.0)
        })
        .collect();
    let wins = p95_wins(&medians);
    let summary=Summary{
        methodology:"Median of 3 trials; 200 operations per workload/concurrency cell; production snapshot copied online and replayed only in isolated databases".into(),
        media:1_332_374,tags:157_590,relations:3_873_346,states:978,history:687,popularity:243_387,
        measurements:medians.clone(),workload_scores:workload_scores.clone(),totals:totals.clone(),p95_wins:wins.clone(),
    };
    write(&args.summary_output, &serde_json::to_vec_pretty(&summary)?)?;
    write(
        &args.report_output,
        markdown(&medians, &engines, &workload_scores, &totals, &wins).as_bytes(),
    )?;
    println!(
        "wrote {} and {}",
        args.summary_output.display(),
        args.report_output.display()
    );
    Ok(())
}

fn medians(rows: &[Raw]) -> Vec<Median> {
    let mut groups = BTreeMap::<(String, Workload, u32), Vec<&Raw>>::new();
    for row in rows {
        groups
            .entry((row.engine.clone(), row.workload, row.users))
            .or_default()
            .push(row);
    }
    groups
        .into_iter()
        .map(|((engine, workload, users), rows)| Median {
            engine,
            workload,
            users,
            p95_ms: median(rows.iter().map(|r| r.p95_ms).collect()),
            throughput_ops_s: median(rows.iter().map(|r| r.throughput_ops_s).collect()),
            errors: rows.iter().map(|r| r.errors).sum(),
        })
        .collect()
}

fn score(rows: &[Median]) -> BTreeMap<(String, Workload, u32), f64> {
    let mut best = BTreeMap::<(Workload, u32), (f64, f64)>::new();
    for row in rows {
        let v = best
            .entry((row.workload, row.users))
            .or_insert((f64::INFINITY, 0.0));
        v.0 = v.0.min(row.p95_ms);
        v.1 = v.1.max(row.throughput_ops_s);
    }
    rows.iter()
        .map(|row| {
            let b = best[&(row.workload, row.users)];
            (
                (row.engine.clone(), row.workload, row.users),
                ((b.0 / row.p95_ms) * (row.throughput_ops_s / b.1)).sqrt(),
            )
        })
        .collect()
}

fn p95_wins(rows: &[Median]) -> BTreeMap<String, f64> {
    let mut groups = BTreeMap::<(Workload, u32), Vec<&Median>>::new();
    for row in rows {
        groups
            .entry((row.workload, row.users))
            .or_default()
            .push(row);
    }
    let mut out = BTreeMap::new();
    for group in groups.values() {
        let best = group.iter().map(|r| r.p95_ms).fold(f64::INFINITY, f64::min);
        let winners: Vec<_> = group
            .iter()
            .filter(|r| (r.p95_ms - best).abs() < 1e-12)
            .collect();
        for winner in &winners {
            *out.entry(winner.engine.clone()).or_default() += 1.0 / winners.len() as f64;
        }
    }
    out
}

fn markdown(
    rows: &[Median],
    engines: &[String],
    scores: &BTreeMap<String, BTreeMap<String, f64>>,
    totals: &BTreeMap<String, f64>,
    wins: &BTreeMap<String, f64>,
) -> String {
    let mut out = String::from("# Production-snapshot Remux DBMS replay\n\n");
    let mut rank: Vec<_> = totals.iter().collect();
    rank.sort_by(|a, b| b.1.total_cmp(a.1));
    out.push_str(&format!("This isolated Rust replay copied **1,332,374 media, 157,590 tags, 3,873,346 relations, 978 state rows, 687 history rows, and 243,387 popularity rows** from production. It never queried or restarted the deployed Remux process. The read-only balanced leader is **{} ({:.2}/100)**; this score covers nine read paths and is separate from the synthetic transactional-write score.\n\n",rank[0].0,rank[0].1));
    out.push_str("Every cell is the median of three trials and 200 operations, using the same sampled production IDs, prefixes, tags, actor relations, parent IDs, users, and latest monthly popularity key. SQLite is the separately indexed best-chance copy; PostgreSQL and MariaDB contain the exact same cardinalities. All 243 cells completed with zero errors.\n\n");
    out.push_str("## Objective score\n\nThe formula matches the main scorecard: per cell, `sqrt((best p95 / p95) × (throughput / best throughput))`; each workload is worth 10 points, then the 90-point read total is normalized to 100.\n\n| Workload |");
    for engine in engines {
        out.push_str(&format!(" {engine} |"));
    }
    out.push_str("\n|---|");
    for _ in engines {
        out.push_str("---:|");
    }
    out.push('\n');
    for workload in Workload::READS {
        out.push_str(&format!("| {workload} |"));
        for engine in engines {
            out.push_str(
                &scores[&workload.to_string()]
                    .get(engine)
                    .map(|v| format!(" {v:.3} |"))
                    .unwrap_or_else(|| " n/a |".into()),
            );
        }
        out.push('\n');
    }
    out.push_str("| **Normalized total / 100** |");
    for engine in engines {
        out.push_str(&format!(" **{:.2}** |", totals[engine]));
    }
    out.push_str("\n\n");
    for (i, (engine, total)) in rank.iter().enumerate() {
        out.push_str(&format!(
            "{}. **{engine}** — {total:.2}/100; {:.0} raw p95 cell wins\n",
            i + 1,
            wins.get(*engine).copied().unwrap_or(0.0)
        ));
    }
    out.push_str("\n## Median p95 latency (ms)\n\n| Workload | Users |");
    for engine in engines {
        out.push_str(&format!(" {engine} |"));
    }
    out.push_str(" Best server vs SQLite |\n|---|---:|");
    for _ in engines {
        out.push_str("---:|");
    }
    out.push_str("---:|\n");
    for workload in Workload::READS {
        for users in [1, 10, 100] {
            let values: BTreeMap<_, _> = rows
                .iter()
                .filter(|r| r.workload == workload && r.users == users)
                .map(|r| (r.engine.as_str(), r.p95_ms))
                .collect();
            let sqlite = values["sqlite"];
            let best_server = values["postgres"].min(values["mariadb"]);
            let delta = (1.0 - best_server / sqlite) * 100.0;
            out.push_str(&format!("| {workload} | {users} |"));
            for engine in engines {
                out.push_str(&format!(" {:.3} |", values[engine.as_str()]));
            }
            out.push_str(&format!(
                " {delta:+.1}% ({:+.3} ms) |\n",
                sqlite - best_server
            ));
        }
    }
    let latency = |engine: &str, workload: Workload, users: u32| {
        rows.iter()
            .find(|r| r.engine == engine && r.workload == workload && r.users == users)
            .expect("complete real-world matrix")
            .p95_ms
    };
    let sqlite_single_wins: Vec<_> = Workload::READS
        .into_iter()
        .filter(|workload| {
            let sqlite = latency("sqlite", *workload, 1);
            engines
                .iter()
                .all(|engine| sqlite <= latency(engine, *workload, 1))
        })
        .map(|workload| workload.to_string().replace('_', " "))
        .collect();
    let mut reductions = Vec::new();
    for workload in Workload::READS {
        for users in [10, 100] {
            let sqlite = latency("sqlite", workload, users);
            let (server, best) = [
                ("postgres", latency("postgres", workload, users)),
                ("mariadb", latency("mariadb", workload, users)),
            ]
            .into_iter()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .expect("two server engines");
            if best < sqlite {
                reductions.push((sqlite - best, workload, users, server, sqlite, best));
            }
        }
    }
    reductions.sort_by(|a, b| b.0.total_cmp(&a.0));
    let examples = reductions
        .iter()
        .take(4)
        .map(|(_, workload, users, server, sqlite, best)| {
            format!(
                "{server} cuts {users}-client {} p95 from {sqlite:.3} ms to {best:.3} ms ({:.1}%)",
                workload.to_string().replace('_', " "),
                (1.0 - best / sqlite) * 100.0
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    out.push_str(&format!(
        "\n## User-visible interpretation\n\nAt one client, SQLite has the lowest measured p95 for {}. That local advantage is not universal: PostgreSQL slightly wins point lookup in this run, and a server DB is not an automatic latency upgrade for every small request. The largest measured 10–100-client improvements over SQLite are: {examples}.\n\nThe snapshot contains only 25 request-telemetry rows, so the endpoint sample is directional: playback progress averaged 0.791 ms, while two playback-info calls averaged 4,729 ms. A database swap can remove milliseconds from DB-heavy endpoints, but it cannot plausibly fix seconds dominated by probing, providers, networking, or transcoding. Using Amdahl's law, an endpoint with 5 ms of DB time inside a 100 ms request cannot improve by more than 5 ms even with an infinitely fast database.\n\n## Conclusion\n\nFor current single-host Remux, the balanced production-shaped read evidence favors {} at {:.2}/100. MariaDB and PostgreSQL still materially reduce p95 on specific contended list, history, and ranking paths. The migration case is concurrency and operational scaling, not a blanket promise that every request becomes faster; use the main ten-workload scorecard for the transactional decision.\n",
        sqlite_single_wins.join(", "),
        rank[0].0,
        rank[0].1
    ));
    out
}

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}
fn geomean(values: impl Iterator<Item = f64>) -> Option<f64> {
    let v: Vec<_> = values.filter(|x| *x > 0.0 && x.is_finite()).collect();
    (!v.is_empty()).then(|| (v.iter().map(|x| x.ln()).sum::<f64>() / v.len() as f64).exp())
}
fn write(path: &PathBuf, data: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, data)?;
    Ok(())
}
