use super::*;
use serde_json::Value;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, BufWriter, Read, Seek};
use std::process::{Command, Stdio};

pub const Q: &str = "external/differential-geometry";
#[derive(Debug)]
pub struct Blob {
    pub oid: String,
    pub mode: String,
    pub bytes: Vec<u8>,
}
pub struct Source {
    pub repo: PathBuf,
    pub files: BTreeMap<String, Blob>,
    pub available: usize,
}
#[derive(Serialize, Deserialize)]
pub struct Graph {
    pub revision: String,
    pub drivers: Vec<String>,
    pub parents: BTreeMap<String, Option<String>>,
    pub paths: BTreeMap<String, String>,
    pub imports: BTreeMap<String, Vec<Value>>,
    pub external: BTreeSet<String>,
    pub generated_root: String,
}
pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = Command::new("git")
        .current_dir(repo)
        .arg("--no-replace-objects")
        .args(args)
        .output()?;
    ensure!(
        out.status.success(),
        "git failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8(out.stdout)?)
}
pub fn blobs(repo: &Path, meta: Vec<(String, String, String)>) -> Result<BTreeMap<String, Blob>> {
    // Feed a seekable request list to avoid a write/read round trip per
    // object and pipe deadlocks on large trees. Git still returns every
    // object in order with its ID, type and byte length.
    let mut requests = tempfile::tempfile()?;
    {
        let mut w = BufWriter::new(&requests);
        for (_, _, oid) in &meta {
            writeln!(w, "{oid}")?;
        }
        w.flush()?;
    }
    requests.rewind()?;
    let mut child = Command::new("git")
        .current_dir(repo)
        .args(["--no-replace-objects", "cat-file", "--batch", "--buffer"])
        .stdin(requests)
        .stdout(Stdio::piped())
        .spawn()?;
    let data = (|| -> Result<_> {
        let mut output = BufReader::with_capacity(128 * 1024, child.stdout.take().unwrap());
        let mut files = BTreeMap::new();
        for (p, mode, oid) in meta {
            let mut md = String::new();
            output.read_line(&mut md)?;
            let n = md
                .trim()
                .strip_prefix(&format!("{oid} blob "))
                .context("unexpected Git object")?
                .parse::<usize>()?;
            let mut bytes = vec![0; n];
            output.read_exact(&mut bytes)?;
            let mut sep = [0];
            output.read_exact(&mut sep)?;
            ensure!(sep == [10], "bad Git separator");
            files.insert(p, Blob { mode, oid, bytes });
        }
        ensure!(output.fill_buf()?.is_empty(), "unexpected extra Git object");
        Ok(files)
    })();
    // Reap Git even if a truncated response stopped the consumer early.
    let status = child.wait()?;
    let files = data?;
    ensure!(status.success(), "Git extraction failed");
    Ok(files)
}
impl Source {
    pub fn text(&self, p: &str) -> Result<&str> {
        Ok(std::str::from_utf8(
            &self
                .files
                .get(p)
                .with_context(|| format!("missing input {p}"))?
                .bytes,
        )?)
    }
    pub fn read(path: &Path, c: &Config) -> Result<Self> {
        let repo = path.canonicalize()?;
        ensure!(
            git(&repo, &["rev-parse", "--show-prefix"])?
                .trim()
                .is_empty(),
            "--repo must be the Git root"
        );
        let rev = &c.revision;
        ensure!(
            git(&repo, &["cat-file", "-t", rev])?.trim() == "commit",
            "source must be a commit"
        );
        let layout = if c.portable {
            Some(portable::Layout::parse(&git(
                &repo,
                &["show", &format!("{rev}:lakefile.toml")],
            )?)?)
        } else {
            None
        };
        let inv = git(&repo, &["ls-tree", "-rz", "--full-tree", rev])?;
        let mut meta = vec![];
        let mut available = 0;
        for rec in inv.split_terminator('\0') {
            let (md, p) = rec.split_once('\t').context("malformed git tree")?;
            let fields: Vec<_> = md.split_whitespace().collect();
            ensure!(fields.len() == 3, "malformed git metadata");
            if p.ends_with(".lean") {
                available += 1;
            }
            let lib = if let Some(layout) = &layout {
                if p.ends_with(".lean") && layout.module(p)?.is_none() {
                    continue;
                }
                true
            } else {
                p.starts_with("LeanGeometry/") || p.starts_with("test/LeanGeometryTests/")
            };
            if !(lib && p.ends_with(".lean")
                || (c.qin
                    && p.starts_with("external/differential-geometry/DifferentialGeometry/")
                    && p.ends_with(".lean"))
                || matches!(
                    p,
                    "lean-toolchain"
                        | "lakefile.toml"
                        | "LeanGeometry.lean"
                        | "lake-manifest.json"
                        | "test/LeanGeometryTests.lean"
                        | "LICENSE"
                        | "NOTICE"
                )
                || (c.qin
                    && matches!(
                        p,
                        "external/differential-geometry/lakefile.toml"
                            | "external/differential-geometry/lean-toolchain"
                            | "docs/upstreams.json"
                    ))
                || c.files.iter().chain(&c.clients).any(|a| a == p))
            {
                continue;
            }
            safe_file(p)?;
            ensure!(
                matches!(fields[0], "100644" | "100755") && fields[1] == "blob",
                "unsupported symlink/submodule {p}"
            );
            meta.push((p.to_owned(), fields[0].to_owned(), fields[2].to_owned()));
        }
        // The Qin archive has many inactive files. Only materialize its maintained modules.
        if c.qin {
            let raw = git(&repo, &["show", &format!("{rev}:docs/upstreams.json")])?;
            let v: Value = serde_json::from_str(&raw)?;
            let kept: BTreeSet<String> = serde_json::from_value(
                v["vendored"]["differential-geometry"]["maintained"].clone(),
            )?;
            meta.retain(|(p, _, _)| {
                !p.starts_with("external/differential-geometry/DifferentialGeometry/")
                    || !p.ends_with(".lean")
                    || kept.contains(&p[Q.len() + 1..p.len() - 5].replace('/', "."))
            });
        }
        let files = blobs(&repo, meta)?;
        Ok(Self {
            repo,
            files,
            available,
        })
    }

