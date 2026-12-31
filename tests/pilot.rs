use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;
fn cli(args: &[&str], path: &Path, success: bool) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_koakuma"))
        .args(args)
        .current_dir(path)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(success, output.status.success(), "{args:?}: {err}");
    if success {
        String::from_utf8(output.stdout).unwrap()
    } else {
        err.into_owned()
    }
}
fn put(root: &Path, name: &str, data: &str) {
    let p = root.join(name);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}
fn git(d: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(d)
        .args(args)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}
fn fixture(header: &str) -> (TempDir, PathBuf, String) {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().join("source");
    put(&r, "lean-toolchain", "leanprover/lean4:v4.36.0\n");
    put(&r, "LICENSE", "Sample license");
    put(&r, "graph.tsv", "evidence");
    put(&r, "LeanGeometry/A.lean", header);
    put(&r, "LeanGeometry/B.lean", "module\npublic import Init\n");
    put(&r, "LeanGeometry/Unused.lean", "module\nimport Init\n");
    put(
        &r,
        "test/LeanGeometryTests.lean",
        "module\nimport LeanGeometryTests.C\n",
    );
    put(
        &r,
        "test/LeanGeometryTests/C.lean",
        "module\nimport LeanGeometry.A\n",
    );
    put(&r, "test/independent/T.lean", "import LeanGeometry\n");
    put(
        &r,
        "lakefile.toml",
        r#"name = "LeanGeometry"
testDriver = "LeanGeometryTests"
[[require]]
name = "mathlib"
git = "https://github.com/leanprover-community/mathlib4.git"
rev = "fc4f59e577feb1a4956671bc04ac18aaaf8cd842"
[[lean_lib]]
name = "LeanGeometry"
[[lean_lib]]
name = "LeanGeometryTests"
srcDir = "test"
"#,
    );
    put(
        &r,
        "lake-manifest.json",
        r#"{"packages":[{"type":"git","name":"mathlib","url":"https://github.com/leanprover-community/mathlib4.git","rev":"fc4f59e577feb1a4956671bc04ac18aaaf8cd842"}]}"#,
    );
    git(&r, &["init", "-q"]);
    git(&r, &["add", "."]);
    git(
        &r,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=example@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "fixture",
        ],
    );
    let rev = git(&r, &["rev-parse", "HEAD"]);
    let cfg = format!(
        r#"name="Tiny"
paper="Test fixture"
status="partial"
url="https://example.org/test"
revision="{rev}"
entry="LeanGeometry.A"
roots=["LeanGeometry.A"]
tests=["LeanGeometryTests.C"]
clients=["test/independent/T.lean"]
files=["graph.tsv"]
"#
    );
    put(d.path(), "spec.toml", &cfg);
    (d, r, cfg)
}
const EXPORT: &[&str] = &["export", "spec.toml", "--repo", "source", "--output", "out"];
#[test]
fn cli_help_and_no_clobber() {
    let d = tempfile::tempdir().unwrap();
    let args = ["init", "--paper", "Example"];
    cli(&args, d.path(), true);
    cli(&args, d.path(), false);
    assert!(cli(&["--help"], d.path(), true).contains("freeze"));
}
#[test]
fn pin_and_path_guards() {
    let (d, _, cfg) = fixture("module");
    for (old, new) in [
        ("roots=[\"LeanGeometry.A\"]", "roots=[]"),
        ("graph.tsv", "../private"),
        ("graph.tsv", "/tmp/file"),
        ("graph.tsv", ".git/HEAD"),
        ("graph.tsv", "x\\\\y"),
    ] {
        put(d.path(), "spec.toml", &cfg.replace(old, new));
        cli(EXPORT, d.path(), false);
    }
    let rev = git(&d.path().join("source"), &["rev-parse", "HEAD"]);
    put(d.path(), "spec.toml", &cfg.replace(&rev, "main"));
    assert!(cli(EXPORT, d.path(), false).contains("SHA"));
}
#[test]
fn native_header_errors() {
    let (d, _, _) = fixture("module\npublic import /- unclosed");
    assert!(cli(EXPORT, d.path(), false).contains("bad header"));
}
#[test]
fn registry_and_missing_asset() {
    let (d, _, cfg) = fixture("module\npublic import Init\n");
    put(
        d.path(),
        "spec.toml",
        &cfg.replace("LeanGeometryTests.C", "LeanGeometryTests.Missing"),
    );
    assert!(cli(EXPORT, d.path(), false).contains("missing test registration"));
    put(
        d.path(),
        "spec.toml",
        &cfg.replace("graph.tsv", "untracked.tsv"),
    );
    assert!(cli(EXPORT, d.path(), false).contains("untracked.tsv"));
}
#[test]
fn pinned_deterministic_and_detect_tampering() {
    let body = "module\n/- import LeanGeometry.Unused -/\npublic import LeanGeometry.B\nmeta import Lean\n";
    let (d, r, _) = fixture(body);
    let p = d.path();
    put(&r, "LeanGeometry/A.lean", "import LeanGeometry.Dirty\n");
    cli(EXPORT, p, true);
    let out = p.join("out");
    assert_eq!(
        fs::read_to_string(out.join("LeanGeometry/A.lean")).unwrap(),
        body
    );
    assert!(!out.join("LeanGeometry/Unused.lean").exists());
    let g = fs::read_to_string(out.join("provenance/dependency-graph.json")).unwrap();
    assert!(g.contains("\"isMeta\": true") && g.contains("LeanGeometry.B"));
    cli(&["verify", "out"], p, true);
    cli(EXPORT, p, false);
    let mut args = EXPORT.to_vec();
    *args.last_mut().unwrap() = "source/nested";
    assert!(cli(&args, p, false).contains("overlap"));
    *args.last_mut().unwrap() = "second";
    cli(&args, p, true);
    let sums = "provenance/checksums.sha256";
    assert_eq!(
        fs::read(out.join(sums)).unwrap(),
        fs::read(p.join("second").join(sums)).unwrap()
    );
    cli(&["freeze", "out"], p, false);
    for file in [
        "graph.tsv",
        "LeanGeometry/B.lean",
        "lake-manifest.json",
        "test/LeanGeometryTests.lean",
    ] {
        let original = fs::read(out.join(file)).unwrap();
        fs::remove_file(out.join(file)).unwrap();
        assert!(cli(&["verify", "out"], p, false).contains(file));
        put(&out, file, "changed");
        assert!(cli(&["verify", "out"], p, false).contains(file));
        fs::write(out.join(file), original).unwrap();
    }
    put(&out, "Unexpected.lean", "import Lean");
    assert!(cli(&["verify", "out"], p, false).contains("Unexpected.lean"));
}

