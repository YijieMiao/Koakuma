//! Declaration dependencies of a trusted local build. An optional, deliberately
//! narrow pruning experiment lives outside the normal snapshot/receipt path.
use super::*;
use serde_json::{Value, json};
use std::process::Command;

const MODULES: &str = "provenance/public-modules.txt";
const BUILD: &str = ".lake/build/lib/lean";

#[derive(clap::Args)]
pub struct Options {
    /// A trusted, compiled koakuma candidate.
    dir: PathBuf,
    /// Exact public theorem name. Repeat to override the candidate selection.
    #[arg(long)]
    theorem: Vec<String>,
    /// Experimentally remove unused single-line theorems in a new core-only project.
    #[arg(long, value_name = "NEW_DIR")]
    prune_to: Option<PathBuf>,
}

#[derive(Deserialize, Serialize, PartialEq)]
struct Node {
    name: String,
    module: String,
    kind: String,
    type_refs: Vec<String>,
    proof_refs: Vec<String>,
    value_refs: Vec<String>,
    structural_refs: Vec<String>,
    /// None means the declaration is hidden in the ordinary import.
    #[serde(default)]
    public_axioms: Option<Vec<String>>,
}

#[derive(Deserialize)]
struct Export {
    name: String,
    module: String,
    axioms: Vec<String>,
}

#[derive(Deserialize, Serialize)]
struct Span {
    name: String,
    module: String,
    line: usize,
    width: usize,
}

#[derive(Deserialize)]
struct Private {
    nodes: Vec<Node>,
    external: Vec<(String, String)>,
    total: usize,
    spans: Vec<Span>,
}

type Nodes = BTreeMap<String, Node>;

fn success(cmd: &mut Command, phase: &str) -> Result<Vec<u8>> {
    let out = cmd.output()?;
    ensure!(
        out.status.success(),
        "{phase} failed: {}{}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    Ok(out.stdout)
}

fn lake(root: &Path) -> Command {
    let mut cmd = Command::new("lake");
    cmd.current_dir(root).arg("--no-cache");
    for key in [
        "ELAN_TOOLCHAIN",
        "LEAN_PATH",
        "LEAN_SYSROOT",
        "LEAN_SRC_PATH",
        "LAKE_PACKAGES_DIR",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

struct Probe<'a> {
    root: &'a Path,
    tmp: &'a Path,
    targets: &'a BTreeSet<String>,
}

impl Probe<'_> {
    fn query(&self, root: &Path, mode: &str, names: &impl Serialize) -> Result<Vec<u8>> {
        let list = self.tmp.join("names.json");
        fs::write(&list, serde_json::to_vec(names)?)?;
        let mut cmd = lake(root);
        cmd.args([
            "--no-build",
            "env",
            "lean",
            "-j1",
            "-DwarningAsError=true",
            "--run",
        ])
        .arg(self.tmp.join("Cone.lean"))
        .arg(mode)
        .arg(self.root.join(MODULES))
        .arg(list);
        if mode == "compare" {
            cmd.arg(self.root.join(BUILD));
        }
        success(&mut cmd, mode)
    }

    fn observe(&self, root: &Path, slicing: bool) -> Result<(Private, Nodes)> {
        let mode = if slicing { "slice" } else { "private" };
        let mut data: Private = serde_json::from_slice(&self.query(root, mode, self.targets)?)?;
        let mut nodes = Nodes::new();
        for node in data.nodes.drain(..) {
            ensure!(
                nodes.insert(node.name.clone(), node).is_none(),
                "ambiguous local name"
            );
        }
        let names = nodes.keys().collect::<Vec<_>>();
        let exports: Vec<Export> = serde_json::from_slice(&self.query(root, "public", &names)?)?;
        for row in exports {
            let n = nodes.get_mut(&row.name).context("unknown export")?;
            ensure!(
                n.module == row.module && n.public_axioms.replace(row.axioms).is_none(),
                "ambiguous export {}",
                row.name
            );
        }
        for name in self.targets {
            ensure!(
                nodes
                    .get(name)
                    .is_some_and(|n| n.kind == "theorem" && n.public_axioms.is_some()),
                "expected a public local theorem {name}"
            );
        }
        data.external.sort();
        let mut names: BTreeSet<_> = nodes.keys().collect();
        for (n, _) in &data.external {
            ensure!(names.insert(n), "ambiguous external name {n}");
        }
        Ok((data, nodes))
    }
}

// Classify by first edge out of a root, then follow all dependencies, including
// definition bodies. A name can be in both closures. External nodes are leaves.
fn reach<'a>(nodes: &'a Nodes, roots: &BTreeSet<String>, proof: bool) -> BTreeSet<&'a String> {
    let mut visited = BTreeSet::new();
    let mut todo = Vec::new();
    for root in roots {
        let n = &nodes[root];
        todo.extend(if proof { &n.proof_refs } else { &n.type_refs });
    }
    while let Some(name) = todo.pop() {
        if visited.insert(name)
            && let Some(n) = nodes.get(name)
        {
            todo.extend(&n.type_refs);
            todo.extend(&n.proof_refs);
            todo.extend(&n.value_refs);
            todo.extend(&n.structural_refs);
        }
    }
    visited
}

