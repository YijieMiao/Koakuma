//! Finite, local source measurements. One pair of Lean imports per ordered
//! module list. Neither observations nor target answers survive this invocation.
use super::*;
use serde::de::IgnoredAny;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, BufWriter, Seek};
use std::process::Command;

pub const MAX_QUERIES: usize = 256;
type Targets = BTreeMap<String, String>;
type Answer = (String, (String, Vec<String>));

fn lake(repo: &Path) -> Command {
    let mut cmd = Command::new("lake");
    cmd.current_dir(repo).arg("--no-build");
    for key in [
        "ELAN_TOOLCHAIN",
        "LEAN_PATH",
        "LEAN_SRC_PATH",
        "LEAN_SYSROOT",
        "LAKE_PACKAGES_DIR",
    ] {
        cmd.env_remove(key);
    }
    cmd
}

// Hash exactly what the standalone Lean scripts would write, including the
// final newline. Retain at most one record, even for very large edge sets.
fn digest(mut file: impl BufRead, modules: &[String], public: bool) -> Result<String> {
    let mut remaining: BTreeSet<_> = modules.iter().map(String::as_str).collect();
    let mut count = 0usize;
    let mut hash = Sha256::new();
    let mut records = 0usize;
    let mut line = Vec::new();
    loop {
        line.clear();
        file.read_until(b'\n', &mut line)?;
        ensure!(line.last() == Some(&b'\n'), "truncated source observation");
        hash.update(&line);
        if line.starts_with(b"{") {
            break;
        }
        if public {
            let (owner, _, _, declarations): (String, IgnoredAny, IgnoredAny, Vec<IgnoredAny>) =
                serde_json::from_slice(&line)?;
            ensure!(
                remaining.remove(owner.as_str()),
                "unexpected public module {owner}"
            );
            count += declarations.len();
        } else {
            let (owner, (_, references)): (String, (String, Vec<IgnoredAny>)) =
                serde_json::from_slice(&line)?;
            ensure!(
                remaining.contains(owner.as_str()),
                "unexpected edge module {owner}"
            );
            count += references.len();
        }
        records += 1;
    }
    let summary: Value = serde_json::from_slice(&line)?;
    ensure!(
        file.fill_buf()?.is_empty()
            && summary["modules"] == modules.len()
            && if public {
                remaining.is_empty() && summary["declarations"] == count
            } else {
                records > 0 && summary["records"] == records && summary["references"] == count
            },
        "incomplete source capture"
    );
    Ok(format!("{:x}", hash.finalize()))
}

fn answers(output: &[u8], queries: &[&Targets]) -> Result<()> {
    let mut lines = std::str::from_utf8(output)?.split_terminator('\n');
    ensure!(output.ends_with(b"\n"), "truncated worker reply");
    for (i, targets) in queries.iter().enumerate() {
        let (id, rows): (usize, Vec<Answer>) =
            serde_json::from_str(lines.next().context("missing worker reply")?)?;
        ensure!(id == i && !rows.is_empty(), "wrong worker reply");
        let mut pending = (*targets).clone();
        for row in &rows {
            let (owner, (name, axioms)) = row;
            ensure!(
                pending.remove(name).as_ref() == Some(owner),
                "unexpected worker target {name} from {owner}"
            );
            ensure!(
                axioms
                    .iter()
                    .all(|a| matches!(a.as_str(), "propext" | "Classical.choice" | "Quot.sound")),
                "unexpected public axioms for {name}"
            );
            eprintln!("{}", serde_json::to_string(row)?);
        }
        ensure!(pending.is_empty(), "incomplete worker reply");
    }
    ensure!(lines.next().is_none(), "unexpected extra worker reply");
    Ok(())
}

