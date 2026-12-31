//! Static Lake TOML projects. Keep package/library options and replace only
//! the build targets, dependency revisions and generated test driver.
use super::*;
use crate::source::{Graph, Source};
use serde_json::{Value, json};
use toml::{Table, Value as Toml};

const DRIVER: &str = "KoakumaTests";

#[derive(Debug)]
struct Library {
    prefix: String,
    patterns: Vec<String>,
}

impl Library {
    fn matches(&self, name: &str) -> bool {
        self.patterns.iter().any(|pattern| {
            if let Some(prefix) = pattern
                .strip_suffix(".*")
                .or_else(|| pattern.strip_suffix(".+"))
            {
                (pattern.ends_with('*') && name == prefix)
                    || name
                        .strip_prefix(prefix)
                        .is_some_and(|s| s.starts_with('.'))
            } else {
                name == pattern
            }
        })
    }
}

#[derive(Debug)]
pub struct Layout {
    config: Table,
    prefix: String,
    libs: Vec<Library>,
}

fn source_prefix(table: &Table) -> Result<String> {
    let Some(dir) = table.get("srcDir") else {
        return Ok(String::new());
    };
    let dir = dir.as_str().context("invalid srcDir")?;
    if dir == "." || dir == "./" {
        return Ok(String::new());
    }
    let dir = dir.strip_prefix("./").unwrap_or(dir);
    let dir = dir.strip_suffix('/').unwrap_or(dir);
    safe_file(dir)?;
    Ok(format!("{dir}/"))
}

fn fields(table: &Table, permitted: &[&str]) -> Result<()> {
    for key in table.keys() {
        ensure!(
            permitted.contains(&key.as_str()),
            "unsupported Lake field {key}"
        );
    }
    Ok(())
}

fn package_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn name_of(t: &Table) -> Result<&str> {
    t.get("name")
        .and_then(Toml::as_str)
        .context("missing Lake name")
}

impl Layout {
    pub fn parse(text: &str) -> Result<Self> {
        let config: Table = toml::from_str(text)?;
        ensure!(package_name(name_of(&config)?), "unsupported package name");
        fields(
            &config,
            &[
                "name",
                "version",
                "srcDir",
                "defaultTargets",
                "testDriver",
                "testDriverArgs",
                "lintDriver",
                "lintDriverArgs",
                "lean_lib",
                "lean_exe",
                "require",
                "leanOptions",
                "description",
                "homepage",
                "keywords",
                "license",
                "reservoir",
                "fixedToolchain",
                "allowImportAll",
                "requiresModuleSystem",
                "allowNonModules",
                "platformIndependent",
            ],
        )?;
        if let Some(deps) = config.get("require") {
            for dep in deps.as_array().context("invalid require")? {
                let dep = dep.as_table().context("invalid requirement")?;
                fields(dep, &["name", "scope", "git", "rev"])?;
                ensure!(package_name(name_of(dep)?), "invalid dependency name");
            }
        }
        let prefix = source_prefix(&config)?;
        let mut libs = Vec::new();
        let mut names = BTreeSet::new();
        for entry in config
            .get("lean_lib")
            .and_then(Toml::as_array)
            .context("expected [[lean_lib]]")?
        {
            let lib = entry.as_table().context("invalid lean_lib")?;
            fields(
                lib,
                &[
                    "name",
                    "roots",
                    "globs",
                    "srcDir",
                    "leanOptions",
                    "allowImportAll",
                    "requiresModuleSystem",
                    "allowNonModules",
                    "platformIndependent",
                ],
            )?;
            let name = name_of(lib)?;
            ensure!(
                module(name) && name != DRIVER && names.insert(name),
                "invalid, duplicate or reserved library {name}"
            );
            let roots: Vec<String> = match lib.get("roots") {
                Some(roots) => roots.clone().try_into()?,
                None => vec![name.to_owned()],
            };
            let mut patterns = Vec::new();
            for root in roots {
                ensure!(module(&root), "invalid module root {root}");
                patterns.push(format!("{root}.*"));
            }
            if let Some(globs) = lib.get("globs") {
                let extra: Vec<String> = match globs {
                    Toml::String(s) => vec![s.clone()],
                    _ => globs.clone().try_into()?,
                };
                for glob in extra {
                    let root = glob
                        .strip_suffix(".*")
                        .or_else(|| glob.strip_suffix(".+"))
                        .unwrap_or(&glob);
                    ensure!(module(root), "unsupported glob {glob}");
                    patterns.push(glob);
                }
            }
            let lib = Library {
                prefix: prefix.clone() + &source_prefix(lib)?,
                patterns,
            };
            ensure!(
                !lib.matches(DRIVER)
                    && !lib.patterns.iter().any(|s| s.starts_with("KoakumaTests.")),
                "reserved module {DRIVER}"
            );
            libs.push(lib);
        }
        ensure!(!libs.is_empty(), "missing library");
        Ok(Self {
            config,
            prefix,
            libs,
        })
    }