    pub fn paths(&self, c: &Config) -> Result<BTreeMap<String, String>> {
        let layout = c
            .portable
            .then(|| portable::Layout::parse(self.text("lakefile.toml")?))
            .transpose()?;
        let mut paths = BTreeMap::new();
        for p in self.files.keys() {
            if !p.ends_with(".lean") {
                continue;
            }
            let name = if let Some(layout) = &layout {
                layout.module(p)?.context("unknown Lean module")?
            } else if c.mathlib_only && p.starts_with("vendor/TauCeti/TauCeti/") {
                p["vendor/TauCeti/".len()..p.len() - 5].replace('/', ".")
            } else if p.starts_with("LeanGeometry/")
                || p.starts_with("test/LeanGeometryTests")
                || p.starts_with("external/differential-geometry/DifferentialGeometry/")
            {
                p.trim_start_matches("test/")
                    .trim_start_matches("external/differential-geometry/")
                    .trim_end_matches(".lean")
                    .replace('/', ".")
            } else if c.clients.contains(p) || p == "test/independent/LibraryAxioms.lean" {
                format!("@{p}")
            } else {
                continue;
            };
            ensure!(
                paths.insert(name.clone(), p.clone()).is_none(),
                "multiple providers of {name}"
            );
        }
        Ok(paths)
    }

    pub fn resolve(&mut self, c: &Config, cache_dir: Option<&Path>) -> Result<Graph> {
        let graph = self.resolve_local(c, cache_dir)?;
        if c.mathlib_only && !c.portable {
            mathlib::with_tau(self, c, graph, cache_dir)
        } else {
            Ok(graph)
        }
    }

