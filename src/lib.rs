mod cache;
mod cone;
mod delta;
mod fast;
mod mathlib;
mod package;
mod portable;
mod prefetch;
mod select;
mod source;
mod verify;
mod worker;

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Parser)]
#[command(
    name = "koakuma",
    display_name = "Koakuma",
    version,
    about = "Extract and check Lean paper snapshots from a pinned local Git tree"
)]
struct Args {
    /// Print extraction phase timings to stderr without changing JSON output.
    #[arg(long, global = true)]
    timings: bool,
    #[command(subcommand)]
    command: Action,
}
#[derive(Subcommand)]
enum Action {
    /// Write a template. Fill in the revision and the explicit module and test roots.
    Init {
        #[arg(long)]
        paper: String,
        #[arg(short, long, default_value = "paper.toml")]
        output: PathBuf,
    },
    /// Print the resolved module graph and retention paths as JSON.
    Analyze(Input),
    /// Derive a measured partial configuration from public theorems in a clean, built checkout.
    Select(select::Options),
    /// Select multiple configurations with a shared index and reusable Lean workers.
    SelectBatch(select::BatchOptions),
    /// Inspect declaration dependencies and optionally try a conservative core-only slice.
    Cone(cone::Options),
    /// Find reverse import dependencies of modules or source paths in a snapshot.
    Impact(delta::Impact),
    /// Rebuild one edited file against a trusted baseline and replay its module in isolation.
    Check(delta::Check),
    /// Plan a selective Mathlib cache request. Use --fetch to start the client.
    Prefetch(prefetch::Options),
    /// Show the copy plan, providers, omissions and file hashes, without exporting.
    Plan(Input),
    /// Create a candidate in a new directory. Never publishes.
    Export {
        #[command(flatten)]
        input: Input,
        /// Write graph.json and plan.json to a separate new directory in this pass.
        #[arg(long, value_name = "DIR")]
        reports: Option<PathBuf>,
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Check inventory and optionally execute the build and audit scripts of a trusted candidate.
    Verify {
        dir: PathBuf,
        #[arg(long)]
        run: bool,
        /// Match this exact tree against trusted prior evidence, without executing project code.
        #[arg(long, value_name="EVIDENCE", conflicts_with_all=["run","no_build"])]
        against: Option<PathBuf>,
        /// Ask Lake about an existing trusted build, check its dependencies and skip all audits.
        #[arg(long, conflicts_with = "run")]
        no_build: bool,
        /// Allow two independent checks to overlap on a generated Qin snapshot.
        #[arg(long, requires = "run", value_parser = clap::value_parser!(u8).range(1..=2))]
        jobs: Option<u8>,
    },
    /// Record a local freeze manifest after successful verification. No Git writes.
    Freeze { dir: PathBuf },
}
#[derive(clap::Args)]
struct Input {
    /// A config path or an embedded, revision-pinned preset (@dls or @kawa).
    config: PathBuf,
    /// Keep only Mathlib as a direct dependency, embedding the required Qin/TauCeti modules.
    #[arg(long)]
    mathlib_only: bool,
    /// Reuse Lean headers by Git blob in a trusted directory outside the source.
    #[arg(long)]
    cache_dir: Option<PathBuf>,
    #[arg(long, default_value = ".")]
    repo: PathBuf,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    name: String,
    paper: String,
    status: String,
    url: String,
    revision: String,
    entry: String,
    roots: Vec<String>,
    #[serde(default)]
    tests: Vec<String>,
    #[serde(default)]
    clients: Vec<String>,
    #[serde(default)]
    files: Vec<String>,
    #[serde(default)]
    qin: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    mathlib_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    portable: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    targets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    items: Vec<String>,
    #[serde(default)]
    kawa_audit: bool,
    #[serde(default)]
    replay: Vec<String>,
    interface_sha256: Option<String>,
    edges_sha256: Option<String>,
}
fn safe_file(path: &str) -> Result<()> {
    ensure!(
        !path.is_empty()
            && !path.contains(['\\', ':'])
            && !path.chars().any(char::is_control)
            && path
                .split('/')
                .all(|c| !matches!(c, "" | "." | ".." | ".lake" | ".git")
                    && !c.eq_ignore_ascii_case(".git")
                    && !c.eq_ignore_ascii_case(".lake")),
        "unsafe relative path: {path}"
    );
    Ok(())
}
fn module(s: &str) -> bool {
    s.split('.').all(|c| {
        !c.is_empty()
            && c.chars().next().unwrap().is_ascii_alphabetic()
            && c.chars()
                .all(|v| v.is_ascii_alphanumeric() || v == '_' || v == '\'')
    })
}
fn is_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl Config {
    fn validate(&self) -> Result<()> {
        ensure!(
            is_sha(&self.revision),
            "revision must be a full 40-character Git SHA"
        );
        ensure!(
            self.name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
                && !self.name.is_empty(),
            "invalid name"
        );
        ensure!(
            self.url.starts_with("https://")
                && !self.url.contains(['@', '?', '#', '\n'])
                && !self.paper.contains('\n'),
            "expected public source URL and paper identifier"
        );
        ensure!(
            matches!(self.status.as_str(), "partial" | "candidate"),
            "only candidate or partial exports are supported"
        );
        ensure!(
            !self.roots.is_empty()
                && self.roots.contains(&self.entry)
                && self
                    .roots
                    .iter()
                    .all(|s| module(s) && (self.portable || s.starts_with("LeanGeometry."))),
            "declare non-empty library roots including entry"
        );
        for (name, owner) in &self.targets {
            ensure!(
                select::identifier(name) && self.roots.contains(owner),
                "bad target {name} in {owner}"
            );
        }
        if self.portable {
            ensure!(
                !self.qin && !self.kawa_audit && self.replay.is_empty() && self.clients.is_empty(),
                "portable projects use local test modules"
            );
            ensure!(
                self.tests.iter().all(|m| module(m)),
                "expected exact test module names"
            );
        } else {
            ensure!(self.tests.iter().all(|s| module(s.trim_end_matches('.')) && s.starts_with("LeanGeometryTests.")),"declare test roots");
            if self.targets.is_empty() {
                ensure!(!self.tests.is_empty(), "declare test roots");
                ensure!(!self.clients.is_empty(), "include an independent client");
            }
        }
        if !self.targets.is_empty() {
            ensure!(
                self.status == "partial"
                    && self.interface_sha256.is_some()
                    && self.edges_sha256.is_some(),
                "theorem selection requires a measured partial snapshot"
            );
        }
        for c in &self.clients {
            ensure!(
                c.starts_with("test/independent/")
                    && c.ends_with(".lean")
                    && c.chars()
                        .all(|v| v.is_ascii_alphanumeric() || "/._".contains(v)),
                "bad client {c}"
            );
        }
        for p in &self.files {
            ensure!(
                !p.starts_with("provenance/")
                    && !matches!(
                        p.as_str(),
                        ".gitignore"
                            | "README.md"
                            | "lakefile.toml"
                            | "lake-manifest.json"
                            | "scripts/verify.sh"
                            | "scripts/check_snapshot.py"
                            | "scripts/ci.sh"
                            | "external/differential-geometry/lakefile.toml"
                    ),
                "reserved output {p}"
            );
        }
        for file in self.clients.iter().chain(&self.files) {
            safe_file(file)?;
        }
        for checksum in [&self.interface_sha256, &self.edges_sha256]
            .into_iter()
            .flatten()
        {
            ensure!(
                checksum.len() == 64 && checksum.bytes().all(|b| b.is_ascii_hexdigit()),
                "invalid expected digest"
            );
        }
        for m in &self.replay {
            ensure!(!m.contains(char::from(39)), "unsupported replay root");
            ensure!(self.roots.contains(m), "replay root {m} must be explicit");
        }
        ensure!(
            !self.kawa_audit || (self.qin && !self.replay.is_empty()),
            "KAWA requires Qin and replay roots"
        );
        Ok(())
    }
}
pub fn run() -> Result<()> {
    let Args {
        command: action,
        timings,
    } = Args::parse();
    let mut last = std::time::Instant::now();
    let mut phase = |name: &str| {
        if timings {
            eprintln!("{name} {:.3}s", last.elapsed().as_secs_f64());
            last = std::time::Instant::now();
        }
    };
    let input = match &action {
        Action::SelectBatch(opts) => return select::run_batch(opts, timings),
        Action::Impact(opts) => return delta::impact(opts),
        Action::Check(opts) => return delta::check(opts),
        Action::Prefetch(opts) => return prefetch::run(opts),
        Action::Cone(opts) => return cone::run(opts),
        Action::Select(opts) => return select::run(opts, timings),
        Action::Init { paper, output } => {
            let t = include_str!("../examples/dls.toml")
                .split("# Source measurements")
                .next()
                .unwrap()
                .replace(
                    "DLS-Pilot",
                    &paper.replace(|c: char| !c.is_ascii_alphanumeric(), "-"),
                )
                .replace(
                    "2cf9e6e22ed93b67e1969d3c39698acfc59227fc",
                    "REPLACE_WITH_SOURCE_SHA",
                );
            let mut f = fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(output)?;
            writeln!(
                f,
                "# DLS example. Replace all paper-specific settings before use.\n{t}"
            )?;
            return Ok(());
        }
        Action::Verify {
            dir,
            run,
            jobs,
            against,
            no_build,
        } => return verify::verify(dir, *run, jobs.unwrap_or(1), against.as_deref(), *no_build),
        Action::Freeze { dir } => return verify::freeze(dir),
        Action::Analyze(i) | Action::Plan(i) | Action::Export { input: i, .. } => i,
    };
    let mut config: Config = match input.config.to_str() {
        Some("@dls") => toml::from_str(include_str!("../examples/dls.toml"))?,
        Some("@kawa") => toml::from_str(include_str!("../examples/kawa.toml"))?,
        _ => toml::from_str(
            &fs::read_to_string(&input.config)
                .with_context(|| format!("reading config {}", input.config.display()))?,
        )?,
    };
    config.mathlib_only |= input.mathlib_only;
    config.validate()?;
    let mut src = source::Source::read(&input.repo, &config)?;
    phase("git");
    let graph = src.resolve(&config, input.cache_dir.as_deref())?;
    phase("headers+closure");
    if matches!(action, Action::Analyze(_)) {
        return print_json(&graph);
    }
    let out = package::generate(&src, &config, &graph)?;
    phase("package");
    match action {
        Action::Plan(_) => print_json(&out.plan)?,
        Action::Export {
            output, reports, ..
        } => {
            out.export(&src.repo, &output, reports.as_deref())?;
        }
        _ => unreachable!(),
    }
    phase("write");
    Ok(())
}
fn print_json(data: &impl Serialize) -> Result<()> {
    serde_json::to_writer_pretty(std::io::stdout().lock(), data)?;
    println!();
    Ok(())
}
