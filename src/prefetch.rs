//! Plan cache requests from the recorded import graph. Only an explicit fetch
//! may start external programs, including Git and Lake.
use super::*;
use serde_json::{Value, json};
use std::process::{Command, Stdio};

#[derive(clap::Args)]
pub struct Options {
    /// Exported snapshot directory.
    dir: PathBuf,
    /// Run the cache client in a trusted snapshot. May download packages and artifacts.
    #[arg(long)]
    fetch: bool,
}

#[derive(Deserialize)]
struct Graph {
    revision: String,
    paths: BTreeMap<String, String>,
    imports: BTreeMap<String, Vec<Import>>,
    external: BTreeSet<String>,
}

#[derive(Deserialize)]
struct Import {
    module: String,
}

fn mathlib(name: &str) -> bool {
    name == "Mathlib" || name.starts_with("Mathlib.")
}

fn targets(graph: &Graph) -> Result<BTreeSet<&str>> {
    ensure!(
        !graph.paths.is_empty() && graph.imports.keys().eq(graph.paths.keys()),
        "incomplete import graph"
    );
    // Include every retained module, including tests, clients and vendored
    // libraries. A module supplied by the snapshot is never a cache target.
    let mut roots = BTreeSet::new();
    for edge in graph.imports.values().flatten() {
        let name = edge.module.as_str();
        if mathlib(name) && !graph.paths.contains_key(name) {
            ensure!(module(name), "invalid Mathlib module name");
            roots.insert(name);
        }
    }
    ensure!(
        roots.iter().copied().eq(graph
            .external
            .iter()
            .map(String::as_str)
            .filter(|s| mathlib(s))),
        "Mathlib imports differ from external module list"
    );
    Ok(roots)
}

fn upstream(url: &str) -> bool {
    url.strip_suffix(".git").unwrap_or(url) == "https://github.com/leanprover-community/mathlib4"
}

fn pin<'a>(lake: &toml::Value, lock: &'a Value) -> Result<Option<&'a str>> {
    let packages = lock["packages"]
        .as_array()
        .context("missing package list")?;
    let mut matches = packages.iter().filter(|p| p["name"] == "mathlib");
    let package = matches.next();
    ensure!(matches.next().is_none(), "duplicate Mathlib lock");
    let requires = match lake.get("require") {
        Some(v) => v
            .as_array()
            .context("invalid Lake requirements")?
            .as_slice(),
        None => &[],
    };
    let mut direct = requires
        .iter()
        .filter(|p| p.get("name").and_then(toml::Value::as_str) == Some("mathlib"));
    let dependency = direct.next();
    ensure!(direct.next().is_none(), "duplicate Mathlib requirement");
    let Some(p) = package else {
        ensure!(dependency.is_none(), "missing Mathlib lock");
        return Ok(None);
    };
    let url = p["url"]
        .as_str()
        .filter(|s| upstream(s))
        .context("expected upstream Mathlib URL")?;
    let rev = p["rev"]
        .as_str()
        .filter(|s| is_sha(s))
        .context("expected full Mathlib Git revision")?;
    ensure!(
        p["type"] == "git"
            && p["subDir"].is_null()
            && lock
                .get("packagesDir")
                .is_none_or(|v| v == ".lake/packages")
            && lock.get("lakeDir").is_none_or(|v| v == ".lake"),
        "unsupported Mathlib package layout"
    );
    if let Some(req) = dependency {
        ensure!(
            req.get("git").and_then(toml::Value::as_str) == Some(url)
                && req.get("rev").and_then(toml::Value::as_str) == Some(rev)
                && req.get("path").is_none()
                && req.get("subDir").is_none(),
            "Mathlib requirement differs from the lock"
        );
    } else {
        ensure!(p["inherited"] == true, "missing Mathlib requirement");
    }
    Ok(Some(rev))
}

fn checkout(root: &Path, rev: &str, required: bool) -> Result<()> {
    let mut dir = root.to_path_buf();
    for part in [".lake", "packages", "mathlib", ".git"] {
        dir.push(part);
        ensure!(!dir.is_symlink(), "linked Mathlib checkout path");
        if part != ".git" && !required && !dir.try_exists()? {
            return Ok(());
        }
        ensure!(
            dir.is_dir(),
            "missing Mathlib checkout directory {}",
            dir.display()
        );
    }
    dir.pop();
    ensure!(
        source::git(&dir, &["rev-parse", "HEAD"])?.trim() == rev
            && upstream(source::git(&dir, &["remote", "get-url", "origin"])?.trim())
            && source::git(&dir, &["status", "--porcelain", "--untracked-files=normal"])?
                .is_empty(),
        "Mathlib checkout is dirty or differs from the pinned revision or origin"
    );
    Ok(())
}

