//! Proof-edit feedback against an immutable verified snapshot. The edited file
//! never replaces a snapshot file and this path cannot issue a receipt.
use super::*;
use crate::{package::hash, source::Graph};
use serde_json::{Value, json};
use std::{collections::VecDeque, process::Command, time::Instant};

#[derive(clap::Args)]
pub struct Impact {
    dir: PathBuf,
    /// Module names or retained source paths, relative to the exported project.
    #[arg(required = true)]
    changed: Vec<String>,
}
#[derive(clap::Args)]
pub struct Check {
    /// Trusted, unmodified snapshot with a successful local verification and build.
    dir: PathBuf,
    /// Name or retained source path of the module to rebuild.
    module: String,
    /// Separate file with the proposed replacement module.
    #[arg(long)]
    source: PathBuf,
    /// Fully qualified public theorem whose proof may change.
    #[arg(long)]
    theorem: String,
}
fn graph(dir: &Path) -> Result<Graph> {
    let g: Graph =
        serde_json::from_slice(&fs::read(dir.join("provenance/dependency-graph.json"))?)?;
    ensure!(
        !g.paths.is_empty() && g.imports.keys().eq(g.paths.keys()),
        "incomplete dependency graph"
    );
    Ok(g)
}
fn resolve(g: &Graph, s: &str) -> Result<String> {
    let mut matches = g
        .paths
        .iter()
        .filter(|(k, p)| k.as_str() == s || p.as_str() == s);
    let (key, _) = matches.next().with_context(|| {
        format!("untracked input {s}. Regenerate and fully verify the snapshot")
    })?;
    ensure!(matches.next().is_none(), "ambiguous path {s}");
    Ok(key.clone())
}
#[derive(Serialize)]
struct Scope {
    changed: BTreeSet<String>,
    affected: BTreeSet<String>,
    test_roots: BTreeSet<String>,
    clients: BTreeSet<String>,
    imports_all: BTreeSet<String>,
    generated: BTreeSet<String>,
}
fn closure(g: &Graph, cfg: &Config, changed: BTreeSet<String>) -> Result<Scope> {
    let mut reverse: BTreeMap<&str, Vec<&String>> = BTreeMap::new();
    let mut imports_all = BTreeSet::new();
    for (owner, imports) in &g.imports {
        for edge in imports {
            let dep = edge["module"].as_str().context("missing import name")?;
            reverse.entry(dep).or_default().push(owner);
            if changed.contains(dep) && edge["importAll"].as_bool() != Some(false) {
                imports_all.insert(owner.clone());
            }
        }
    }
    // The generated root is not a source node. Traverse its callers too.
    if !cfg.portable {
        let umbrella = reverse.get("LeanGeometry").cloned().unwrap_or_default();
        reverse.entry(&cfg.entry).or_default().extend(umbrella);
    }
    let mut affected = changed.clone();
    let mut queue: VecDeque<_> = affected.iter().cloned().collect();
    while let Some(n) = queue.pop_front() {
        for &parent in reverse.get(n.as_str()).into_iter().flatten() {
            if affected.insert(parent.clone()) {
                queue.push_back(parent.clone());
            }
        }
    }
    let test_roots: BTreeSet<_> = g
        .drivers
        .iter()
        .filter(|s| affected.contains(*s))
        .cloned()
        .collect();
    let clients = affected
        .iter()
        .filter_map(|s| s.strip_prefix('@').map(String::from))
        .collect();
    let mut generated = BTreeSet::new();
    if !cfg.portable && affected.contains(&cfg.entry) {
        generated.insert("LeanGeometry".into());
    }
    if !test_roots.is_empty()
        || (cfg.portable || !cfg.targets.is_empty())
            && cfg.roots.iter().any(|s| affected.contains(s))
    {
        generated.insert(
            if cfg.portable {
                "KoakumaTests"
            } else {
                "LeanGeometryTests"
            }
            .into(),
        );
    }
    Ok(Scope {
        changed,
        affected,
        test_roots,
        clients,
        imports_all,
        generated,
    })
}
fn scope(dir: &Path, g: &Graph, inputs: &[String]) -> Result<Scope> {
    let cfg: Config =
        serde_json::from_slice(&fs::read(dir.join("provenance/source-revision.json"))?)?;
    let changes = inputs
        .iter()
        .map(|s| resolve(g, s))
        .collect::<Result<_>>()?;
    closure(g, &cfg, changes)
}
pub fn impact(opts: &Impact) -> Result<()> {
    let dir = opts.dir.canonicalize()?;
    let (digest, _) = verify::inventory(&dir)?;
    let result = scope(&dir, &graph(&dir)?, &opts.changed)?;
    print_json(
        &json!({"inventory":digest,"scope":result,"status":"plan_only","requires_stable_imports":true}),
    )
}

