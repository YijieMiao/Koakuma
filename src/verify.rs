use super::*;
use package::{hash, pretty};
use serde_json::{Value, json};
use std::process::Command;
use walkdir::WalkDir;

pub const SUMS: &str = "provenance/checksums.sha256";
const REPORT: &str = ".lake/paper/verification.json";
const FREEZE: &str = "provenance/freeze.json";

fn ignored(p: &Path) -> bool {
    [".lake", ".git", "external/differential-geometry/.lake"]
        .iter()
        .any(|name| p == Path::new(name))
}
pub fn inventory(root: &Path) -> Result<(String, usize)> {
    let mut paths = BTreeSet::new();
    for ent in WalkDir::new(root)
        .min_depth(1)
        .into_iter()
        .filter_entry(|e| !ignored(e.path().strip_prefix(root).unwrap()))
    {
        let ent = ent?;
        ensure!(
            !ent.file_type().is_symlink(),
            "link in snapshot: {}",
            ent.path().display()
        );
        if ent.file_type().is_dir() {
            continue;
        }
        ensure!(
            ent.file_type().is_file(),
            "unexpected object {}",
            ent.path().display()
        );
        // Convert only names discovered on disk. Inventory records and Git paths
        // must still use literal forward slashes on every platform.
        let relative = ent.path().strip_prefix(root)?;
        let p = relative.to_str().context("non-UTF8 path")?;
        #[cfg(windows)]
        let normalized = p.replace('\\', "/");
        #[cfg(windows)]
        let p = normalized.as_str();
        safe_file(p)?;
        if p != SUMS && p != FREEZE {
            ensure!(paths.insert(p.to_owned()), "duplicate file {p}");
        }
    }
    let sums = fs::read_to_string(root.join(SUMS))?;
    for required in [
        "scripts/verify.sh",
        "provenance/source-revision.json",
        "lakefile.toml",
        "lean-toolchain",
        "lake-manifest.json",
    ] {
        ensure!(paths.contains(required), "missing input {required}");
    }
    let cfg: Value =
        serde_json::from_slice(&fs::read(root.join("provenance/source-revision.json"))?)?;
    if cfg["portable"] == true {
        ensure!(
            paths
                .iter()
                .any(|p| p == "KoakumaTests.lean" || p.ends_with("/KoakumaTests.lean")),
            "missing portable driver"
        );
    } else {
        for file in ["test/LeanGeometryTests.lean", "LeanGeometry.lean"] {
            ensure!(paths.contains(file), "missing input {file}");
        }
    }
    let mut prev = None;
    let count = paths.len();
    for line in sums.lines() {
        let (h, p) = line.split_once("  ").context("invalid checksum record")?;
        safe_file(p)?;
        ensure!(
            prev.is_none_or(|last| last < p),
            "duplicate or unsorted record {p}"
        );
        prev = Some(p);
        ensure!(paths.remove(p), "missing input {p}");
        ensure!(hash(&fs::read(root.join(p))?) == h, "changed file {p}");
    }
    ensure!(paths.is_empty(), "extra file: {:?}", paths.first());
    Ok((hash(sums.as_bytes()), count))
}
fn verification_shell() -> Result<Command> {
    // The Windows system bash.exe launches WSL. Use the Git for Windows
    // shell alongside the native tools that built the source project.
    #[cfg(windows)]
    {
        let git = Command::new("git").arg("--exec-path").output()?;
        ensure!(git.status.success(), "cannot locate Git for Windows");
        let exec = String::from_utf8(git.stdout)?;
        for root in Path::new(exec.trim()).ancestors().skip(1) {
            let bash = root.join("bin/bash.exe");
            if bash.is_file() && bash.with_file_name("git.exe").is_file() {
                return Ok(Command::new(bash));
            }
        }
        anyhow::bail!("verification requires Git for Windows with Git Bash")
    }
    #[cfg(not(windows))]
    Ok(Command::new("bash"))
}

