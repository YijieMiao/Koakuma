//! Read-only comparisons with trusted previous evidence, and a separate Lake
//! preflight. Neither operation writes a verification receipt.
use super::*;
use crate::package::hash;
use serde_json::Value;
use std::process::Command;

fn read(dir: &Path, name: &str) -> Result<Vec<u8>> {
    let file = dir.join(name);
    ensure!(
        !file.is_symlink() && file.is_file(),
        "missing or linked evidence {name}"
    );
    fs::read(&file).with_context(|| format!("reading evidence {name}"))
}

fn timeout_table(log: &str) -> Result<String> {
    let mut table = "run\tindex\tmodule\ttimed_out_declaration\tmatched_entries\n".to_string();
    let mut pending = None;
    for line in log.lines() {
        if let Some(rest) = line.strip_prefix("TIMEOUT ") {
            let [idx, m, decl]: [&str; 3] = rest
                .split_whitespace()
                .collect::<Vec<_>>()
                .try_into()
                .map_err(|_| anyhow::anyhow!("bad timeout"))?;
            ensure!(
                pending.replace((idx, m, decl)).is_none(),
                "unexpected timeout pair"
            );
        } else if let Some(rest) = line.strip_prefix("MATCH ") {
            let (idx, m, decl) = pending.take().context("unpaired match")?;
            let (module, entries) = rest.split_once(' ').context("bad match")?;
            ensure!(module == m, "timeout module mismatch");
            table.push_str(&format!("adapted\t{idx}\t{m}\t{decl}\t{entries}\n"));
        }
    }
    ensure!(pending.is_none(), "unpaired timeout");
    Ok(table)
}

fn replay_matches(log: &str, key: &str, next: &str, replay: &str) -> bool {
    log.split_once(&format!("== {key} ==\n"))
        .and_then(|(_, rest)| rest.split_once(&format!("== {next} ==\n")))
        .is_some_and(|(body, _)| body == replay && body.contains("Verified inclusive range 1.."))
}

/// The receipt is trusted input. Hashes check correspondence, not authorship.
pub fn receipt(root: &Path, against: &Path, digest: &str) -> Result<(String, usize)> {
    let evidence = if against.join("verification.json").is_file() {
        against.to_path_buf()
    } else {
        ensure!(
            !against.join(".lake").is_symlink(),
            "linked build directory"
        );
        against.join(".lake/paper")
    };
    ensure!(!evidence.is_symlink(), "linked evidence directory");
    let bytes =
        read(&evidence, "verification.json").context("missing local verification report")?;
    let report: Value = serde_json::from_slice(&bytes)?;
    ensure!(
        report["inventory"] == digest,
        "snapshot differs from the previous run"
    );
    ensure!(
        report["status"] == "passed" && report["exit_code"] == 0,
        "no successful prior run"
    );
    let script = fs::read_to_string(root.join("scripts/verify.sh"))?;
    let expected: Vec<_> = script
        .lines()
        .filter_map(|l| l.strip_prefix("step "))
        .collect();
    ensure!(
        expected.first() == Some(&"inventory")
            && expected.last() == Some(&"final-inventory")
            && expected.contains(&"compare"),
        "unrecognized audit steps"
    );
    let checks = report["checks"].as_array().context("missing checks")?;
    let steps = String::from_utf8(read(&evidence, "steps")?)?;
    ensure!(
        checks.len() == expected.len()
            && steps.lines().eq(expected.iter().copied())
            && checks
                .iter()
                .zip(&expected)
                .all(|(v, s)| v["step"] == *s && v["status"] == "passed"),
        "incomplete or out-of-order checks"
    );
    let raw = read(&evidence, "verify.log")?;
    ensure!(
        report["log_sha256"] == hash(&raw),
        "previous verification log changed"
    );
    let log = std::str::from_utf8(&raw)?;
    let mut rest = log;
    for step in &expected {
        rest = rest
            .split_once(&format!("== {step} ==\n"))
            .with_context(|| format!("missing log marker for {step}"))?
            .1;
    }
    let cfg: Value =
        serde_json::from_slice(&fs::read(root.join("provenance/source-revision.json"))?)?;
    for key in ["interface", "edges"] {
        let value = hash(&read(&evidence, &format!("{key}.jsonl"))?);
        ensure!(
            cfg[format!("{key}_sha256")] == value && log.contains(&format!("{key} {value} ")),
            "previous {key} observation differs"
        );
    }
    for key in ["project", "adapted"] {
        if let Some(i) = expected.iter().position(|s| *s == key) {
            let replay = String::from_utf8(read(&evidence, &format!("{key}.log"))?)?;
            ensure!(
                replay_matches(log, key, expected[i + 1], &replay),
                "previous {key} replay log differs"
            );
            if key == "adapted" && expected.contains(&"timeouts") {
                ensure!(
                    timeout_table(&replay)?.as_bytes() == read(&evidence, "timeouts.tsv")?,
                    "timeout record differs"
                );
            }
        }
    }
    Ok((hash(&bytes), expected.len()))
}

