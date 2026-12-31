use super::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use source::{Graph, Q, Source};
pub fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
pub fn pretty(value: &impl Serialize) -> Result<Vec<u8>> {
    let mut b = serde_json::to_vec_pretty(value)?;
    b.push(b'\n');
    Ok(b)
}

pub struct Output {
    pub plan: Value,
    files: BTreeMap<String, Vec<u8>>,
}
pub(crate) fn destination(repo: &Path, requested: &Path) -> Result<PathBuf> {
    let parent = requested.parent().context("invalid output")?;
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    let dest = parent
        .canonicalize()?
        .join(requested.file_name().context("missing output name")?);
    ensure!(
        !dest.starts_with(repo) && !repo.starts_with(&dest),
        "source and destination must not overlap"
    );
    ensure!(!dest.try_exists()?, "export only to a new directory");
    Ok(dest)
}

fn new_file(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))?
        .write_all(bytes)?;
    Ok(())
}

impl Output {
    pub fn export(&self, repo: &Path, dest: &Path, reports: Option<&Path>) -> Result<()> {
        let dest = destination(repo, dest)?;
        let reports = reports.map(|d| destination(repo, d)).transpose()?;
        if let Some(dir) = &reports {
            ensure!(dir != &dest, "reports must be separate from the export");
        }
        let mut directories = BTreeSet::new();
        for name in self.files.keys() {
            safe_file(name)?;
            directories.insert(Path::new(name).parent().unwrap());
        }
        fs::create_dir(&dest).context("export only to a new directory")?;
        for parent in directories {
            fs::create_dir_all(dest.join(parent))?;
        }
        // Content, order in the inventory, and digests are already fixed.
        // Each writer owns distinct paths and still uses exclusive creation.
        let tasks: Vec<_> = self.files.iter().collect();
        let workers = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(4)
            .min(tasks.len().div_ceil(128))
            .max(1);
        std::thread::scope(|scope| -> Result<()> {
            let mut writers = vec![];
            for part in tasks.chunks(tasks.len().div_ceil(workers)) {
                let root = &dest;
                writers.push(scope.spawn(move || -> Result<()> {
                    for (p, bytes) in part {
                        new_file(&root.join(p), bytes)?;
                    }
                    Ok(())
                }));
            }
            for writer in writers {
                writer
                    .join()
                    .map_err(|_| anyhow::anyhow!("writer panicked"))??;
            }
            Ok(())
        })?;
        if let Some(dir) = reports {
            fs::create_dir(&dir).context("reports must use a new directory")?;
            new_file(
                &dir.join("graph.json"),
                &self.files["provenance/dependency-graph.json"],
            )?;
            new_file(&dir.join("plan.json"), &pretty(&self.plan)?)?;
        }
        println!(
            "{} ({} files). {}",
            dest.display(),
            self.files.len(),
            self.plan["counts"]
        );
        Ok(())
    }
}
pub(crate) fn trim_qin(text: &str, graph: &Graph) -> Result<String> {
    let mut out = String::new();
    for line in text.split_inclusive('\n') {
        if line.starts_with("  \"DifferentialGeometry.") {
            let name = line.split('"').nth(1).context("invalid Qin target")?;
            if !graph.paths.contains_key(name) {
                continue;
            }
        }
        out.push_str(line)
    }
    let p: toml::Value = toml::from_str(&out)?;
    let globs: BTreeSet<String> = p
        .get("lean_lib")
        .and_then(|x| x.get(0))
        .and_then(|x| x.get("globs"))
        .context("expected Qin globs")?
        .clone()
        .try_into()?;
    ensure!(
        globs
            == graph
                .paths
                .keys()
                .filter(|m| m.starts_with("DifferentialGeometry."))
                .cloned()
                .collect(),
        "Qin computed closure differs from supported targets"
    );
    Ok(out)
}
fn lake(src: &Source, c: &Config, g: &Graph) -> Result<(String, Value)> {
    let file = src.text("lakefile.toml")?;
    let cfg: toml::Value = toml::from_str(file)?;
    ensure!(
        cfg.get("name").and_then(toml::Value::as_str) == Some("LeanGeometry")
            && cfg.get("testDriver").and_then(toml::Value::as_str) == Some("LeanGeometryTests"),
        "unexpected Lake layout"
    );
    let mut keep = BTreeSet::new();
    for row in cfg
        .get("require")
        .context("missing requirements")?
        .as_array()
        .context("expected dependencies")?
    {
        let n = row
            .get("name")
            .and_then(toml::Value::as_str)
            .context("missing name")?;
        if row.get("path").is_none() || (n == "DifferentialGeometry" && c.qin) {
            keep.insert(n);
        }
    }
    let mut buf = String::new();
    let mut blocks = file.split("[[require]]");
    buf.push_str(blocks.next().unwrap());
    for block in blocks {
        let (req, rest) = block
            .split_once("[[lean_lib]]")
            .map_or((block, None), |(x, y)| (x, Some(y)));
        let spec: toml::Value = toml::from_str(req)?;
        if keep.contains(
            spec.get("name")
                .and_then(toml::Value::as_str)
                .context("expected package")?,
        ) {
            buf.push_str("[[require]]");
            buf.push_str(req);
        } else {
            // Keep layout comments outside the dropped two-line path dependency.
            let fields: Vec<&str> = req.split_inclusive('\n').collect();
            ensure!(
                fields.len() >= 3 && fields[2].starts_with("path = "),
                "unsupported path layout"
            );
            buf.extend(fields.into_iter().skip(3));
        }
        if let Some(tail) = rest {
            buf.push_str("[[lean_lib]]");
            buf.push_str(tail);
        }
    }
    let generated: toml::Value = toml::from_str(&buf)?;
    let mut manifest: Value = serde_json::from_str(src.text("lake-manifest.json")?)?;
    let packages = manifest["packages"]
        .as_array_mut()
        .context("missing packages")?;
    packages.retain(|p| p["type"] != "path" || (c.qin && p["name"] == "DifferentialGeometry"));
    let mut providers = BTreeSet::new();
    for p in &*packages {
        let name = p["name"].as_str().context("missing package name")?;
        ensure!(
            !name.contains('/') && providers.insert(name),
            "duplicate or invalid package {name}"
        );
        safe_file(p["name"].as_str().context("missing package name")?)?;
        if p["type"] == "path" {
            ensure!(p["dir"] == Q, "unexpected path dependency");
        } else {
            ensure!(
                p["type"] == "git"
                    && p["url"]
                        .as_str()
                        .is_some_and(|u| u.starts_with("https://") && !u.contains(['@', '?', '#']))
                    && p["rev"].as_str().is_some_and(is_sha),
                "unlocked dependency"
            );
        }
    }
    for row in generated
        .get("require")
        .context("missing requirements")?
        .as_array()
        .context("missing generated dependencies")?
    {
        let name = row
            .get("name")
            .and_then(toml::Value::as_str)
            .context("bad name")?;
        let pin = packages
            .iter()
            .find(|p| p["name"] == name)
            .context("package missing in manifest")?;
        if let Some(path) = row.get("path") {
            ensure!(
                path.as_str() == Some(Q) && pin["dir"] == Q,
                "unexpected local provider"
            );
        } else {
            ensure!(
                pin["url"].as_str() == row.get("git").and_then(toml::Value::as_str)
                    && pin["rev"].as_str() == row.get("rev").and_then(toml::Value::as_str),
                "pin mismatch {name}"
            );
        }
    }
    let by_name = [
        ("TauCeti", "TauCeti"),
        ("Mathlib", "mathlib"),
        ("Batteries", "batteries"),
        ("Qq", "Qq"),
        ("Aesop", "aesop"),
        ("ProofWidgets", "proofwidgets"),
        ("Plausible", "plausible"),
    ];
    for dep in &g.external {
        for (namespace, provider) in by_name {
            if dep.split('.').next() == Some(namespace) {
                ensure!(providers.contains(provider), "missing provider for {dep}");
            }
        }
    }
    ensure!(
        c.qin == keep.contains("DifferentialGeometry"),
        "inconsistent Qin dependency"
    );
    ensure!(
        generated
            .get("lean_lib")
            .and_then(|x| x.as_array())
            .is_some_and(|libs| libs
                .iter()
                .any(
                    |x| x.get("name").and_then(toml::Value::as_str) == Some("LeanGeometryTests")
                        && x.get("srcDir").and_then(toml::Value::as_str) == Some("test")
                )),
        "unsupported test provider"
    );
    Ok((buf, manifest))
}