    pub fn resolve_local(&self, c: &Config, cache_dir: Option<&Path>) -> Result<Graph> {
        let temp = tempfile::tempdir()?;
        let dir = temp.path();
        let tc = self.text("lean-toolchain")?.trim();
        ensure!(
            tc.starts_with("leanprover/lean4:v") && !tc.chars().any(char::is_whitespace),
            "expected versioned Lean toolchain"
        );
        fs::write(dir.join("lean-toolchain"), tc)?;
        let mut paths = self.paths(c)?;
        let mut cache = cache_dir
            .map(|d| cache::Cache::open(&self.repo, d, tc, dir))
            .transpose()?;
        let mut headers = BTreeMap::new();
        let mut checked = BTreeSet::new();
        let mut missing = BTreeMap::new();
        for (m, p) in &paths {
            if let Some((row, strict)) = cache.as_ref().and_then(|db| db.lookup(&self.files[p].oid))
            {
                headers.insert(m.clone(), row.clone());
                if strict {
                    checked.insert(m.clone());
                }
            } else {
                missing.insert(m.clone(), p.clone());
            }
        }
        if !missing.is_empty() {
            self.parse(c, dir, &missing, &mut headers, &mut checked)?;
        }
        let mut graph = resolve_graph(c, &headers)?;
        // A new root or a changed edge can reach previously scanned-only headers.
        let promoted: BTreeMap<_, _> = paths
            .iter()
            .filter(|(m, _)| required(c, &graph, m) && !checked.contains(*m))
            .map(|(m, p)| (m.clone(), p.clone()))
            .collect();
        if !promoted.is_empty() {
            self.parse(c, dir, &promoted, &mut headers, &mut checked)?;
        }
        if let Some(db) = &mut cache {
            eprintln!(
                "headers: {} hits, {} misses, {} promoted to strict",
                paths.len() - missing.len(),
                missing.len(),
                promoted.len()
            );
            if !missing.is_empty() || !promoted.is_empty() {
                for (m, p) in missing.iter().chain(&promoted) {
                    db.update(&self.files[p].oid, &headers[m], checked.contains(m))?;
                }
                db.save()?;
            }
        }
        paths.retain(|m, _| graph.parents.contains_key(m));
        graph.paths = paths;
        Ok(graph)
    }