fn write_new(root: &Path, name: &str, bytes: &[u8]) -> Result<()> {
    safe_file(name)?;
    let path = root.join(name);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)?
        .write_all(bytes)?;
    Ok(())
}

// Only remove complete commands confirmed by Lean's declaration ranges.
// Leave a blank line so later source coordinates remain stable.
fn filter(source: &str, spans: &[&Span]) -> Result<String> {
    let mut lines: Vec<_> = source.split('\n').collect();
    for span in spans {
        let line = lines
            .get_mut(span.line.checked_sub(1).context("invalid line")?)
            .context("missing source line")?;
        ensure!(
            line.chars().count() == span.width
                && ["theorem ", "public theorem ", "private theorem "]
                    .iter()
                    .any(|p| line.starts_with(p)),
            "unsupported theorem command {} at line {}",
            span.name,
            span.line
        );
        *line = "";
    }
    Ok(lines.join("\n"))
}

fn prune(
    probe: &Probe,
    dest: &Path,
    original: &Private,
    nodes: &Nodes,
    mut report: Value,
) -> Result<Value> {
    ensure!(
        !original.spans.is_empty(),
        "no eligible unused single-line theorem"
    );
    let graph: Value = serde_json::from_slice(&fs::read(
        probe.root.join("provenance/dependency-graph.json"),
    )?)?;
    let mut files = BTreeMap::<String, Vec<&Span>>::new();
    let mut removed = BTreeSet::new();
    for span in &original.spans {
        let file = graph["paths"][&span.module]
            .as_str()
            .context("unknown module path")?;
        ensure!(
            removed.insert(&span.name) && !nodes.contains_key(&span.name),
            "ambiguous removal"
        );
        files.entry(file.to_owned()).or_default().push(span);
    }
    let stage = probe.tmp.join("filtered");
    fs::create_dir(&stage)?;
    let mut hashes = BTreeMap::new();
    for line in fs::read_to_string(probe.root.join(verify::SUMS))?.lines() {
        let (_, name) = line.split_once("  ").context("invalid checksum record")?;
        if name.starts_with("provenance/") || name.starts_with("scripts/") || name == "README.md" {
            continue;
        }
        safe_file(name)?;
        let mut bytes = fs::read(probe.root.join(name))?;
        if let Some(spans) = files.remove(name) {
            bytes = filter(std::str::from_utf8(&bytes)?, &spans)?.into_bytes();
        }
        write_new(&stage, name, &bytes)?;
        hashes.insert(name.to_owned(), package::hash(&bytes));
    }
    ensure!(files.is_empty(), "missing source to prune");
    success(lake(&stage).args(["build", "--wfail"]), "filtered rebuild")?;
    probe.query(&stage, "compare", &removed)?;
    let (other, retained) = probe.observe(&stage, false)?;
    ensure!(
        retained == *nodes
            && other.external == original.external
            && other.total + removed.len() == original.total,
        "the rebuilt theorem dependencies changed"
    );
    ensure!(
        verify::inventory(probe.root)?.0 == report["inventory_sha256"],
        "source changed during pruning"
    );
    report["pruning"] = json!({
        "status":"experimental", "removed":original.spans, "retained_records":other.total,
        "checks":["fresh Lake build --wfail","retained private and exported constants","target closures and public axioms"],
        "files_sha256":hashes
    });
    let mut checked = BTreeMap::new();
    for (file, hash) in hashes {
        let bytes = fs::read(stage.join(&file))?;
        ensure!(
            package::hash(&bytes) == hash,
            "staged source changed: {file}"
        );
        checked.insert(file, bytes);
    }
    fs::create_dir(dest)?;
    for (file, bytes) in checked {
        write_new(dest, &file, &bytes)?;
    }
    write_new(dest, "README.md", b"# Experimental Lean projection\n\nRun `lake --no-cache build --wfail` with the pinned toolchain. See [cone.json](cone.json) for source provenance, changes and checks. This partial, locally compared experiment has no verification receipt or release approval. Preserve the [license](LICENSE).\n")?;
    write_new(dest, "cone.json", &package::pretty(&report)?)?;
    Ok(report)
}

