//! Turn a paper checklist or a list of public theorem names into a measured config.
use super::*;
use crate::source::{Source, git};
use std::io::{BufRead, BufReader, Read};

#[derive(clap::Args)]
pub struct Options {
    #[command(flatten)]
    source: Shared,
    #[command(flatten)]
    job: Job,
}

#[derive(clap::Args)]
pub struct BatchOptions {
    /// TOML manifest containing one or more [[jobs]] tables.
    manifest: PathBuf,
    #[command(flatten)]
    source: Shared,
}

#[derive(clap::Args)]
struct Shared {
    #[arg(long, default_value = ".")]
    repo: PathBuf,
    /// Public repository URL. Defaults to the HTTPS origin.
    #[arg(long)]
    url: Option<String>,
    #[arg(long)]
    mathlib_only: bool,
    #[arg(long)]
    cache_dir: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    jobs: Vec<Job>,
}

#[derive(clap::Args, Deserialize)]
#[serde(deny_unknown_fields)]
struct Job {
    #[arg(long)]
    name: String,
    #[arg(long)]
    paper: String,
    /// Exact public theorem name. May be repeated.
    #[arg(long)]
    #[serde(default)]
    theorem: Vec<String>,
    /// A plain list, DLS Markdown table, or tab-separated ID/declarations checklist.
    #[arg(long)]
    list: Option<PathBuf>,
    /// Select this exact checklist ID. Repeat for multiple rows.
    #[arg(long, requires = "list")]
    #[serde(default)]
    row: Vec<String>,
    /// Prefix short declaration names in the checklist.
    #[arg(long, requires = "list")]
    namespace: Option<String>,
    /// Extra test modules to retain. Repeat as needed.
    #[arg(long)]
    #[serde(default)]
    test: Vec<String>,
    /// Write a snapshot in the same pass.
    #[arg(long)]
    export_to: Option<PathBuf>,
    #[arg(short, long, default_value = "paper.toml")]
    output: PathBuf,
}
pub fn identifier(s: &str) -> bool {
    s.split('.').all(|part| {
        part.chars().next().is_some_and(char::is_alphabetic)
            && part
                .chars()
                .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '\''))
    })
}
fn checklist(text: &str, ids: &[String], prefix: Option<&str>) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    let mut seen = BTreeSet::new();
    let mut add = |s: &str| -> Result<()> {
        ensure!(identifier(s), "invalid or incomplete declaration {s}");
        names.insert(if let Some(ns) = prefix {
            format!("{ns}.{s}")
        } else {
            s.to_string()
        });
        Ok(())
    };
    let mut select = |id: &str| -> Result<bool> {
        if !ids.is_empty() && !ids.iter().any(|i| i == id) {
            return Ok(false);
        }
        ensure!(
            !id.is_empty() && seen.insert(id.to_owned()),
            "duplicate or empty checklist ID {id}"
        );
        Ok(true)
    };
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    if let Some(first) = lines.clone().next()
        && first.starts_with("ID\t")
    {
        let header = lines
            .next()
            .unwrap()
            .split('\t')
            .position(|s| s == "declarations")
            .context("missing declarations column")?;
        for line in lines {
            let mut cols = line.split('\t');
            let id = cols.next().unwrap();
            if !select(id)? {
                continue;
            }
            let col = cols.nth(header - 1).context("missing declarations")?;
            ensure!(!col.trim().is_empty(), "empty checklist item {id}");
            for token in col.split_whitespace() {
                add(token)?;
            }
        }
    } else if text
        .lines()
        .any(|s| s.trim().starts_with("| Number | Lean declarations |"))
    {
        let mut rows = lines
            .skip_while(|l| !l.starts_with("| Number | Lean declarations |"))
            .skip(2);
        for line in rows.by_ref().take_while(|l| l.starts_with('|')) {
            let mut cols = line[1..].split('|').map(str::trim);
            let id = cols.next().unwrap();
            if !select(id)? {
                continue;
            }
            for item in cols.next().context("missing Lean column")?.split("<br>") {
                let item = item.trim();
                let code = item
                    .strip_prefix("[\x60")
                    .and_then(|s| s.split_once("\x60]("))
                    .context("expected a linked declaration")?;
                ensure!(
                    code.1.ends_with(')') && !code.1.contains('\x60'),
                    "unexpected declaration cell"
                );
                add(code.0)?;
            }
        }
    } else {
        ensure!(ids.is_empty(), "--row requires a supported paper checklist");
        for line in lines.filter(|l| !l.starts_with('#')) {
            add(line)?;
        }
    }
    for id in ids {
        ensure!(seen.contains(id), "checklist ID not found: {id}");
    }
    ensure!(!names.is_empty(), "empty checklist");
    Ok(names)
}

pub fn target_list(c: &Config) -> String {
    c.targets
        .iter()
        .map(|(name, m)| format!("{m}\t{name}\n"))
        .collect()
}
fn clean(repo: &Path) -> Result<String> {
    ensure!(
        git(repo, &["status", "--porcelain", "--untracked-files=normal"])?.is_empty(),
        "need a clean source checkout"
    );
    Ok(git(repo, &["rev-parse", "HEAD"])?.trim().to_owned())
}