pub fn measure(
    repo: &Path,
    modules: &[String],
    queries: &[&Targets],
    timings: bool,
) -> Result<(String, String)> {
    let start = std::time::Instant::now();
    ensure!(
        (1..=MAX_QUERIES).contains(&queries.len()),
        "invalid query count"
    );
    ensure!(
        !modules.is_empty() && modules.iter().all(|m| module(m)),
        "invalid module list"
    );
    let result = lake(repo)
        .arg("build")
        .args(modules.iter().map(|m| format!("+{m}:olean")))
        .output()?;
    ensure!(
        result.status.success(),
        "source targets are stale or unavailable, build them first: {} {}",
        String::from_utf8_lossy(&result.stderr),
        String::from_utf8_lossy(&result.stdout)
    );

    let tmp = tempfile::tempdir()?;
    let dir = tmp.path();
    let script = dir.join("Worker.lean");
    fs::write(&script, include_bytes!("../lean/Worker.lean"))?;
    fs::write(dir.join("modules.txt"), modules.join("\n") + "\n")?;
    // A seekable input avoids pipe deadlocks and bounds the process lifetime
    // to this exact request list. There is no socket or background service.
    let mut input = tempfile::tempfile()?;
    {
        let mut w = BufWriter::new(&input);
        for (i, targets) in queries.iter().enumerate() {
            let rows: Vec<_> = targets.iter().map(|(n, m)| (m, n)).collect();
            serde_json::to_writer(&mut w, &(i, rows))?;
            writeln!(w)?;
        }
        w.flush()?;
    }
    input.rewind()?;
    let out = lake(repo)
        .args(["env", "lean", "-j1", "-DwarningAsError=true", "--run"])
        .arg(script)
        .arg(dir)
        .arg(queries.len().to_string())
        .stdin(input)
        .output()?;
    ensure!(
        out.status.success(),
        "source worker failed: {} {}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    answers(&out.stdout, queries)?;
    let read = |name, public| {
        let input = BufReader::with_capacity(128 * 1024, fs::File::open(dir.join(name))?);
        digest(input, modules, public)
    };
    let hashes = (read("interface.jsonl", true)?, read("edges.jsonl", false)?);
    if timings {
        eprintln!(
            "source worker: {} queries, {} modules, {:.3}s",
            queries.len(),
            modules.len(),
            start.elapsed().as_secs_f64()
        );
    }
    Ok(hashes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_encoder_matches_worker() {
        let source = include_str!("../lean/PaperInterface.lean");
        let worker = include_str!("../lean/Worker.lean");
        assert!(worker.starts_with(source.split_once("public def main").unwrap().0));
    }

    #[test]
    fn reject_inconsistent_worker_replies() {
        let targets = BTreeMap::from([("T".to_owned(), "A".to_owned())]);
        let good = "[0,[[\"A\",[\"T\",[\"propext\"]]]]]\n";
        answers(good.as_bytes(), &[&targets]).unwrap();
        for bad in [
            good.replace('0', "1"),
            good.replace('A', "B"),
            good.replace('T', "U"),
            good.replace("propext", "sorryAx"),
            good.repeat(2),
            good.trim_end().into(),
            "[0,[]]\n".into(),
        ] {
            assert!(answers(bad.as_bytes(), &[&targets]).is_err());
        }
    }

    #[test]
    fn hash_exact_bytes_and_reject_truncation() {
        let data = b"[\"A\",[\"T\",[]]]\n{\"modules\":1,\"records\":1,\"references\":0}\n";
        let modules = ["A".to_owned()];
        assert_eq!(
            digest(&data[..], &modules, false).unwrap(),
            package::hash(data)
        );
        assert!(digest(&data[..data.len() - 1], &modules, false).is_err());
        assert!(digest(&data[..], &["B".to_owned()], false).is_err());
        assert!(digest(&data[..], &modules, true).is_err());
        assert!(digest(&data.repeat(2)[..], &modules, false).is_err());
        let public = "[\"A\",[],[],[]]\n{\"modules\":1,\"declarations\":0}\n";
        assert_eq!(
            digest(public.as_bytes(), &modules, true).unwrap(),
            package::hash(public.as_bytes())
        );
        assert!(digest(public.replace('0', "1").as_bytes(), &modules, true).is_err());
        assert!(digest(public.replace("[]", "[bad]").as_bytes(), &modules, true).is_err());
    }
}