pub fn lake(dir: &Path) -> Command {
    let mut cmd = Command::new("lake");
    cmd.current_dir(dir).args(["--no-cache", "--no-build"]);
    for name in [
        "LEAN_PATH",
        "LEAN_SRC_PATH",
        "LEAN_SYSROOT",
        "LAKE_PACKAGES_DIR",
        "ELAN_TOOLCHAIN",
    ] {
        cmd.env_remove(name);
    }
    cmd
}
pub fn check_build(dir: &Path, digest: &str) -> Result<()> {
    let root = dir.join(".lake");
    ensure!(
        !root.is_symlink() && root.join("build/lib/lean").is_dir(),
        "no local build, prepare a trusted candidate first"
    );
    let cfg: Value =
        serde_json::from_slice(&fs::read(dir.join("provenance/source-revision.json"))?)?;
    let manifest: Value = serde_json::from_slice(&fs::read(dir.join("lake-manifest.json"))?)?;
    for p in manifest["packages"]
        .as_array()
        .context("invalid package lock")?
    {
        if p["type"] == "git" {
            let n = p["name"].as_str().context("bad package name")?;
            safe_file(n)?;
            let package = root.join("packages").join(n);
            ensure!(
                !package.is_symlink() && package.join(".git").is_dir(),
                "missing local package {n}"
            );
        }
    }
    let mut cmd = lake(dir);
    cmd.args(["build", "--wfail"]);
    if cfg["portable"] != true {
        cmd.args(["LeanGeometry", "LeanGeometryTests"]);
    }
    ensure!(
        cmd.output()?.status.success(),
        "Lake targets unavailable or stale, full check required"
    );
    ensure!(
        lake(dir)
            .args([
                "env",
                if cfg!(windows) { "python" } else { "python3" },
                "-B",
                "scripts/check_snapshot.py",
                "packages"
            ])
            .output()?
            .status
            .success(),
        "dependency check failed"
    );
    ensure!(
        verify::inventory(dir)?.0 == digest,
        "snapshot changed during preflight"
    );
    Ok(())
}
pub fn preflight(dir: &Path, digest: &str) -> Result<()> {
    check_build(dir, digest)?;
    println!("Lake preflight only. No tests, audits, replay or new receipt.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_replay_prefix_even_if_success_marker_is_intact() {
        let body = "OK 1 Foo\nVerified inclusive range 1..1 of 1.\ntrailing audit row\n";
        let log = format!("== project ==\n{body}== adapted ==\n");
        assert!(replay_matches(&log, "project", "adapted", body));
        assert!(!replay_matches(
            &log,
            "project",
            "adapted",
            body.trim_end_matches("trailing audit row\n")
        ));
    }

    #[test]
    fn timeout_records_must_match_in_order() {
        assert!(timeout_table("TIMEOUT 1 X foo\nMATCH Y 12\n").is_err());
        assert!(timeout_table("MATCH X 12\n").is_err());
        assert!(timeout_table("TIMEOUT 1 X foo\n").is_err());
        assert!(
            timeout_table("TIMEOUT 1 X foo\nMATCH X 12\n")
                .unwrap()
                .ends_with("adapted\t1\tX\tfoo\t12\n")
        );
    }
}