#[test]
fn reject_unsafe_manifests_and_empty_snapshots() {
    let d = tempfile::tempdir().unwrap();
    put(d.path(), "out/provenance/checksums.sha256", "");
    assert!(cli(&["verify", "out"], d.path(), false).contains("missing input"));

    let (dir, repo, cfg) = fixture("module\npublic import Init\n");
    let old = git(&repo, &["rev-parse", "HEAD"]);
    let path = repo.join("lake-manifest.json");
    let manifest = fs::read_to_string(&path).unwrap();
    for (from, to, message) in [
        ("fc4f59e5", "aaaaaaaa", "pin mismatch"),
        ("https://github.com", "file:///tmp", "unlocked dependency"),
        (
            "fc4f59e577feb1a4956671bc04ac18aaaf8cd842",
            "main",
            "unlocked dependency",
        ),
    ] {
        fs::write(&path, manifest.replace(from, to)).unwrap();
        git(&repo, &["add", "lake-manifest.json"]);
        git(
            &repo,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=example@example.org",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
                "commit",
                "-qm",
                "bad manifest",
            ],
        );
        let pin = git(&repo, &["rev-parse", "HEAD"]);
        put(dir.path(), "spec.toml", &cfg.replace(&old, &pin));
        assert!(cli(EXPORT, dir.path(), false).contains(message));
        assert!(!dir.path().join("out").exists());
    }
}