pub fn generate(src: &Source, c: &Config, g: &Graph) -> Result<Output> {
    let mut files = BTreeMap::<String, Vec<u8>>::new();
    let mut originals = BTreeMap::new();
    let mut notices = vec![];
    let mut counts = BTreeMap::<String, [usize; 2]>::new();
    let mut inventory = BTreeSet::<String>::from(["LICENSE".into(), "lean-toolchain".into()]);
    if src.files.contains_key("NOTICE") {
        inventory.insert("NOTICE".into());
    }
    let sources: BTreeSet<_> = g.paths.values().collect();
    inventory.extend(g.paths.values().cloned());
    inventory.extend(c.files.iter().cloned());
    if c.qin {
        inventory.insert(format!("{Q}/lean-toolchain"));
        ensure!(
            inventory.contains(&format!("{Q}/LICENSE"))
                && inventory.contains(&format!("{Q}/NOTICE")),
            "missing license or attribution"
        );
    }
    let tau = if g
        .paths
        .values()
        .any(|p| p.starts_with("vendor/TauCeti/TauCeti/"))
    {
        inventory.insert("vendor/TauCeti/LICENSE".into());
        if src.files.contains_key("vendor/TauCeti/NOTICE") {
            inventory.insert("vendor/TauCeti/NOTICE".into());
        }
        Some(mathlib::tau_pin(src)?)
    } else {
        None
    };
    for p in inventory {
        let b = src
            .files
            .get(&p)
            .with_context(|| format!("missing allowlisted resource {p}"))?;
        if p.ends_with(".lean") {
            ensure!(
                sources.contains(&p) || p == "test/independent/LibraryAxioms.lean",
                "Lean source must be a dependency or explicit client: {p}"
            );
        }
        let group = if c.portable && p.ends_with(".lean") || p.starts_with("LeanGeometry/") {
            "library"
        } else if p.starts_with("test/LeanGeometryTests/") {
            "tests"
        } else if (p.starts_with("external/") || p.starts_with("vendor/")) && p.ends_with(".lean") {
            "vendor"
        } else {
            "resources"
        };
        let count = counts.entry(group.to_string()).or_default();
        count[0] += 1;
        count[1] += b.bytes.len();
        if p.contains("LICENSE")
            || p.ends_with("NOTICE")
            || p.ends_with("MODIFICATIONS.md")
            || p.ends_with("CITATION.cff")
        {
            notices.push(p.clone());
        }
        originals.insert(
            p.clone(),
            json!({"git_blob":b.oid,"source_mode":b.mode,"sha256":hash(&b.bytes)}),
        );
        if let Some(pin) = &tau
            && let Some(path) = p.strip_prefix("vendor/TauCeti/")
        {
            let row = originals.get_mut(&p).unwrap();
            row["source_url"] = pin["url"].clone();
            row["revision"] = pin["rev"].clone();
            row["original_path"] = json!(path);
        }
        files.insert(p, b.bytes.clone());
    }
    let base = if c.portable {
        portable::lake(src, g)?
    } else {
        lake(src, c, g)?
    };
    let (lakefile, manifest) = if c.mathlib_only {
        mathlib::adapt(src, g, base)?
    } else {
        base
    };
    if c.qin && !c.mathlib_only {
        let qfile = format!("{Q}/lakefile.toml");
        files.insert(qfile.clone(), trim_qin(src.text(&qfile)?, g)?.into_bytes());
    }
    files.insert("lakefile.toml".into(), lakefile.into_bytes());
    files.insert("lake-manifest.json".into(), pretty(&manifest)?);
    let driver_path = if c.portable {
        portable::driver_path(src)?
    } else {
        "test/LeanGeometryTests.lean".into()
    };
    if !c.portable {
        files.insert(
            "LeanGeometry.lean".into(),
            format!("module\n\npublic import {}\n", c.entry).into_bytes(),
        );
    }
    let mut driver = "module\n\n".to_string();
    let mut imports = g.drivers.clone();
    if c.portable || !c.targets.is_empty() {
        imports.extend(c.roots.iter().cloned());
        imports.sort();
        imports.dedup();
    }
    for name in &imports {
        driver.push_str(&format!("import {name}\n"));
    }
    for name in c.targets.keys() {
        driver.push_str(&format!("#check {name}\n#print axioms {name}\n"));
    }
    files.insert(driver_path.clone(), driver.into_bytes());
    if !c.targets.is_empty() {
        files.insert(
            "scripts/Targets.lean".into(),
            include_bytes!("../lean/Targets.lean").to_vec(),
        );
        files.insert(
            "provenance/targets.tsv".into(),
            select::target_list(c).into_bytes(),
        );
    }
    files.insert("provenance/dependency-graph.json".into(), pretty(g)?);
    for (name, bytes) in [
        (
            "provenance/LICENSE-koakuma",
            include_bytes!("../LICENSE").as_slice(),
        ),
        (
            "provenance/NOTICE-koakuma",
            include_bytes!("../NOTICE").as_slice(),
        ),
    ] {
        ensure!(
            files.insert(name.into(), bytes.to_vec()).is_none(),
            "reserved path {name}"
        );
        notices.push(name.to_owned());
    }
    files.insert("provenance/licenses.json".into(), pretty(&notices)?);
    files.insert(
        "provenance/exported-modules.json".into(),
        pretty(&originals)?,
    );
    files.insert("provenance/source-revision.json".into(), pretty(c)?);
    files.insert(
        "provenance/public-modules.txt".into(),
        g.paths
            .keys()
            .filter(|m| c.portable || m.starts_with("LeanGeometry."))
            .map(|m| format!("{m}\n"))
            .collect::<String>()
            .into_bytes(),
    );
    files.insert(
        "scripts/check_snapshot.py".into(),
        include_bytes!("../lean/check_snapshot.py").to_vec(),
    );
    files.insert(
        "scripts/PaperEdges.lean".into(),
        include_bytes!("../lean/PaperEdges.lean").to_vec(),
    );
    files.insert("scripts/verify.sh".into(), checks(c).into_bytes());
    files.insert(
        "scripts/ci.sh".into(),
        include_bytes!("../lean/ci.sh").to_vec(),
    );
    if c.portable
        && !manifest["packages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "mathlib")
    {
        files.insert(
            "scripts/ci.sh".into(),
            include_str!("../lean/ci.sh")
                .replace("lake exe cache get\n", "")
                .into_bytes(),
        );
    }
    let mut adapted = vec![
        "lake-manifest.json",
        "lakefile.toml",
        "LeanGeometry.lean",
        "test/LeanGeometryTests.lean",
        "external/differential-geometry/lakefile.toml",
    ];
    if c.portable {
        adapted.truncate(2);
        adapted.push(&driver_path);
    }
    let mut changes = BTreeMap::new();
    for path in adapted {
        if let Some(bytes) = files.get(path) {
            changes.insert(path,json!({"original_blob":src.files.get(path).map(|b|&b.oid),"generated_sha256":hash(bytes)}));
        }
    }
    files.insert("provenance/adaptations.json".into(), pretty(&changes)?);
    files.insert(
        "scripts/PaperInterface.lean".into(),
        include_bytes!("../lean/PaperInterface.lean").to_vec(),
    );
    files.insert(
        ".gitignore".into(),
        b".lake/\n__pycache__/\n*.pyc\n.DS_Store\n".to_vec(),
    );
    let mut readme = format!(
        "# {}\n\n{}\n\nLocal {} snapshot of [{}]({}/tree/{}).\n\nUse `import {}`. The generated LeanGeometry root exposes this topic only. The test driver preserves the selected registrations. Source modules are byte copies. See [the source inventory](provenance/exported-modules.json) and [graph](provenance/dependency-graph.json). The parent map gives one shortest path back to an export root.\n\n## Rebuild\n\nUse the pinned Lean toolchain via elan, Git, Bash, Python 3.11+ and Node.js. In a fresh copy, install the locked packages with `lake exe cache get`, then run `bash scripts/verify.sh`. For a fresh CI checkout with elan available, `bash scripts/ci.sh` runs both steps. Use `LEAN_NUM_THREADS=4` for a smaller machine. No prebuilt project artifacts ship here. Initial third-party setup may need the network. The optional exporter can check inventory with `koakuma verify .`. Execute only trusted source trees.\n\n## Scope and credit\n\nThis is an engineering candidate. No new mathematical verdict, independent release approval or hosted CI is claimed. See the upstream [paper index]({}/tree/{}/papers) for authoritative references, errata, partial results and exclusions. Copied historical records may refer to files in that revision.\n\nLeanGeometry contributors include Hong-Rui and Yijie Miao. Original contributions are under [Apache 2.0](LICENSE). Retain [notices and third-party licenses](provenance/licenses.json). External git dependencies remain under their own terms.\n",
        c.name, c.paper, c.status, c.revision, c.url, c.revision, c.entry, c.url, c.revision
    );
    if c.qin {
        readme.push_str("\nScope covers the KAWA library, integration and compatibility modules. It excludes the separate examples/kawa research build. The Qin path package is a subset of the maintained snapshot. Its source map and historical notices describe the full upstream. Only Lake targets needed here remain in its configuration.\n");
    }
    if c.portable || !c.targets.is_empty() {
        readme = format!(
            "# {}\n\n{}\n\nLocal {} snapshot of [the source]({}/tree/{}). Import `{}`. The [configuration](provenance/source-revision.json) records all roots and checks. [Dependency graph](provenance/dependency-graph.json) and [source hashes](provenance/exported-modules.json).\n\nUse elan, Git, Bash, and Python 3.11+. From a fresh trusted checkout run `bash scripts/ci.sh`. For a prepared copy run `bash scripts/verify.sh`. Installation may use the network.\n\nGenerated import checks exercise only the selected modules and names. No full-paper or independent review is claimed. Preserve the [license](LICENSE), [notices](provenance/licenses.json) and credits in the sources.\n",
            c.name, c.paper, c.status, c.url, c.revision, c.entry
        );
    }
    if c.mathlib_only {
        readme.push_str("\nMathlib is the sole direct Lake dependency. The manifest also locks its transitive dependencies. Required extra libraries are local Lean sources with their notices. See provenance/licenses.json.\n");
    }
    if let Some(pin) = &tau {
        readme.push_str(&format!("\nThe local [Tau Ceti sources](vendor/TauCeti/) are unmodified files by the Tau Ceti contributors at [{}]({}/tree/{}), distributed with their [Apache 2.0 license](vendor/TauCeti/LICENSE). The local library uses only the required module closure.\n",pin["rev"].as_str().unwrap(),pin["url"].as_str().unwrap().trim_end_matches(".git"),pin["rev"].as_str().unwrap()));
    }
    files.insert("README.md".into(), readme.into_bytes());
    let mut sums = String::new();
    for (p, bytes) in &files {
        let txt = String::from_utf8_lossy(bytes);
        ensure!(
            !["/Users/", "/home/", "-----BEGIN PRIVATE KEY-----", "ghp_"]
                .iter()
                .any(|v| txt.contains(v)),
            "review private reference in {p}"
        );
        let digest = match originals.get(p) {
            Some(record) => {
                ensure!(
                    src.files[p].bytes == *bytes,
                    "generated file overlaps input {p}"
                );
                record["sha256"]
                    .as_str()
                    .context("missing input hash")?
                    .to_owned()
            }
            None => hash(bytes),
        };
        sums.push_str(&format!("{digest}  {p}\n"));
    }
    let plan = json!({"source":c,"counts":counts,"units":["files","bytes"],"registrations":g.drivers.len(),"source_lean_files":src.available,"excluded_lean_files":src.available-originals.keys().filter(|p|p.ends_with(".lean")).count(),"providers":manifest["packages"],"adaptations":changes,"original_files":originals,"generated_files":files.keys().filter(|p| !originals.contains_key(*p)).collect::<Vec<_>>(),"files":files.keys().collect::<Vec<_>>(),"notice_files":notices,"inventory_digest":hash(sums.as_bytes()),"omissions":"Unreachable modules, original umbrellas, unselected clients, separate research builds, caches and unlisted resources."});
    files.insert("provenance/checksums.sha256".into(), sums.into_bytes());
    Ok(Output { plan, files })
}
fn checks(c: &Config) -> String {
    let mut s = String::from(
        r#"#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
unset LEAN_PATH LEAN_SRC_PATH LEAN_SYSROOT LAKE_PACKAGES_DIR ELAN_TOOLCHAIN
export PYTHONDONTWRITEBYTECODE=1
mkdir -p .lake/paper
: > .lake/paper/steps
step() { echo "$1" >> .lake/paper/steps; echo "== $1 =="; }
python=python3
if [[ ${OS:-} == Windows_NT ]]; then python=python; fi
step inventory
"$python" scripts/check_snapshot.py inventory
step build
lake build --wfail LeanGeometry LeanGeometryTests
step packages
lake env "$python" scripts/check_snapshot.py packages
step tests
lake test --wfail
step interface
lake env lean -j1 -DwarningAsError=true --run scripts/PaperInterface.lean $(cat provenance/public-modules.txt) > .lake/paper/interface.jsonl
step edges
lake env lean -j1 -DwarningAsError=true --run scripts/PaperEdges.lean $(cat provenance/public-modules.txt) > .lake/paper/edges.jsonl
step compare
"$python" scripts/check_snapshot.py compare
"#,
    );
    if c.portable {
        s = s.replace(
            "lake build --wfail LeanGeometry LeanGeometryTests",
            "lake build --wfail",
        );
    }
    if !c.targets.is_empty() {
        s.push_str("step targets\nlake env lean -j1 -DwarningAsError=true --run scripts/Targets.lean provenance/targets.tsv .lake/paper/interface.jsonl\n");
    }
    // Both lanes read the same completed build. Replay uses private temporary
    // files. Collect its exit code at the usual step for stable audit logs.
    if c.qin && !c.replay.is_empty() {
        s.push_str(&format!(
            "replay_adapted() {{ lake env python3 -Bu scripts/kawa/replay.py adapted --verbose {}; }}\n",
            c.replay.join(" ")
        ));
        s.push_str(
            r#"if [[ "${KOAKUMA_VERIFY_JOBS:-1}" == 2 ]]; then
  replay_adapted > .lake/paper/adapted.log 2> .lake/paper/adapted.err &
  adapted_pid=$!
  trap 'wait "$adapted_pid" || true' EXIT
fi
"#,
        );
    }
    if c.files
        .iter()
        .any(|p| p == "test/independent/LibraryAxioms.lean")
    {
        s.push_str(
            "step axioms\nlake env lean -j1 -DwarningAsError=true --run test/independent/LibraryAxioms.lean\n",
        );
    }
    for client in &c.clients {
        s.push_str(&format!(
            "step {client}\nlake env lean -j1 -DautoImplicit=false -DwarningAsError=true {client}\n"
        ));
    }
    if c.kawa_audit {
        s.push_str(
            r#"step kawa-clients
lake env python3 -Bu scripts/check_kawa.py
step kawa-tables
for table in axioms edges; do
  cmp ".lake/kawa-audit/$table.tsv" "docs/kawa-audits/$table.tsv"
done
step catalog
python3 -B scripts/kawa/catalog.py --check
node scripts/kawa/check_explorer.cjs
"#,
        );
    }
    if !c.replay.is_empty() {
        let args = c.replay.join(" ");
        s.push_str(&format!("step project\nlake env python3 -Bu scripts/kawa/replay.py project --verbose {args} | tee .lake/paper/project.log\n"));
        if c.qin {
            s.push_str(
                r#"step adapted
if [[ "${KOAKUMA_VERIFY_JOBS:-1}" == 2 ]]; then
  replay_rc=0
  wait "$adapted_pid" || replay_rc=$?
  trap - EXIT
  cat .lake/paper/adapted.log
  cat .lake/paper/adapted.err >&2
  if (( replay_rc != 0 )); then exit "$replay_rc"; fi
else
  replay_adapted | tee .lake/paper/adapted.log
fi
step timeouts
python3 -B scripts/kawa/review.py --adapted .lake/paper/adapted.log > .lake/paper/timeouts.tsv
"#,
            );
        }
    }
    if c.mathlib_only && c.qin {
        s = s.replace(
            "replay.py adapted --verbose",
            "replay.py adapted --objects .lake/build/lib/lean --verbose",
        );
    }
    s.push_str("step final-inventory\n\"$python\" scripts/check_snapshot.py inventory\n");
    s
}

#[cfg(all(test, unix))]
mod scheduler_tests {
    use super::*;

    // Replace only external commands in a disposable fixture. Check that a
    // failed background replay cannot advance the receipt or final inventory.
    #[test]
    fn serial_and_parallel_replay_propagate_errors_in_order() {
        let cfg: Config = toml::from_str(include_str!("../examples/kawa.toml")).unwrap();
        let script = checks(&cfg);
        let expected: Vec<_> = script
            .lines()
            .filter_map(|l| l.strip_prefix("step "))
            .collect();
        assert_eq!(expected.len(), 18);
        for jobs in ["1", "2"] {
            for fail in ["none", "project", "adapted"] {
                let d = tempfile::tempdir().unwrap();
                let root = d.path();
                fs::create_dir(root.join("scripts")).unwrap();
                fs::create_dir(root.join("provenance")).unwrap();
                fs::write(root.join("provenance/public-modules.txt"), "Pilot\n").unwrap();
                fs::write(root.join("scripts/verify.sh"), &script).unwrap();
                let mock = r#"
lake() {
  case " $* " in
    *" adapted "*) echo adapted-done; [[ "$FAIL" != adapted ]] || return 13 ;;
    *" project "*) echo project-done; [[ "$FAIL" != project ]] || return 17 ;;
  esac
  return 0
}
python3() { :; }
node() { :; }
cmp() { :; }
export -f lake python3 node cmp
bash scripts/verify.sh
"#;
                let output = std::process::Command::new("bash")
                    .current_dir(root)
                    .env("FAIL", fail)
                    .env("KOAKUMA_VERIFY_JOBS", jobs)
                    .args(["-c", mock])
                    .output()
                    .unwrap();
                let end = expected
                    .iter()
                    .position(|&s| s == fail)
                    .map_or(expected.len(), |i| i + 1);
                let steps = fs::read_to_string(root.join(".lake/paper/steps")).unwrap();
                assert_eq!(steps.lines().collect::<Vec<_>>(), &expected[..end]);
                assert_eq!(
                    output.status.code(),
                    Some(match fail {
                        "adapted" => 13,
                        "project" => 17,
                        _ => 0,
                    })
                );
                if fail != "project" {
                    assert_eq!(
                        fs::read_to_string(root.join(".lake/paper/adapted.log")).unwrap(),
                        "adapted-done\n"
                    );
                }
            }
        }
    }
}