pub fn verify(
    dir: &Path,
    run: bool,
    jobs: u8,
    against: Option<&Path>,
    no_build: bool,
) -> Result<()> {
    let dir = dir.canonicalize()?;
    let (digest, count) = inventory(&dir)?;
    println!("Inventory OK: {count} files, sha256 {digest}");
    if let Some(baseline) = against {
        let (receipt, steps) = fast::receipt(&dir, baseline, &digest)?;
        println!(
            "Exact match to {steps} previously passed steps, receipt sha256 {receipt}. No new Lean run or receipt."
        );
        return Ok(());
    }
    if no_build {
        return fast::preflight(&dir, &digest);
    }
    if !run {
        return Ok(());
    }
    let begin = std::time::Instant::now();
    let logdir = dir.join(".lake/paper");
    for p in [
        dir.join(".lake"),
        logdir.clone(),
        dir.join(".lake/kawa-audit"),
    ] {
        ensure!(!p.is_symlink(), "unsafe build directory {}", p.display());
    }
    fs::create_dir_all(&logdir)?;
    let script = fs::read_to_string(dir.join("scripts/verify.sh"))?;
    ensure!(
        jobs == 1 || script.contains("KOAKUMA_VERIFY_JOBS"),
        "this snapshot has no parallel Qin verification stage, use --jobs 1"
    );
    let expected: Vec<_> = script
        .lines()
        .filter_map(|l| l.strip_prefix("step "))
        .collect();
    ensure!(
        expected.last() == Some(&"final-inventory"),
        "unrecognized verification script"
    );
    for name in ["steps", "verify.log", "verification.json"] {
        ensure!(!logdir.join(name).is_symlink(), "unsafe evidence path");
    }
    fs::write(logdir.join("steps"), "")?;
    let log = fs::File::create(logdir.join("verify.log"))?;
    let mut report = json!({"inventory":digest,"status":"running","jobs":jobs,"isolation":"caller-managed","review":"pending"});
    fs::write(dir.join(REPORT), pretty(&report)?)?;
    let status = verification_shell()?
        .current_dir(&dir)
        .arg("scripts/verify.sh")
        .env("KOAKUMA_VERIFY_JOBS", jobs.to_string())
        .stdout(log.try_clone()?)
        .stderr(log)
        .status()?;
    report["elapsed_seconds"] = json!(begin.elapsed().as_secs());
    report["exit_code"] = json!(status.code());
    let record = fs::read_to_string(logdir.join("steps"))?;
    let actual: Vec<_> = record.lines().collect();
    if status.success() && actual == expected {
        report["module_artifacts"] = json!(delta::index(&dir)?);
    }
    let end = inventory(&dir);
    let good =
        status.success() && actual == expected && end.as_ref().is_ok_and(|(sum, _)| sum == &digest);
    if let Err(e) = end {
        report["error"] = json!(e.to_string());
    }
    report["checks"] = json!(
        expected
            .iter()
            .enumerate()
            .map(|(i, name)| {
                let outcome = if actual.get(i) != Some(name) {
                    "not_run"
                } else if i + 1 == actual.len() && !good {
                    "failed"
                } else {
                    "passed"
                };
                json!({"step":name,"status":outcome})
            })
            .collect::<Vec<_>>()
    );
    report["log_sha256"] = json!(hash(&fs::read(logdir.join("verify.log"))?));
    report["status"] = json!(if good { "passed" } else { "failed" });
    fs::write(dir.join(REPORT), pretty(&report)?)?;
    ensure!(good, "checks failed, see .lake/paper/verify.log");
    println!(
        "Local checks passed. Isolation, comparison with source and independent review are separate."
    );
    Ok(())
}
pub fn freeze(dir: &Path) -> Result<()> {
    let (digest, _) = inventory(dir)?;
    let (receipt, _) = fast::receipt(dir, &dir.join(".lake/paper"), &digest)?;
    let v = json!({"verification_sha256":receipt,"inventory":digest,"status":"local candidate","public_release":false,"independent_review":"pending","source":serde_json::from_slice::<Value>(&fs::read(dir.join("provenance/source-revision.json"))?)?});
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dir.join(FREEZE))?;
    f.write_all(&pretty(&v)?)?;
    println!("Recorded local candidate only.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_inventory_uses_git_paths_and_rejects_changes() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let mut sums = String::new();
        for (name, data) in [
            ("example/KoakumaTests.lean", "import Init\n"),
            ("lake-manifest.json", "{}"),
            ("lakefile.toml", "name = 'Demo'\n"),
            ("lean-toolchain", "leanprover/lean4:v4.36.0\n"),
            ("provenance/source-revision.json", r#"{"portable":true}"#),
            ("scripts/verify.sh", "#!/usr/bin/env bash\n"),
        ] {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(path, data)?;
            sums.push_str(&format!("{}  {name}\n", hash(data.as_bytes())));
        }
        fs::create_dir_all(root.join("external/differential-geometry/.lake/build"))?;
        fs::write(
            root.join("external/differential-geometry/.lake/build/test"),
            "ignored",
        )?;
        fs::write(root.join(SUMS), &sums)?;
        assert_eq!(inventory(root)?, (hash(sums.as_bytes()), 6));
        fs::write(root.join(SUMS), sums.replace("scripts/", r"scripts\"))?;
        assert!(
            inventory(root)
                .unwrap_err()
                .to_string()
                .contains("unsafe relative path")
        );
        fs::write(root.join(SUMS), &sums)?;
        fs::write(root.join("example/KoakumaTests.lean"), "changed")?;
        assert!(
            inventory(root)
                .unwrap_err()
                .to_string()
                .contains("changed file")
        );
        Ok(())
    }
}