    // Reject a second provider even when its srcDir differs. Lake resolves
    // imports by module name, independently of our exported file inventory.
    fn provider(&self, path: &str) -> Result<Option<(usize, String)>> {
        let Some(stem) = path.strip_suffix(".lean") else {
            return Ok(None);
        };
        ensure!(
            stem != format!("{}{DRIVER}", self.prefix),
            "reserved test driver {path}"
        );
        let mut matched = None;
        for (i, lib) in self.libs.iter().enumerate() {
            let Some(relative) = stem.strip_prefix(&lib.prefix) else {
                continue;
            };
            let name = relative.replace('/', ".");
            if lib.matches(&name) {
                safe_file(path)?;
                ensure!(
                    module(&name) && !relative.contains('.'),
                    "unsupported module path {path}"
                );
                ensure!(
                    matched.is_none() && self.libs.iter().filter(|l| l.matches(&name)).count() == 1,
                    "ambiguous library provider for {name} at {path}"
                );
                matched = Some((i, name));
            }
        }
        Ok(matched)
    }

    pub fn module(&self, path: &str) -> Result<Option<String>> {
        Ok(self.provider(path)?.map(|(_, name)| name))
    }
}

pub fn driver_path(src: &Source) -> Result<String> {
    let layout = Layout::parse(src.text("lakefile.toml")?)?;
    Ok(format!("{}{DRIVER}.lean", layout.prefix))
}

fn git_url(url: &str) -> bool {
    url.strip_prefix("https://")
        .and_then(|s| s.split_once('/'))
        .is_some_and(|(host, path)| {
            !host.is_empty()
                && !path.is_empty()
                && !url.contains(['@', '?', '#', '\\'])
                && !url.chars().any(|c| c.is_control() || c.is_whitespace())
        })
}