fn fetch(root: &Path, rev: &str, modules: &BTreeSet<&str>) -> Result<()> {
    ensure!(!modules.is_empty(), "refusing an untargeted cache request");
    checkout(root, rev, false)?;
    let mut cmd = Command::new("lake");
    for key in [
        "LEAN_PATH",
        "LEAN_SRC_PATH",
        "LEAN_SYSROOT",
        "LAKE_PACKAGES_DIR",
        "ELAN_TOOLCHAIN",
    ] {
        cmd.env_remove(key);
    }
    let status = cmd
        .current_dir(root)
        .args(["exe", "cache", "get"])
        .args(modules)
        .env("MATHLIB_NO_CACHE_ON_UPDATE", "1")
        .stdout(Stdio::from(std::io::stderr()))
        .status()
        .context("starting the Mathlib cache client")?;
    ensure!(status.success(), "Mathlib cache command failed ({status})");
    checkout(root, rev, true)
}

pub fn run(opts: &Options) -> Result<()> {
    let root = opts.dir.canonicalize()?;
    let (digest, _) = verify::inventory(&root)?;
    let cfg: Value =
        serde_json::from_slice(&fs::read(root.join("provenance/source-revision.json"))?)?;
    let graph: Graph =
        serde_json::from_slice(&fs::read(root.join("provenance/dependency-graph.json"))?)?;
    ensure!(
        is_sha(&graph.revision) && cfg["revision"] == graph.revision,
        "import graph revision mismatch"
    );
    let modules = targets(&graph)?;
    let lake = toml::from_str(&fs::read_to_string(root.join("lakefile.toml"))?)?;
    let lock = serde_json::from_slice(&fs::read(root.join("lake-manifest.json"))?)?;
    let rev = pin(&lake, &lock)?;
    let status = if modules.is_empty() {
        "skipped"
    } else {
        let rev = rev.context("Mathlib imports require an exact Git lock")?;
        if opts.fetch {
            fetch(&root, rev, &modules)?;
            ensure!(
                verify::inventory(&root)?.0 == digest,
                "snapshot changed while fetching"
            );
            "command_succeeded"
        } else {
            "planned"
        }
    };
    print_json(&json!({
        "schema": "koakuma-prefetch-v1", "status": status,
        "revision": graph.revision, "inventory_sha256": digest,
        "mathlib_revision": rev, "modules": modules, "module_count": modules.len(),
        "imports_mathlib_root": modules.contains("Mathlib"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_owners_contribute_only_external_mathlib_modules() {
        let mut graph: Graph = serde_json::from_value(json!({
            "revision": "a".repeat(40),
            "paths": {"A":"A.lean", "Mathlib.Local":"Mathlib/Local.lean",
                "TauCeti.B":"vendor/TauCeti/TauCeti/B.lean", "@client":"test/Client.lean"},
            "imports": {
                "A":[{"module":"Mathlib.Local"}, {"module":"Mathlib.Z"}, {"module":"MathlibExtra"}],
                "Mathlib.Local":[],
                "TauCeti.B":[{"module":"Mathlib.A"}, {"module":"Mathlib.Z"}],
                "@client":[{"module":"Mathlib"}]
            },
            "external":["MathlibExtra", "Mathlib", "Mathlib.Z", "Mathlib.A"]
        }))
        .unwrap();
        assert_eq!(
            targets(&graph).unwrap(),
            BTreeSet::from(["Mathlib", "Mathlib.A", "Mathlib.Z"])
        );
        graph.external.remove("Mathlib.A");
        assert!(targets(&graph).is_err());
        graph.external.insert("Mathlib.*".into());
        graph.imports.get_mut("TauCeti.B").unwrap()[0].module = "Mathlib.*".into();
        assert!(targets(&graph).is_err());
        graph.imports.remove("A");
        assert!(targets(&graph).is_err());
    }

    #[test]
    fn requires_exact_upstream_lock_and_consistent_lake_requirement() {
        let url = "https://github.com/leanprover-community/mathlib4.git";
        let rev = "a".repeat(40);
        let lake: toml::Value = toml::from_str(&format!(
            "[[require]]\nname='mathlib'\ngit='{url}'\nrev='{rev}'"
        ))
        .unwrap();
        let row = json!({"name":"mathlib", "type":"git", "url":url, "rev":rev});
        let lock = json!({"packages":[row]});
        assert_eq!(pin(&lake, &lock).unwrap(), Some(rev.as_str()));
        for (k, v) in [
            ("type", "path"),
            ("url", "https://example.org/mathlib4"),
            ("rev", "main"),
            ("rev", &"b".repeat(40)),
            ("subDir", "elsewhere"),
        ] {
            let mut bad = lock.clone();
            bad["packages"][0][k] = json!(v);
            assert!(pin(&lake, &bad).is_err());
        }
        assert!(pin(&lake, &json!({"packages":[]})).is_err());
        assert!(pin(&lake, &json!({"packages":[row,row]})).is_err());
        let core: toml::Value = toml::from_str("name='Core'").unwrap();
        assert!(pin(&core, &json!({"packages":[]})).unwrap().is_none());
        assert!(pin(&core, &lock).is_err());
    }
}