#[test]
fn import_all_and_comments() {
    let (dir, _, _) =
        fixture("module\n/- import X /- import Y -/ -/\nimport all LeanGeometry.B\n-- import Z\n");
    cli(EXPORT, dir.path(), true);
    let graph: serde_json::Value = serde_json::from_slice(
        &fs::read(dir.path().join("out/provenance/dependency-graph.json")).unwrap(),
    )
    .unwrap();
    let edges = graph["imports"]["LeanGeometry.A"].as_array().unwrap();
    assert!(
        edges
            .iter()
            .any(|e| e["module"] == "LeanGeometry.B" && e["importAll"] == true),
        "{edges:?}"
    );
}

#[cfg(unix)]
#[test]
fn reject_linked_source() {
    let (dir, repo, cfg) = fixture("module\npublic import Init\n");
    let original = git(&repo, &["rev-parse", "HEAD"]);
    std::os::unix::fs::symlink("A.lean", repo.join("LeanGeometry/Link.lean")).unwrap();
    git(&repo, &["add", "LeanGeometry/Link.lean"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=example@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "link",
        ],
    );
    let pin = git(&repo, &["rev-parse", "HEAD"]);
    put(dir.path(), "spec.toml", &cfg.replace(&original, &pin));
    assert!(cli(EXPORT, dir.path(), false).contains("symlink"));
}

#[test]
fn legacy_command_and_one_pass_reports_match() {
    let (d, _, _) = fixture("module\n/- 一次解析 λ α ∇ -/\npublic import LeanGeometry.B\n");
    let root = d.path();
    let mut args = EXPORT.to_vec();
    args.extend(["--reports", "audit", "--timings"]);
    cli(&args, root, true);
    for (subcommand, name) in [("analyze", "graph.json"), ("plan", "plan.json")] {
        let data = cli(&[subcommand, "spec.toml", "--repo", "source"], root, true);
        assert_eq!(
            fs::read_to_string(root.join("audit").join(name)).unwrap(),
            data
        );
    }
    assert_eq!(
        fs::read(root.join("audit/graph.json")).unwrap(),
        fs::read(root.join("out/provenance/dependency-graph.json")).unwrap()
    );
    let compat = Command::new(env!("CARGO_BIN_EXE_lean-paper-export"))
        .args(["verify", "out"])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(compat.status.success());
    assert_eq!(
        compat.stdout,
        cli(&["verify", "out"], root, true).as_bytes()
    );
    cli(&["verify", "out", "--jobs", "2"], root, false);
    cli(&["verify", "out", "--run", "--jobs", "3"], root, false);
    assert!(
        cli(&["verify", "out", "--run", "--jobs", "2"], root, false).contains("no parallel Qin")
    );
    assert!(!root.join("out/.lake/paper/verification.json").exists());
}

#[test]
fn reject_internal_overlapping_or_existing_report_destinations() {
    let (d, _, _) = fixture("module\n");
    let p = d.path();
    put(p, "prior/plan.json", "untouched");
    for bad in ["source/reports", "out", "prior"] {
        let mut args = EXPORT.to_vec();
        args.extend(["--reports", bad]);
        cli(&args, p, false);
        assert!(!p.join("out").exists());
        assert!(!p.join("source/reports").exists());
        assert_eq!(
            fs::read_to_string(p.join("prior/plan.json")).unwrap(),
            "untouched"
        );
    }
}