fn pin(config: &mut Table, manifest: &mut Value) -> Result<()> {
    for (key, expected) in [
        ("packagesDir", ".lake/packages"),
        ("lakeDir", ".lake"),
        ("name", name_of(config)?),
    ] {
        ensure!(
            manifest.get(key).is_none_or(|v| v == expected),
            "unexpected manifest {key}"
        );
    }
    let packages = manifest["packages"]
        .as_array_mut()
        .context("missing package locks")?;
    let mut pins = BTreeMap::new();
    for (i, p) in packages.iter().enumerate() {
        let name = p["name"].as_str().context("missing lock name")?;
        ensure!(
            package_name(name) && pins.insert(name.to_owned(), i).is_none(),
            "invalid or duplicate lock {name}"
        );
        ensure!(
            p["type"] == "git"
                && p["url"].as_str().is_some_and(git_url)
                && p["rev"].as_str().is_some_and(is_sha),
            "unlocked dependency {name}"
        );
        for key in ["configFile", "manifestFile", "subDir"] {
            if !p[key].is_null() {
                safe_file(p[key].as_str().context("invalid dependency path")?)?;
            }
        }
    }
    let Some(deps) = config.get_mut("require") else {
        ensure!(packages.is_empty(), "unexpected dependency locks");
        return Ok(());
    };
    let deps = deps.as_array_mut().context("invalid require")?;
    ensure!(
        !deps.is_empty() || packages.is_empty(),
        "unexpected dependency locks"
    );
    let mut seen = BTreeSet::new();
    for dep in deps {
        let dep = dep.as_table_mut().context("invalid dependency")?;
        let name = name_of(dep)?;
        ensure!(seen.insert(name.to_owned()), "duplicate requirement {name}");
        let lock = &mut packages[*pins
            .get(name)
            .with_context(|| format!("missing lock for {name}"))?];
        let url = lock["url"].as_str().unwrap();
        let rev = lock["rev"].as_str().unwrap();
        if let Some(git) = dep.get("git") {
            ensure!(git.as_str() == Some(url), "origin mismatch for {name}");
        } else {
            let scope = dep
                .get("scope")
                .and_then(Toml::as_str)
                .context("missing Git URL or scope")?;
            ensure!(
                !scope.is_empty() && lock["scope"] == scope,
                "scope mismatch for {name}"
            );
        }
        ensure!(
            lock["subDir"].is_null(),
            "unsupported dependency subdirectory for {name}"
        );
        if let Some(input) = dep.get("rev") {
            let input = input.as_str().context("invalid Git revision")?;
            ensure!(
                input == rev || (!is_sha(input) && lock["inputRev"] == input),
                "revision mismatch for {name}"
            );
        }
        dep.insert("git".into(), Toml::String(url.to_owned()));
        dep.insert("rev".into(), Toml::String(rev.to_owned()));
        lock["inputRev"] = lock["rev"].clone();
    }
    Ok(())
}

