//! Optional, caller-owned header index. No graph, proof or verification data is cached.
use super::*;
use crate::package::hash;
use serde_json::Value;
use std::process::Command;

#[derive(Serialize, Deserialize)]
struct Entry {
    imports: Vec<Value>,
    checked: bool,
}
#[derive(Default, Serialize, Deserialize)]
pub struct Cache {
    #[serde(skip)]
    file: PathBuf,
    rows: BTreeMap<String, Entry>,
}
impl Cache {
    pub fn open(repo: &Path, dir: &Path, tc: &str, work: &Path) -> Result<Self> {
        if !dir.try_exists()? {
            fs::create_dir(package::destination(repo, dir)?)?;
        }
        let dir = dir.canonicalize()?;
        ensure!(
            !dir.starts_with(repo) && dir.is_dir(),
            "cache must be outside source"
        );
        let version = Command::new("lean")
            .current_dir(work)
            .env_remove("ELAN_TOOLCHAIN")
            .env_remove("LEAN_SYSROOT")
            .arg("--version")
            .output()?;
        ensure!(
            version.status.success(),
            "cannot identify Lean for header cache"
        );
        let key = hash(&serde_json::to_vec(&(
            "headers-v1",
            tc,
            version.stdout,
            include_str!("../lean/Headers.lean"),
        ))?);
        let file = dir.join(format!("{key}.json"));
        ensure!(!file.is_symlink(), "unsafe cache file");
        let mut cache = match fs::read(&file) {
            Ok(data) => decode(&key, &data).unwrap_or_else(|| {
                eprintln!("ignoring damaged header cache");
                Self::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(e.into()),
        };
        cache.file = file;
        Ok(cache)
    }
    pub fn lookup(&self, oid: &str) -> Option<(&Vec<Value>, bool)> {
        self.rows.get(oid).map(|r| (&r.imports, r.checked))
    }
    pub fn update(&mut self, oid: &str, imports: &[Value], checked: bool) -> Result<()> {
        if let Some(row) = self.rows.get_mut(oid) {
            ensure!(
                row.imports == imports,
                "inconsistent imports for Git blob {oid}"
            );
            row.checked |= checked;
        } else {
            self.rows.insert(
                oid.into(),
                Entry {
                    imports: imports.to_vec(),
                    checked,
                },
            );
        }
        Ok(())
    }
    pub fn save(&self) -> Result<()> {
        let mut tmp = tempfile::NamedTempFile::new_in(self.file.parent().unwrap())?;
        let payload = serde_json::to_vec(&self)?;
        let key = self.file.file_stem().unwrap().to_str().unwrap();
        writeln!(tmp, "{key} {}", hash(&payload))?;
        tmp.write_all(&payload)?;
        tmp.persist(&self.file)?;
        Ok(())
    }
}
fn decode(key: &str, data: &[u8]) -> Option<Cache> {
    let sep = data.iter().position(|&b| b == b'\n')?;
    let body = &data[sep + 1..];
    if data[..sep] != *format!("{key} {}", hash(body)).as_bytes() {
        return None;
    }
    serde_json::from_slice(body).ok()
}