#[test]
fn blob_cache_tracks_changes_new_reachability_and_damage() {
    let (dir, repo, spec) = fixture("module\npublic import LeanGeometry.B\n");
    let p = dir.path();
    let base = ["analyze", "spec.toml", "--repo", "source"];
    let cached = [base.as_slice(), &["--cache-dir", "db"]].concat();
    let first = cli(&cached, p, true);
    assert_eq!(first, cli(&cached, p, true));
    assert_eq!(first, cli(&base, p, true));
    let file = fs::read_dir(p.join("db"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    fs::write(&file, b"corrupt").unwrap();
    assert_eq!(first, cli(&cached, p, true));
    assert!(fs::metadata(&file).unwrap().len() > 100);
    let old = git(&repo, &["rev-parse", "HEAD"]);
    put(
        &repo,
        "LeanGeometry/A.lean",
        "module\npublic import LeanGeometry.Unused\n",
    );
    git(&repo, &["add", "."]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=example@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "change import",
        ],
    );
    put(
        p,
        "spec.toml",
        &spec.replace(&old, &git(&repo, &["rev-parse", "HEAD"])),
    );
    let new = cli(&cached, p, true);
    assert!(new.contains("LeanGeometry.Unused") && !new.contains("LeanGeometry.B"));
    assert_eq!(new, cli(&base, p, true));
    let oid = git(&repo, &["rev-parse", "HEAD:LeanGeometry/Unused.lean"]);
    let data = fs::read_to_string(file).unwrap();
    let db: serde_json::Value = serde_json::from_str(data.split_once('\n').unwrap().1).unwrap();
    assert_eq!(db["rows"][oid]["checked"], true);
    assert!(
        cli(
            &[base.as_slice(), &["--cache-dir", "source/cache"]].concat(),
            p,
            false
        )
        .contains("overlap")
    );
    assert!(!repo.join("cache").exists());
}

fn commit_fixture(repo: &Path, paths: &[&str]) -> String {
    git(repo, &[&["add", "--"][..], paths].concat());
    git(
        repo,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=example@example.org",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "core.hooksPath=/dev/null",
            "commit",
            "-qm",
            "test locks",
        ],
    );
    git(repo, &["rev-parse", "HEAD"])
}

#[test]
fn mathlib_only_uses_pinned_git_objects_and_rejects_transitive_drift() {
    let (d, r, spec) = fixture("module\npublic import Mathlib.Sample\n");
    let initial = git(&r, &["rev-parse", "HEAD"]);
    let provider = r.join(".lake/packages/mathlib");
    let parent = serde_json::json!({"name":"batteries","type":"git","url":"https://example.org/batteries","rev":"b".repeat(40)});
    put(
        &provider,
        "lake-manifest.json",
        &serde_json::json!({"packages":[parent]}).to_string(),
    );
    git(&provider, &["init", "-q"]);
    let pin = commit_fixture(&provider, &["lake-manifest.json"]);
    put(
        &provider,
        "lake-manifest.json",
        "untracked working tree edits must not be used",
    );
    let lake = fs::read_to_string(r.join("lakefile.toml")).unwrap();
    put(
        &r,
        "lakefile.toml",
        &lake.replace("fc4f59e577feb1a4956671bc04ac18aaaf8cd842", &pin),
    );
    let mut lock = serde_json::json!({"packages":[{"type":"git","name":"mathlib",
        "url":"https://github.com/leanprover-community/mathlib4.git","rev":pin},parent,
        {"type":"git","name":"unused","url":"https://example.org/not-used","rev":"c".repeat(40)}]});
    put(&r, "lake-manifest.json", &lock.to_string());
    let rev = commit_fixture(&r, &["lakefile.toml", "lake-manifest.json"]);
    put(d.path(), "spec.toml", &spec.replace(&initial, &rev));
    let args = [
        "plan",
        "spec.toml",
        "--repo",
        "source",
        "--mathlib-only",
        "--cache-dir",
        "db",
    ];
    let plan: serde_json::Value = serde_json::from_str(&cli(&args, d.path(), true)).unwrap();
    assert_eq!(plan["providers"].as_array().unwrap().len(), 2);
    assert_eq!(plan["providers"][1]["inherited"], true);
    lock["packages"][1]["rev"] = serde_json::json!("e".repeat(40));
    put(&r, "lake-manifest.json", &lock.to_string());
    let rev = commit_fixture(&r, &["lake-manifest.json"]);
    put(d.path(), "spec.toml", &spec.replace(&initial, &rev));
    assert!(cli(&args, d.path(), false).contains("differs from Mathlib lock"));
}