fn output(command: &mut Command, label: &str) -> Result<Vec<u8>> {
    let out = command
        .output()
        .with_context(|| format!("starting {label}"))?;
    ensure!(
        out.status.success(),
        "{label} failed. {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(out.stdout)
}
fn setup(root: &Path, module: &str, out: &Path) -> Result<()> {
    let path = root
        .join(".lake/build/ir")
        .join(module.replace('.', "/"))
        .with_extension("setup.json");
    let mut header: Value =
        serde_json::from_slice(&fs::read(path).context("missing Lake setup file")?)?;
    ensure!(
        header["name"] == module
            && header["isModule"] == true
            && header["dynlibs"] == json!([])
            && header["plugins"] == json!([])
            && header.get("imports").is_none(),
        "unsupported setup, use full verification"
    );
    // Let Lean resolve imports from this snapshot. Absolute artifact paths in
    // a Lake setup can refer to the old directory after a trusted local copy.
    header["importArts"] = json!({});
    fs::write(out, serde_json::to_vec(&header)?)?;
    Ok(())
}
fn artifact(path: &Path, ext: &str) -> Result<Vec<u8>> {
    let p = path.with_extension(ext);
    ensure!(
        p.is_file() && !p.is_symlink(),
        "missing or linked {ext} file"
    );
    Ok(fs::read(p)?)
}
const FILES: [&str; 5] = ["olean", "olean.server", "olean.private", "ir", "ir.sig"];
fn fingerprint(base: &Path) -> Result<String> {
    let parts = FILES
        .iter()
        .map(|ext| artifact(base, ext).map(|b| hash(&b)))
        .collect::<Result<String>>()?;
    Ok(hash(parts.as_bytes()))
}

/// Record the exact local objects for v1 module-mode proof checks. A snapshot
/// may also contain legacy modules without the separate private table.
pub fn index(dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut rows = BTreeMap::new();
    for name in fs::read_to_string(dir.join("provenance/public-modules.txt"))?.lines() {
        ensure!(module(name), "unsafe module path");
        let path = dir
            .join(".lake/build/lib/lean")
            .join(name.replace('.', "/"));
        if FILES.iter().all(|ext| path.with_extension(ext).is_file()) {
            rows.insert(name.to_owned(), fingerprint(&path)?);
        }
    }
    Ok(rows)
}
fn compile(dir: &Path, ctx: &Path, base: &Path, source: &[u8]) -> Result<()> {
    fs::create_dir_all(base.parent().context("missing source directory")?)?;
    fs::write(base.with_extension("lean"), source)?;
    let diagnostics = output(
        fast::lake(dir)
            .args(["env", "lean", "-DwarningAsError=true", "--setup"])
            .arg(ctx)
            .arg(base.with_extension("lean"))
            .arg("-o")
            .arg(base.with_extension("olean"))
            .arg("-i")
            .arg(base.with_extension("ilean"))
            .arg("-c")
            .arg(base.with_extension("c")),
        "compile source",
    )?;
    if !diagnostics.is_empty() {
        eprint!("{}", String::from_utf8_lossy(&diagnostics));
    }
    Ok(())
}

pub fn check(opts: &Check) -> Result<()> {
    let start = Instant::now();
    let dir = opts.dir.canonicalize()?;
    let (digest, _) = verify::inventory(&dir)?;
    let (receipt, steps) = fast::receipt(&dir, &dir, &digest)?;
    let g = graph(&dir)?;
    let name = resolve(&g, &opts.module)?;
    ensure!(
        module(&name) && module(&opts.theorem),
        "expected a module and a qualified theorem"
    );
    let scope = scope(&dir, &g, std::slice::from_ref(&name))?;
    ensure!(
        scope.imports_all.is_empty(),
        "import all caller, use full verification"
    );
    ensure!(
        fs::read_to_string(dir.join("provenance/public-modules.txt"))?
            .lines()
            .any(|m| m == name),
        "expected a measured library module"
    );
    let replacement = fs::read(&opts.source)?;
    let old = fs::read(dir.join(&g.paths[&name]))?;
    ensure!(old != replacement, "identical source, use verify --against");
    let tmp = tempfile::tempdir()?;
    let trial = tmp.path().canonicalize()?;
    let relative = name.replace('.', "/");
    let original = dir.join(".lake/build/lib/lean").join(&relative);
    let new = trial.join("proposal").join(&relative);
    fs::create_dir_all(new.parent().unwrap())?;
    let ctx = trial.join("setup.json");
    let driver = trial.join("Delta.lean");
    fs::write(&driver, include_bytes!("../lean/Delta.lean"))?;
    fast::check_build(&dir, &digest)?;
    setup(&dir, &name, &ctx)?;
    let orig_hash = fingerprint(&original)?;
    let report: Value =
        serde_json::from_slice(&fs::read(dir.join(".lake/paper/verification.json"))?)?;
    let binding = if let Some(index) = report.get("module_artifacts") {
        ensure!(
            index[&name] == orig_hash,
            "compiled module differs from verified artifacts, rebuild and verify"
        );
        "receipt"
    } else {
        // Older evidence does not bind the compiled object. Recompile the
        // unchanged file separately using the same setup before trusting it.
        let reference = trial.join("reference").join(&relative);
        compile(&dir, &ctx, &reference, &old)?;
        ensure!(
            fingerprint(&reference)? == orig_hash,
            "legacy build differs from fresh compilation"
        );
        "fresh_reference"
    };
    let preflight = start.elapsed();
    compile(&dir, &ctx, &new, &replacement)?;
    let compiled = start.elapsed();
    let mut identical = BTreeMap::new();
    for ext in ["olean", "ir", "ir.sig"] {
        let bytes = artifact(&new, ext)?;
        ensure!(
            artifact(&original, ext)? == bytes,
            "public or executable artifact changed ({ext}), use full verification"
        );
        identical.insert(ext, hash(&bytes));
    }
    let private = hash(&artifact(&new, "olean.private")?);
    let replay = output(
        fast::lake(&dir)
            .args(["env", "lean", "-j1", "-DwarningAsError=true", "--run"])
            .arg(driver)
            .arg(&name)
            .arg(&opts.theorem)
            .arg(original.with_extension("olean"))
            .arg(new.with_extension("olean")),
        "private table and kernel replay",
    )?;
    let observation: Value = serde_json::from_slice(&replay)?;
    ensure!(
        observation["declarations"].as_u64().is_some_and(|v| v > 0),
        "empty observation"
    );
    ensure!(
        verify::inventory(&dir)?.0 == digest
            && fs::read(&opts.source)? == replacement
            && fingerprint(&original)? == orig_hash
            && fast::receipt(&dir, &dir, &digest)?.0 == receipt,
        "source or evidence changed during check"
    );
    let total = start.elapsed();
    print_json(&json!({
        "status":"module_checked","full_verification":false,"receipt_written":false,
        "artifact_binding":binding,"baseline_artifacts":orig_hash,"old_private_sha256":hash(&artifact(&original,"olean.private")?),
        "baseline_inventory":digest,"prior_receipt":receipt,"prior_steps":steps,
        "module":name,"theorem":opts.theorem,"scope":scope,"replayed_modules":[name],
        "old_source_sha256":hash(&old),"new_source_sha256":hash(&replacement),
        "unchanged_artifacts":identical,"new_private_sha256":private,
        "replay":observation,"seconds":{"baseline":preflight.as_secs_f64(),
          "compile":(compiled-preflight).as_secs_f64(),"replay_and_recheck":(total-compiled).as_secs_f64(),
          "total":total.as_secs_f64()}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_umbrella_and_meta_callers_are_reachable() {
        let mut cfg: Config = toml::from_str(include_str!("../examples/dls.toml")).unwrap();
        cfg.entry = "LeanGeometry.Main".into();
        let g:Graph=serde_json::from_value(json!({
          "revision": cfg.revision,
          "drivers":["Test"],
          "paths":{"Proof":"Proof.lean","Test":"Test.lean","LeanGeometry.Main":"LeanGeometry/Main.lean"},
          "parents":{}, "external":[], "generated_root":cfg.entry,
          "imports":{
            "Proof":[],
            "LeanGeometry.Main":[{"module":"Proof","isMeta":true,"importAll":false}],
            "Test":[{"module":"LeanGeometry","importAll":false}],
            "@client.lean":[{"module":"Test","importAll":false}],
            "Private":[{"module":"Proof","importAll":true}],
            "Unrelated":[{"module":"Mathlib"}]
          }
        })).unwrap();
        let scope = closure(
            &g,
            &cfg,
            BTreeSet::from([resolve(&g, "Proof.lean").unwrap()]),
        )
        .unwrap();
        assert_eq!(scope.affected.len(), 5);
        assert!(scope.clients.contains("client.lean"));
        assert!(scope.generated.contains("LeanGeometry"));
        assert!(scope.generated.contains("LeanGeometryTests"));
        assert!(scope.test_roots.contains("Test"));
        assert!(scope.imports_all.contains("Private"));
        assert!(!scope.affected.contains("Unrelated"));
        assert!(resolve(&g, "lake-manifest.json").is_err());
    }
}