pub fn lake(src: &Source, g: &Graph) -> Result<(String, Value)> {
    let layout = Layout::parse(src.text("lakefile.toml")?)?;
    let has_deps = layout
        .config
        .get("require")
        .and_then(Toml::as_array)
        .is_some_and(|d| !d.is_empty());
    for name in &g.external {
        ensure!(
            !layout.libs.iter().any(|lib| lib.matches(name)),
            "missing local module {name}"
        );
        ensure!(
            has_deps
                || matches!(
                    name.split('.').next(),
                    Some("Init" | "Lean" | "Lake" | "Std")
                ),
            "no dependency provides {name}"
        );
    }
    let mut globs = vec![Vec::new(); layout.libs.len()];
    for (name, path) in &g.paths {
        let (i, provided) = layout.provider(path)?.context("unknown local module")?;
        ensure!(&provided == name, "module path mismatch at {path}");
        globs[i].push(Toml::String(provided));
    }
    let mut config = layout.config;
    let mut lock = if src.files.contains_key("lake-manifest.json") {
        serde_json::from_str(src.text("lake-manifest.json")?)?
    } else {
        json!({"version":"1.3.0", "packagesDir":".lake/packages", "packages":[],
            "name":name_of(&config)?, "lakeDir":".lake",
            "fixedToolchain":config.get("fixedToolchain").and_then(Toml::as_bool).unwrap_or(false)})
    };
    pin(&mut config, &mut lock)?;
    for field in ["lean_exe", "lintDriver", "lintDriverArgs", "testDriverArgs"] {
        config.remove(field);
    }
    let entries = config.remove("lean_lib").unwrap();
    let mut targets = Vec::new();
    let mut retained = Vec::new();
    for (entry, modules) in entries.as_array().unwrap().iter().zip(globs) {
        if modules.is_empty() {
            continue;
        }
        let mut lib = entry.as_table().unwrap().clone();
        targets.push(lib["name"].clone());
        lib.insert("globs".into(), Toml::Array(modules));
        retained.push(Toml::Table(lib));
    }
    ensure!(!retained.is_empty(), "no selected libraries");
    let driver = Toml::String(DRIVER.into());
    let mut test = Table::new();
    test.insert("name".into(), driver.clone());
    retained.push(Toml::Table(test));
    targets.push(driver.clone());
    config.insert("lean_lib".into(), Toml::Array(retained));
    config.insert("defaultTargets".into(), Toml::Array(targets));
    config.insert("testDriver".into(), driver);
    Ok((toml::to_string(&config)?, lock))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROJECT: &str = r#"
name = "paper"
srcDir = "lib"
[leanOptions]
autoImplicit = false
[[lean_lib]]
name = "Base"
[[lean_lib]]
name = "Details"
srcDir = "nested"
roots = ["A.B", "C"]
globs = ["Extra.One", "Other.+"]
"#;

    #[test]
    fn inventories_library_sources_and_explicit_globs() {
        let layout = Layout::parse(PROJECT).unwrap();
        for (path, expected) in [
            ("lib/Base.lean", "Base"),
            ("lib/Base/One.lean", "Base.One"),
            ("lib/nested/A/B/Two.lean", "A.B.Two"),
            ("lib/nested/C.lean", "C"),
            ("lib/nested/Extra/One.lean", "Extra.One"),
            ("lib/nested/Other/Two.lean", "Other.Two"),
        ] {
            assert_eq!(layout.module(path).unwrap().as_deref(), Some(expected));
        }
        for path in [
            "lib/BaseExtra.lean",
            "lib/nested/Other.lean",
            "lib/nested/Details.lean",
            "lib/nested/Extra/One/Two.lean",
            "lib/A/B.lean",
            "lib/Base.md",
        ] {
            assert!(layout.module(path).unwrap().is_none());
        }
        assert!(layout.module("lib/KoakumaTests.lean").is_err());
    }

    #[test]
    fn rejects_unsafe_layouts_and_ambiguous_providers() {
        for bad in [
            PROJECT.replace("\"nested\"", "\"../outside\""),
            PROJECT.replace("\"lib\"", "\"/other\""),
            PROJECT.replace("\"lib\"", "\".git\""),
            PROJECT.replace("\"Base\"", "\"KoakumaTests\""),
            format!("{PROJECT}\n[[require]]\nname='Provider'\npath='../unlocked'"),
            format!("{PROJECT}\nplugins=['../library']"),
        ] {
            assert!(Layout::parse(&bad).is_err(), "{bad}");
        }
        let overlap = Layout::parse(&PROJECT.replace("\"C\"", "\"Base.Sub\"")).unwrap();
        assert!(overlap.module("lib/Base/Sub.lean").is_err());
    }

    const REQUIRE: &str = r#"
[[require]]
name = "Foo"
git = "https://example.org/foo"
rev = "main"
"#;

    #[test]
    fn locks_direct_git_requirements_and_checks_transitive_entries() {
        let config: Table = toml::from_str(&format!("{PROJECT}{REQUIRE}")).unwrap();
        let sha = "a".repeat(40);
        let lock = json!({"packages":[{"name":"Foo", "type":"git", "url":"https://example.org/foo",
            "inputRev":"main", "rev":sha}]});
        let (mut pinned, mut manifest) = (config.clone(), lock.clone());
        pin(&mut pinned, &mut manifest).unwrap();
        assert_eq!(pinned["require"][0]["rev"].as_str(), Some(sha.as_str()));
        assert_eq!(manifest["packages"][0]["inputRev"], sha);
        for (key, value) in [
            ("type", "path"),
            ("rev", "main"),
            ("inputRev", "other"),
            ("url", "https://other.org/foo"),
            ("configFile", "../escape"),
        ] {
            let mut bad = lock.clone();
            bad["packages"][0][key] = json!(value);
            assert!(pin(&mut config.clone(), &mut bad).is_err());
        }
        let mut bad = lock;
        bad["packages"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"Indirect", "type":"path"}));
        assert!(pin(&mut config.clone(), &mut bad).is_err());
    }
}
