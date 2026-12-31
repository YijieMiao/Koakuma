//! Collapse supported non-Mathlib providers into ordinary local Lean libraries.
use super::*;
use crate::source::{Graph, Q, Source, git};
use serde_json::Value;

pub fn adapt(
    src: &Source,
    graph: &Graph,
    (lake, mut manifest): (String, Value),
) -> Result<(String, Value)> {
    let mut config: toml::Table = toml::from_str(&lake)?;
    let deps = config
        .get_mut("require")
        .and_then(toml::Value::as_array_mut)
        .context("missing Mathlib requirement")?;
    deps.retain(|r| r.get("name").and_then(toml::Value::as_str) == Some("mathlib"));
    ensure!(deps.len() == 1, "expected one Mathlib requirement");
    let packages = manifest["packages"]
        .as_array_mut()
        .context("missing lock")?;
    let math = packages
        .iter()
        .find(|r| r["name"] == "mathlib")
        .context("missing Mathlib lock")?
        .clone();
    ensure!(
        math["type"] == "git"
            && math["url"]
                .as_str()
                .is_some_and(|s| s.trim_end_matches(".git")
                    == "https://github.com/leanprover-community/mathlib4")
            && math["subDir"].is_null(),
        "expected the upstream Mathlib repository"
    );
    let rev = math["rev"]
        .as_str()
        .filter(|s| is_sha(s))
        .context("bad Mathlib revision")?;
    let repo = src.repo.join(".lake/packages/mathlib");
    let lock = git(&repo, &["show", &format!("{rev}:lake-manifest.json")])
        .context("need the pinned Mathlib Git objects in .lake/packages/mathlib")?;
    let lock: Value = serde_json::from_str(&lock)?;
    let parents = lock["packages"]
        .as_array()
        .context("missing Mathlib package closure")?;
    packages.retain(|p| p["name"] == "mathlib" || parents.iter().any(|q| q["name"] == p["name"]));
    ensure!(
        packages.len() == parents.len() + 1,
        "incomplete Mathlib dependency set"
    );
    for p in packages.iter_mut().filter(|p| p["name"] != "mathlib") {
        ensure!(
            parents.iter().any(|q| q["name"] == p["name"]
                && q["url"] == p["url"]
                && q["rev"] == p["rev"]
                && q["type"] == "git"
                && q.get("subDir") == p.get("subDir")),
            "dependency differs from Mathlib lock: {}",
            p["name"]
        );
        p["inherited"] = Value::Bool(true);
    }
    for m in &graph.external {
        let namespace = m.split('.').next().unwrap();
        if !matches!(namespace, "Init" | "Std" | "Lean" | "Lake") {
            ensure!(
                packages.iter().any(|p| p["name"]
                    .as_str()
                    .is_some_and(|n| n.eq_ignore_ascii_case(namespace))),
                "missing provider for {m}"
            );
        }
    }
    ensure!(
        graph.external.iter().all(|m| matches!(
            m.split('.').next(),
            Some(
                "Mathlib"
                    | "Init"
                    | "Lean"
                    | "Lake"
                    | "Std"
                    | "Batteries"
                    | "Aesop"
                    | "ProofWidgets"
                    | "Qq"
                    | "Plausible"
            )
        )),
        "unresolved provider outside Mathlib"
    );
    let libs = config
        .get_mut("lean_lib")
        .and_then(toml::Value::as_array_mut)
        .context("missing libraries")?;
    if graph
        .paths
        .values()
        .any(|p| p.starts_with("external/differential-geometry/DifferentialGeometry/"))
    {
        let trimmed = package::trim_qin(src.text(&format!("{Q}/lakefile.toml"))?, graph)?;
        let spec: toml::Value = toml::from_str(&trimmed)?;
        let mut lib = spec
            .get("lean_lib")
            .and_then(|ls| ls.get(0))
            .and_then(toml::Value::as_table)
            .context("unsupported vendor library")?
            .clone();
        lib.insert("srcDir".into(), toml::Value::String(Q.into()));
        lib.insert(
            "leanOptions".into(),
            spec.get("leanOptions")
                .context("missing Qin options")?
                .clone(),
        );
        libs.push(toml::Value::Table(lib));
    }
    if graph
        .paths
        .values()
        .any(|p| p.starts_with("vendor/TauCeti/TauCeti/"))
    {
        let spec: toml::Value = toml::from_str(src.text("vendor/TauCeti/lakefile.toml")?)?;
        let mut lib = spec
            .get("lean_lib")
            .and_then(|ls| ls.get(0))
            .and_then(toml::Value::as_table)
            .context("unsupported vendor library")?
            .clone();
        ensure!(
            lib.get("name").and_then(toml::Value::as_str) == Some("TauCeti"),
            "unexpected TauCeti library"
        );
        lib.insert(
            "srcDir".into(),
            toml::Value::String("vendor/TauCeti".into()),
        );
        lib.get_mut("leanOptions")
            .and_then(toml::Value::as_table_mut)
            .context("missing TauCeti options")?
            .insert("autoImplicit".into(), toml::Value::Boolean(true));
        lib.insert(
            "globs".into(),
            toml::Value::Array(
                graph
                    .paths
                    .keys()
                    .filter(|m| m.starts_with("TauCeti."))
                    .cloned()
                    .map(toml::Value::String)
                    .collect(),
            ),
        );
        libs.push(toml::Value::Table(lib));
    }
    Ok((toml::to_string(&config)?, manifest))
}