    fn parse(
        &self,
        c: &Config,
        dir: &Path,
        paths: &BTreeMap<String, String>,
        headers: &mut BTreeMap<String, Vec<Value>>,
        checked: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut pack =
            BufWriter::with_capacity(256 * 1024, fs::File::create(dir.join("sources.bin"))?);
        let mut index = BufWriter::new(fs::File::create(dir.join("index.tsv"))?);
        for path in paths.values() {
            let bytes = &self.files[path].bytes;
            writeln!(index, "{}\t{path}", bytes.len())?;
            pack.write_all(bytes)?;
        }
        pack.flush()?;
        index.flush()?;
        fs::write(
            dir.join("Headers.lean"),
            include_bytes!("../lean/Headers.lean"),
        )?;
        let mut parser = Command::new("lean")
            .current_dir(dir)
            .env_remove("LEAN_PATH")
            .env_remove("LEAN_SYSROOT")
            .env_remove("LEAN_SRC_PATH")
            .env_remove("ELAN_TOOLCHAIN")
            .args(["-j4", "-DwarningAsError=true", "--run", "Headers.lean"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(fs::File::create(dir.join("parser.err"))?)
            .spawn()
            .context("need the pinned Lean toolchain")?;
        let result = (|| {
            let mut rows = BufReader::new(parser.stdout.take().unwrap());

            for (i, m) in paths.keys().enumerate() {
                let row = read_row(&mut rows, i)?;
                if let Some(old) = headers.insert(m.clone(), row) {
                    ensure!(headers[m] == old, "stale cached imports for {m}");
                }
            }
            let graph = resolve_graph(c, headers)?;
            let selected: Vec<_> = paths
                .keys()
                .enumerate()
                .filter(|(_, m)| required(c, &graph, m))
                .collect();
            let ids = selected
                .iter()
                .map(|(i, _)| i.to_string())
                .collect::<Vec<_>>()
                .join(" ");
            writeln!(parser.stdin.take().unwrap(), "{ids}")?;
            for (i, m) in selected {
                ensure!(
                    read_row(&mut rows, i)? == headers[m],
                    "Lean header parser mismatch for {m}"
                );
                checked.insert(m.clone());
            }
            ensure!(rows.fill_buf()?.is_empty(), "unexpected extra Lean header");
            Ok(())
        })();
        // A graph error can happen while Lean is still waiting for the list.
        if result.is_err() {
            let _ = parser.kill();
        }
        let status = parser.wait()?;
        let diagnostics = fs::read_to_string(dir.join("parser.err"))?;
        if !status.success() && !diagnostics.trim().is_empty() {
            anyhow::bail!("bad header or Lean parser error: {diagnostics}");
        }
        result?;
        ensure!(status.success(), "Lean parser exited with {status}");
        Ok(())
    }
}

fn required(c: &Config, g: &Graph, module: &str) -> bool {
    (!c.portable && module == "LeanGeometryTests") || g.parents.contains_key(module)
}

fn read_row(reader: &mut impl BufRead, expected: usize) -> Result<Vec<Value>> {
    let mut line = String::new();
    ensure!(
        reader.read_line(&mut line)? > 0,
        "bad header: incomplete Lean response"
    );
    let (index, imports): (usize, Vec<Value>) =
        serde_json::from_str(&line).with_context(|| format!("bad header response: {line}"))?;
    ensure!(index == expected, "Lean header index mismatch");
    Ok(imports)
}

fn resolve_graph(c: &Config, headers: &BTreeMap<String, Vec<Value>>) -> Result<Graph> {
    if c.portable {
        let mut seeds = c.roots.clone();
        seeds.extend(c.tests.iter().cloned());
        let mut g = closure(headers, seeds, &c.entry, true)?;
        g.drivers = c.tests.clone();
        g.revision = c.revision.clone();
        return Ok(g);
    }
    let registered: BTreeSet<_> = headers
        .get("LeanGeometryTests")
        .context("missing test registry")?
        .iter()
        .filter_map(|x| x["module"].as_str())
        .collect();
    let mut drivers = BTreeSet::new();
    for pattern in &c.tests {
        let found: Vec<_> = registered
            .iter()
            .filter(|n| {
                if pattern.ends_with('.') {
                    n.starts_with(pattern)
                } else {
                    **n == pattern
                }
            })
            .collect();
        ensure!(!found.is_empty(), "missing test registration {pattern}");
        drivers.extend(found.into_iter().map(|n| n.to_string()));
    }
    let mut seeds = c.roots.clone();
    seeds.extend(drivers.iter().cloned());
    seeds.extend(c.clients.iter().map(|p| format!("@{p}")));
    if c.files
        .iter()
        .any(|p| p == "test/independent/LibraryAxioms.lean")
    {
        seeds.push("@test/independent/LibraryAxioms.lean".to_owned());
    }
    let mut graph = closure(headers, seeds, &c.entry, false)?;
    graph.drivers = drivers.into_iter().collect();
    graph.revision = c.revision.clone();
    for pattern in c.tests.iter().filter(|s| s.ends_with('.')) {
        for name in headers.keys().filter(|m| m.starts_with(pattern)) {
            ensure!(graph.parents.contains_key(name), "unreachable test {name}");
        }
    }
    Ok(graph)
}

fn closure(
    headers: &BTreeMap<String, Vec<Value>>,
    seeds: Vec<String>,
    entry: &str,
    portable: bool,
) -> Result<Graph> {
    let mut parents = BTreeMap::new();
    let mut queue = VecDeque::new();
    for m in seeds {
        ensure!(headers.contains_key(&m), "unknown root {m}");
        if parents.insert(m.clone(), None).is_none() {
            queue.push_back(m);
        }
    }
    let mut edges = BTreeMap::new();
    let mut external = BTreeSet::new();
    while let Some(m) = queue.pop_front() {
        let imports = &headers[&m];
        for x in imports {
            let dep = x["module"].as_str().context("malformed import")?;
            let is_test = m.starts_with('@') || m.starts_with("LeanGeometryTests.");
            if !portable && dep == "LeanGeometry" {
                ensure!(is_test, "umbrella imported by library {m}");
                continue;
            }
            if headers.contains_key(dep) {
                ensure!(
                    portable || !dep.starts_with("LeanGeometryTests") || is_test,
                    "library imports tests at {m}"
                );
                ensure!(
                    portable
                        || (!m.starts_with("DifferentialGeometry.")
                            || dep.starts_with("DifferentialGeometry."))
                            && (!m.starts_with("TauCeti.") || dep.starts_with("TauCeti.")),
                    "cross-package import in {m}"
                );
                if !parents.contains_key(dep) {
                    parents.insert(dep.to_string(), Some(m.clone()));
                    queue.push_back(dep.to_string());
                }
            } else {
                ensure!(
                    matches!(
                        dep.split('.').next(),
                        Some(
                            "Init"
                                | "Std"
                                | "Lean"
                                | "Lake"
                                | "Mathlib"
                                | "Batteries"
                                | "Aesop"
                                | "Qq"
                                | "TauCeti"
                                | "ProofWidgets"
                                | "Plausible"
                        )
                    ),
                    "unresolved {dep} imported by {m}"
                );
                external.insert(dep.to_string());
            }
        }
        edges.insert(m, imports.clone());
    }
    fn visit<'a>(
        m: &'a str,
        edges: &'a BTreeMap<String, Vec<Value>>,
        active: &mut BTreeSet<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Result<()> {
        if done.contains(m) {
            return Ok(());
        }
        ensure!(active.insert(m), "import cycle through {m}");
        if let Some(deps) = edges.get(m) {
            for d in deps {
                visit(d["module"].as_str().unwrap(), edges, active, done)?;
            }
        }
        active.remove(m);
        done.insert(m);
        Ok(())
    }
    let mut done = BTreeSet::new();
    for m in edges.keys() {
        visit(m, &edges, &mut BTreeSet::new(), &mut done)?;
    }
    Ok(Graph {
        revision: String::new(),
        drivers: vec![],
        parents,
        paths: BTreeMap::new(),
        imports: edges,
        external,
        generated_root: entry.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn graph(data: &[(&str, &[&str])]) -> Result<Graph> {
        let rows = data
            .iter()
            .map(|(n, deps)| {
                (
                    n.to_string(),
                    deps.iter().map(|d| json!({"module":d})).collect(),
                )
            })
            .collect();
        closure(&rows, vec![data[0].0.to_string()], data[0].0, false)
    }
    #[test]
    fn diamond_shortest_path() {
        let g = graph(&[
            ("A", &["B", "C"]),
            ("B", &["D"]),
            ("C", &["D"]),
            ("D", &["Mathlib.X"]),
        ])
        .unwrap();
        assert_eq!(g.parents.len(), 4);
        assert_eq!(g.parents["D"].as_deref(), Some("B"));
        assert!(g.external.contains("Mathlib.X"));
    }
    #[test]
    fn reject_cycle() {
        assert!(
            graph(&[("A", &["B"]), ("B", &["A"])])
                .err()
                .unwrap()
                .to_string()
                .contains("cycle")
        );
    }
    #[test]
    fn reject_missing_module() {
        assert!(graph(&[("A", &["LeanGeometry.Absent"])]).is_err());
    }
    #[test]
    fn reject_provider_inversion() {
        assert!(
            graph(&[
                ("DifferentialGeometry.F", &["LeanGeometry.X"]),
                ("LeanGeometry.X", &[])
            ])
            .is_err()
        );
    }
    #[test]
    fn no_library_to_test_import() {
        assert!(
            graph(&[
                ("LeanGeometry.X", &["LeanGeometryTests.Y"]),
                ("LeanGeometryTests.Y", &[])
            ])
            .is_err()
        );
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    #[test]
    fn parser_row_requires_the_expected_index_and_a_complete_record() {
        for invalid in ["", "[7,[]]\n", "[0,{}]\n", "[0,["] {
            assert!(read_row(&mut invalid.as_bytes(), 0).is_err());
        }
        assert!(read_row(&mut "[0,[]]\n".as_bytes(), 0).unwrap().is_empty());
    }
}