pub fn run(opts: &Options) -> Result<()> {
    let root = opts.dir.canonicalize()?;
    let dest = opts
        .prune_to
        .as_ref()
        .map(|p| package::destination(&root, p))
        .transpose()?;
    let (digest, _) = verify::inventory(&root)?;
    let cfg: Config =
        serde_json::from_slice(&fs::read(root.join("provenance/source-revision.json"))?)?;
    cfg.validate()?;
    let targets: BTreeSet<_> = if opts.theorem.is_empty() {
        cfg.targets.keys().cloned().collect()
    } else {
        opts.theorem.iter().cloned().collect()
    };
    ensure!(
        !targets.is_empty() && targets.iter().all(|n| select::identifier(n)),
        "provide exact --theorem names"
    );
    let modules = fs::read_to_string(root.join(MODULES))?;
    ensure!(
        !modules.is_empty() && modules.lines().all(module),
        "invalid module boundary"
    );
    if dest.is_some() {
        let lock: Value = serde_json::from_slice(&fs::read(root.join("lake-manifest.json"))?)?;
        ensure!(
            cfg.portable
                && cfg.tests.is_empty()
                && cfg.files.is_empty()
                && lock["packages"] == json!([])
                && targets.iter().eq(cfg.targets.keys()),
            "pruning requires a core-only portable selection with its original targets and no extra tests or resources"
        );
    }
    fast::check_build(&root, &digest)?;
    let tmp = tempfile::tempdir()?;
    fs::write(
        tmp.path().join("Cone.lean"),
        include_str!("../lean/Cone.lean"),
    )?;
    let probe = Probe {
        root: &root,
        tmp: tmp.path(),
        targets: &targets,
    };
    let (data, nodes) = probe.observe(&root, dest.is_some())?;
    let mut unexpected = BTreeSet::new();
    for name in &targets {
        if let Some(owner) = cfg.targets.get(name) {
            ensure!(owner == &nodes[name].module, "wrong owner for {name}");
        }
        for ax in nodes[name].public_axioms.iter().flatten() {
            if !matches!(ax.as_str(), "Classical.choice" | "propext" | "Quot.sound") {
                unexpected.insert(ax);
            }
        }
    }
    ensure!(
        verify::inventory(&root)?.0 == digest,
        "source changed during analysis"
    );
    let mut report = json!({
        "schema":"koakuma-cone-v1", "revision": cfg.revision, "source_url":cfg.url,
        "inventory_sha256": digest, "targets": targets, "modules": modules.lines().collect::<Vec<_>>(),
        "local_records":data.total, "reachable_local":nodes.len(),
        "type_closure":reach(&nodes,&targets,false), "proof_closure":reach(&nodes,&targets,true),
        "nodes":nodes, "external":data.external, "nonstandard_target_axioms":unexpected,
        "assumptions":["trusted local build and inventory","external declarations stop at the module boundary",
            "term references omit elaboration, notation, tactic and build dependencies"],
        "pruning":null
    });
    if let Some(dest) = dest {
        ensure!(
            unexpected.is_empty(),
            "nonstandard target axioms prevent pruning"
        );
        report = prune(&probe, &dest, &data, &nodes, report)?;
    }
    print_json(&report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_are_whole_lines_and_preserve_coordinates() {
        let line = "public theorem α : True := True.intro";
        let range = Span {
            name: "α".into(),
            module: "Example".into(),
            line: 2,
            width: line.chars().count(),
        };
        let source = format!("module\n{line}\nend Example\n");
        assert_eq!(
            filter(&source, &[&range]).unwrap(),
            "module\n\nend Example\n"
        );
        assert!(filter(&source, &[&range, &range]).is_err());
        assert!(filter(&format!("module\n{line} -- keep this\n"), &[&range]).is_err());
        assert!(filter(&format!("module\n{line} #check α\n"), &[&range]).is_err());
        assert!(filter(&format!("module\n{}", "x".repeat(range.width)), &[&range]).is_err());
        assert!(filter("module", &[&range]).is_err());
    }
}