// Lean's editor index is only a locator. An up-to-date build and the public
// and private Lean observations below must independently confirm each hit.
fn locate(src: &Source, c: &Config, names: &BTreeSet<String>) -> Result<BTreeMap<String, String>> {
    let mut targets = BTreeMap::new();
    let lib = src.repo.join(".lake/build/lib/lean");
    for m in src
        .paths(c)?
        .into_keys()
        .filter(|m| c.portable || m.starts_with("LeanGeometry."))
    {
        let file = lib.join(m.replace('.', "/") + ".ilean");
        if !file.is_file() {
            continue;
        }
        // Lean 4.36 writes the declaration map first. A complete, parsed
        // prefix can rule out a miss without reading the references section.
        // Escaped braces, a different layout or a hit require the full index.
        let mut reader = BufReader::new(fs::File::open(&file)?);
        let mut raw = Vec::new();
        reader.read_until(b'}', &mut raw)?;
        type Decls = BTreeMap<String, serde::de::IgnoredAny>;
        if let Some(prefix) = raw.strip_prefix(br#"{"decls":"#)
            && let Ok(decls) = serde_json::from_slice::<Decls>(prefix)
            && !decls.keys().any(|n| names.contains(n))
        {
            continue;
        }
        reader.read_to_end(&mut raw)?;
        #[derive(Deserialize)]
        struct Index {
            module: String,
            decls: Decls,
        }
        let index: Index = serde_json::from_slice(&raw)?;
        ensure!(index.module == m, "stale module index {m}");
        for n in index.decls.keys().filter(|n| names.contains(*n)) {
            ensure!(
                targets.insert(n.clone(), m.clone()).is_none(),
                "ambiguous target {n}"
            );
        }
    }
    for name in names {
        ensure!(
            targets.contains_key(name),
            "no exact local declaration {name} in the built .ilean index"
        );
    }
    Ok(targets)
}
fn requested(opts: &Job) -> Result<BTreeSet<String>> {
    ensure!(
        opts.list.is_some() || (opts.row.is_empty() && opts.namespace.is_none()),
        "row and namespace require a list"
    );
    let mut names: BTreeSet<_> = opts.theorem.iter().cloned().collect();
    if let Some(list) = &opts.list {
        names.extend(checklist(
            &fs::read_to_string(list)?,
            &opts.row,
            opts.namespace.as_deref(),
        )?);
    }
    ensure!(
        !names.is_empty() && names.iter().all(|n| identifier(n)),
        "provide exact theorem names or a checklist"
    );
    Ok(names)
}

pub fn run(opts: &Options, timings: bool) -> Result<()> {
    select(&opts.source, std::slice::from_ref(&opts.job), timings)
}

pub fn run_batch(opts: &BatchOptions, timings: bool) -> Result<()> {
    let manifest: Manifest = toml::from_str(&fs::read_to_string(&opts.manifest)?)?;
    select(&opts.source, &manifest.jobs, timings)
}

fn select(opts: &Shared, jobs: &[Job], timings: bool) -> Result<()> {
    let start = std::time::Instant::now();
    ensure!(
        (1..=worker::MAX_QUERIES).contains(&jobs.len()),
        "expected 1 to {} jobs",
        worker::MAX_QUERIES
    );
    let repo = opts.repo.canonicalize()?;
    let mut destinations = BTreeSet::new();
    let mut names = Vec::new();
    for job in jobs {
        for path in std::iter::once(&job.output).chain(&job.export_to) {
            let dest = package::destination(&repo, path)?;
            ensure!(
                !dest.is_symlink() && destinations.insert(dest),
                "duplicate or unsafe output {}",
                path.display()
            );
        }
        names.push(requested(job)?);
    }
    let revision = clean(&repo)?;
    let url = match &opts.url {
        Some(u) => u.clone(),
        None => git(&repo, &["remote", "get-url", "origin"])?
            .trim()
            .trim_end_matches(".git")
            .into(),
    };
    let lake: toml::Value = toml::from_str(&git(
        &repo,
        &["show", &format!("{revision}:lakefile.toml")],
    )?)?;
    let portable = lake.get("name").and_then(toml::Value::as_str) != Some("LeanGeometry");
    let mut configs: Vec<_> = jobs
        .iter()
        .map(|job| Config {
            name: job.name.clone(),
            paper: job.paper.clone(),
            url: url.clone(),
            revision: revision.clone(),
            status: "partial".into(),
            portable,
            targets: BTreeMap::new(),
            items: job.row.clone(),
            entry: String::new(),
            roots: vec![],
            tests: job.test.clone(),
            clients: vec![],
            files: vec![],
            qin: false,
            kawa_audit: false,
            replay: vec![],
            mathlib_only: opts.mathlib_only,
            interface_sha256: None,
            edges_sha256: None,
        })
        .collect();
    let mut src = Source::read(&repo, &configs[0])?;
    let unique = names.iter().flatten().cloned().collect();
    let owners = locate(&src, &configs[0], &unique)?;
    let mut groups = BTreeMap::<_, Vec<usize>>::new();
    for (i, (c, requested)) in configs.iter_mut().zip(names).enumerate() {
        c.targets = requested
            .into_iter()
            .map(|name| (name.clone(), owners[&name].clone()))
            .collect();
        c.roots = c
            .targets
            .values()
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        c.entry = c.roots[0].clone();
        groups
            .entry((c.roots.clone(), c.tests.clone()))
            .or_default()
            .push(i);
    }
    if timings {
        eprintln!(
            "selection: {} targets, {} groups, {:.3}s",
            unique.len(),
            groups.len(),
            start.elapsed().as_secs_f64()
        );
    }
    // Do not publish any result until every group has passed measurement,
    // packaging and the final source check. Stage configs outside the source.
    let mut staged = vec![];
    for (group, indices) in groups.values().enumerate() {
        let first = indices[0];
        let c = &mut configs[first];
        // A previous group may have brought in extra Qin or TauCeti files.
        if group > 0 && !portable {
            src = Source::read(&repo, c)?;
        }
        let graph = match src.resolve(c, opts.cache_dir.as_deref()) {
            Err(e)
                if !portable
                    && e.to_string()
                        .starts_with("unresolved DifferentialGeometry.") =>
            {
                let pilot: Config = toml::from_str(include_str!("../examples/kawa.toml"))?;
                c.qin = true;
                c.files = pilot
                    .files
                    .into_iter()
                    .filter(|p| {
                        p.starts_with("external/differential-geometry/")
                            || p == "docs/upstreams.json"
                    })
                    .collect();
                src = Source::read(&repo, c)?;
                src.resolve(c, opts.cache_dir.as_deref())?
            }
            result => result?,
        };
        let qin = c.qin;
        let files = c.files.clone();
        let modules: Vec<_> = graph
            .paths
            .keys()
            .filter(|m| portable || m.starts_with("LeanGeometry."))
            .cloned()
            .collect();
        let queries: Vec<_> = indices.iter().map(|&i| &configs[i].targets).collect();
        let (interface, edges) = worker::measure(&repo, &modules, &queries, timings)?;
        for &i in indices {
            let c = &mut configs[i];
            c.qin = qin;
            c.files.clone_from(&files);
            c.interface_sha256 = Some(interface.clone());
            c.edges_sha256 = Some(edges.clone());
            c.validate()?;
            let output = package::destination(&repo, &jobs[i].output)?;
            let mut tmp = tempfile::NamedTempFile::new_in(output.parent().unwrap())?;
            tmp.write_all(toml::to_string_pretty(&c)?.as_bytes())?;
            let out = package::generate(&src, c, &graph)?;
            let candidate = jobs[i].export_to.as_ref().map(|dest| (out, dest));
            staged.push((i, graph.paths.len(), tmp, output, candidate));
        }
    }
    ensure!(
        clean(&repo)? == revision,
        "source changed during measurement"
    );
    staged.sort_by_key(|p| p.0);
    for (i, n, tmp, output, candidate) in staged {
        if let Some((out, dest)) = candidate {
            out.export(&repo, dest, None)?;
        }
        tmp.persist_noclobber(output)?;
        println!(
            "{} verified theorem(s), {} local modules. Partial config: {}",
            configs[i].targets.len(),
            n,
            jobs[i].output.display()
        );
    }
    if timings {
        eprintln!(
            "selection+closure+measure+package {:.3}s",
            start.elapsed().as_secs_f64()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_checklist_ids_preserve_all_witnesses() {
        let tsv = "ID\tkind\tdeclarations\n4.1\tlemma\tKAWA.x KAWA.y\n4.10\tlemma\tKAWA.z\n";
        assert_eq!(
            checklist(tsv, &["4.1".into()], None).unwrap(),
            BTreeSet::from(["KAWA.x".into(), "KAWA.y".into()])
        );
        assert!(checklist(tsv, &["4".into()], None).is_err());
        assert!(checklist(&(tsv.to_string() + "4.1\tlemma\tKAWA.y\n"), &[], None).is_err());
        assert!(checklist("ID\tdeclarations\n4.1\t—", &[], None).is_err());
    }
    #[test]
    fn markdown_limits_names_to_the_declarations_column() {
        let md = "Notes\n| Number | Lean declarations | Scope |\n| --- | --- | --- |\n| 2.3 | [\x60a\x60](x)<br>[\x60B.f\x60](z) | \x60other\x60 |\n";
        assert_eq!(
            checklist(md, &["2.3".into()], Some("Q")).unwrap(),
            BTreeSet::from(["Q.a".into(), "Q.B.f".into()])
        );
        assert!(checklist(&md.replace("<br>", " plus "), &[], None).is_err());
        assert!(checklist("Q.a\nQ.b", &["2".into()], None).is_err());
    }
    #[test]
    fn reject_invalid_target_commands() {
        for bad in [
            "",
            "Foo..bar",
            "Foo.*",
            "Foo #eval 0",
            "x\n#check False",
            "f/../../foo",
            "_private.f",
        ] {
            assert!(!identifier(bad), "{bad}");
        }
        assert!(identifier("Alpha.lemma₂'"));
    }
}