pub const TAU: &str = "vendor/TauCeti";
pub fn tau_pin(src: &Source) -> Result<Value> {
    let lock: Value = serde_json::from_str(src.text("lake-manifest.json")?)?;
    let package = lock["packages"]
        .as_array()
        .context("missing packages")?
        .iter()
        .find(|p| p["name"] == "TauCeti")
        .context("missing TauCeti lock")?;
    ensure!(
        package["type"] == "git"
            && package["url"] == "https://github.com/TauCetiProject/TauCeti.git"
            && package["rev"].as_str().is_some_and(is_sha),
        "unexpected TauCeti source"
    );
    Ok(package.clone())
}

// A lexical hint batches likely imports cheaply. Only the two Lean parsers decide
// membership. The outer loop feeds any missed imports back until none remain.
pub fn with_tau(
    src: &mut Source,
    c: &Config,
    mut graph: Graph,
    cache_dir: Option<&Path>,
) -> Result<Graph> {
    let needed = |g: &Graph| {
        g.external
            .iter()
            .filter(|m| m.starts_with("TauCeti."))
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    let mut roots = needed(&graph);
    if roots.is_empty() {
        return Ok(graph);
    }
    let pin = tau_pin(src)?;
    let rev = pin["rev"].as_str().context("missing revision")?;
    let repo = src.repo.join(".lake/packages/TauCeti");
    let tree = git(&repo, &["ls-tree", "-rz", "--full-tree", rev])
        .context("need the pinned TauCeti Git objects in .lake/packages/TauCeti")?;
    let mut available = BTreeMap::new();
    for line in tree.split_terminator('\0') {
        let (meta, p) = line.split_once('\t').context("bad TauCeti tree")?;
        let key = if p.starts_with("TauCeti/") && p.ends_with(".lean") {
            src.available += 1;
            p[..p.len() - 5].replace('/', ".")
        } else if matches!(p, "LICENSE" | "lean-toolchain" | "lakefile.toml" | "NOTICE") {
            p.to_owned()
        } else {
            continue;
        };
        safe_file(p)?;
        let md: Vec<_> = meta.split_whitespace().collect();
        ensure!(
            md.len() == 3 && matches!(md[0], "100644" | "100755") && md[1] == "blob",
            "unsupported TauCeti source {p}"
        );
        ensure!(
            available
                .insert(key, (format!("{TAU}/{p}"), md[0].into(), md[2].into()))
                .is_none(),
            "duplicate TauCeti module"
        );
    }
    roots.extend([
        "LICENSE".into(),
        "lean-toolchain".into(),
        "lakefile.toml".into(),
    ]);
    if available.contains_key("NOTICE") {
        roots.insert("NOTICE".into());
    }
    while !roots.is_empty() {
        let mut work = roots;
        while !work.is_empty() {
            let objects = work
                .iter()
                .map(|m| {
                    available
                        .remove(m)
                        .with_context(|| format!("unresolved pinned TauCeti module {m}"))
                })
                .collect::<Result<Vec<_>>>()?;
            work.clear();
            for (path, b) in source::blobs(&repo, objects)? {
                if path.ends_with(".lean") {
                    for word in std::str::from_utf8(&b.bytes)?.split_whitespace() {
                        if word.starts_with("TauCeti.") && available.contains_key(word) {
                            work.insert(word.to_owned());
                        }
                    }
                }
                ensure!(src.files.insert(path, b).is_none(), "TauCeti path conflict");
            }
        }
        ensure!(
            src.text("vendor/TauCeti/lean-toolchain")?.trim() == src.text("lean-toolchain")?.trim(),
            "TauCeti toolchain differs"
        );
        graph = src.resolve_local(c, cache_dir)?;
        roots = needed(&graph);
    }
    Ok(graph)
}
