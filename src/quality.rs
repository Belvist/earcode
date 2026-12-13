//! Conservative checks on changed lines. These are not a sandbox or a proof of safety.
use crate::workspace::Change;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn code(line: &str) -> String {
    line.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect()
}
fn assertion(s: &str) -> bool {
    [
        "assert", "expect(", "require.", "should(", "t.fail(", "t.error(", "panic!(",
    ]
    .iter()
    .any(|x| s.contains(x))
}
fn test(path: &str) -> bool {
    let s = path.to_lowercase();
    s.split(['/', '\\']).any(|p| {
        p == "tests"
            || p == "test"
            || p == "spec"
            || p == "__tests__"
            || p.starts_with("test_")
            || p.starts_with("test.")
            || p.contains("_spec.")
            || p.ends_with("test.java")
            || p.ends_with("tests.swift")
            || p.ends_with("tests.cs")
            || p.contains(".test.")
            || p.contains(".spec.")
            || p.contains("_test.")
    })
}
pub fn agent_check(change: &Change, protect_tests: bool) -> Result<()> {
    check(change)?;
    ensure!(
        !(protect_tests && test(&change.path) && change.before.is_some()),
        "Blocked change to {} · Existing tests are protected. Fix the implementation or add a new regression test in a separate file.",
        change.path
    );
    Ok(())
}
fn supported(path: &str) -> bool {
    let name = path.to_ascii_lowercase();
    matches!(
        name.rsplit('.').next().unwrap_or(""),
        "js" | "ts"
            | "tsx"
            | "jsx"
            | "mjs"
            | "cjs"
            | "vue"
            | "svelte"
            | "py"
            | "rs"
            | "go"
            | "java"
            | "php"
            | "kt"
            | "rb"
            | "swift"
            | "sh"
            | "cs"
            | "html"
            | "c"
            | "cpp"
            | "h"
            | "yaml"
            | "yml"
    )
}

/// A build system can supply the original and proposed content on stdin.
/// This mode never runs a model, starts a server, or touches the target path.
pub fn check_input() -> Result<()> {
    use std::io::Read;
    let mut input = Vec::new();
    std::io::stdin().take(4_194_305).read_to_end(&mut input)?;
    ensure!(input.len() <= 4_194_304, "Change envelope exceeds 4 MiB");
    let change: Change = serde_json::from_slice(&input)?;
    ensure!(supported(&change.path), "Unsupported source type");
    ensure!(
        change.after.len() <= 524288 && change.before.as_ref().is_none_or(|s| s.len() <= 524288),
        "Source exceeds 512 KiB"
    );
    agent_check(&change, true)?;
    println!(
        "{}",
        json!({"checked":true,"path":change.path,"result":"no matching rule"})
    );
    Ok(())
}
pub fn check(c: &Change) -> Result<()> {
    if !supported(&c.path) {
        return Ok(());
    }
    let path = c.path.to_ascii_lowercase();
    let ext = path.rsplit('.').next().unwrap_or("");
    let mut rules = BTreeSet::new();
    let mut removed = 0;
    let mut added = 0;
    let is_test = test(&c.path);
    let diff = c.diff();
    for l in diff.lines().skip(2) {
        if let Some(old) = l.strip_prefix('-') {
            if assertion(&code(old)) {
                removed += 1;
            }
            continue;
        }
        let Some(new) = l.strip_prefix('+') else {
            continue;
        };
        let n = code(new);
        if n.starts_with("//") || n.starts_with('#') && !n.starts_with("#[") || n.starts_with("/*")
        {
            if n.contains("nosec") || n.contains("eslint-disable") && n.contains("security") {
                rules.insert("Security check suppressed");
            }
            continue;
        }
        if assertion(&n) {
            added += 1;
        }
        let has = |patterns: &[&str]| patterns.iter().any(|x| n.contains(x));
        if has(&[
            "rejectunauthorized:false",
            "verify=false",
            "danger_accept_invalid_certs(true)",
            "node_tls_reject_unauthorized=0",
            "insecureskipverify:true",
            "disable_web_security",
            "--disable-web-security",
        ]) {
            rules.insert("TLS validation disabled");
        }
        if has(&[
            "eval(req.",
            "eval(request.",
            "document.write(location.",
            "innerhtml=location.",
            "innerhtml=req.",
            "dangerouslysetinnerhtml={{__html:location.",
            "exec(req.",
            "execute(f\"select",
            "execute(f'select",
        ]) {
            rules.insert("Untrusted input passed to an unsafe sink");
        }
        if has(&[
            "-----beginprivatekey-----",
            "-----beginrsaprivatekey-----",
            "\"sk-proj-",
            "'sk-proj-",
            "\"ghp_",
            "'ghp_",
        ]) {
            rules.insert("Possible embedded credential");
        }
        if has(&[
            "todo!(",
            "unimplemented!(",
            "raisenotimplementederror",
            "thrownewerror('notimplemented",
            "thrownewerror(\"notimplemented",
        ]) {
            rules.insert("Placeholder implementation");
        }
        if has(&[
            "assert(true)",
            "assert!(true)",
            "asserttrue(true)",
            "expect(true).tobetruthy(",
            "expect(true).tobe(true)",
            "assert1==1",
            "expect(1).tobe(1)",
            "test.skip(",
            "test.only(",
            "it.only(",
            "describe.only(",
            "@pytest.mark.xfail",
            "pytest.skip(",
            "t.skip(",
            "assert.equal(true,true)",
            "assert.strictequal(true,true)",
            "it.skip(",
            "describe.skip(",
            "@pytest.mark.skip",
            "@unittest.skip",
            "#[ignore]",
            "--passwithnotests",
        ]) || matches!(
            n.as_str(),
            "asserttrue" | "asserttrue;" | "asserttrue," | "assert(true);" | "asserttrue==true"
        ) || (ext == "py" && (n.starts_with("asserttrue,") || n.starts_with("asserttrue#")))
        {
            rules.insert("Skipped or unconditional test");
        }
    }
    if (is_test || ext == "rs") && removed > added {
        rules.insert("Assertion removed without replacement");
    }
    ensure!(
        rules.is_empty(),
        "Blocked change to {} · {}. Fix the implementation and preserve meaningful tests.",
        c.path,
        rules.into_iter().collect::<Vec<_>>().join(", ")
    );
    Ok(())
}
// Keep totals from failed baselines. Passing a smaller suite must not satisfy
// a protected comparison just because the original had failures.
fn discovered(command: &str, output: &str) -> Option<usize> {
    if command.starts_with("python3 -m unittest") {
        let mut lines = output.trim_end().lines().rev().filter(|l| !l.is_empty());
        let status = lines.next()?;
        if status != "OK" && !status.starts_with("FAILED (") && !status.starts_with("OK (") {
            return None;
        }
        let (number, rest) = lines.next()?.strip_prefix("Ran ")?.split_once(' ')?;
        let time = rest
            .strip_prefix("test in ")
            .or_else(|| rest.strip_prefix("tests in "))?;
        let seconds = time.strip_suffix('s')?.parse::<f64>().ok()?;
        if !seconds.is_finite() || seconds < 0.0 {
            return None;
        }
        return number.parse().ok();
    }
    if command == "node --test" {
        return output
            .lines()
            .rev()
            .find_map(|s| s.strip_prefix("# tests ")?.parse().ok());
    }
    if command.starts_with("cargo test") {
        let mut total = None;
        for l in output
            .lines()
            .filter_map(|s| s.strip_prefix("test result: "))
        {
            let (_, rest) = l.split_once(". ")?;
            let mut fields = rest.split("; ");
            let mut n = 0usize;
            for suffix in [
                " passed",
                " failed",
                " ignored",
                " measured",
                " filtered out",
            ] {
                n = n.checked_add(fields.next()?.strip_suffix(suffix)?.parse().ok()?)?;
            }
            total = Some(n.checked_add(total.unwrap_or(0))?);
        }
        return total;
    }
    None
}

pub fn report(command: &str, exit: i32, output: &str) -> Value {
    let suite = matches!(
        command.trim(),
        "cargo test"
            | "cargo test --locked"
            | "cargo test --offline"
            | "node --test"
            | "cargo test --workspace"
            | "pytest"
            | "pytest -q"
            | "python3 -m pytest"
            | "python3 -m pytest -q"
            | "go test ./..."
            | "npm test"
            | "python3 -m unittest"
            | "python3 -m unittest discover"
    );
    let command = command.trim();
    // Only accept recognizable summaries for the runner that was requested.
    // Output is still controlled by the project. It is never a trusted attestation.
    let count: usize = if !suite || exit != 0 {
        0
    } else if command.starts_with("cargo test") {
        output
            .lines()
            .filter_map(|line| {
                let summary = line.strip_prefix("test result: ok. ")?;
                let (passed, _) = summary.split_once(" passed; 0 failed;")?;
                passed.parse::<usize>().ok()
            })
            .fold(0, usize::saturating_add)
    } else if command == "node --test" {
        if output.lines().any(|line| line == "# fail 0") {
            output
                .lines()
                .rev()
                .find_map(|line| line.strip_prefix("# pass ")?.parse().ok())
                .unwrap_or(0)
        } else {
            0
        }
    } else if command.starts_with("python3 -m unittest") {
        let mut lines = output.trim_end().lines().rev().filter(|l| !l.is_empty());
        if lines.next() == Some("OK") {
            lines
                .next()
                .and_then(|line| {
                    let (n, rest) = line.strip_prefix("Ran ")?.split_once(' ')?;
                    (rest.starts_with("test in ") || rest.starts_with("tests in ")).then_some(())?;
                    n.parse().ok()
                })
                .unwrap_or(0)
        } else {
            0
        }
    } else if command.contains("pytest") {
        output
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .and_then(|line| {
                let summary = line.trim_matches('=').trim();
                let (n, _) = summary.split_once(" passed in ")?;
                n.parse().ok()
            })
            .unwrap_or(0)
    } else if command == "npm test" {
        output
            .lines()
            .rev()
            .find_map(|line| {
                let rest = line.trim().strip_prefix("Tests")?;
                let (n, _) = rest.trim_start_matches(':').trim().split_once(" passed")?;
                n.parse().ok()
            })
            .unwrap_or(0)
    } else {
        0
    };
    json!({"exit":exit,"suite":suite,"discovered":discovered(command,output),"passed":if suite&&exit==0{count}else{0}})
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changed_lines() {
        let mut change = Change {
            path: "test_api.py".into(),
            before: Some("assert res == 201".into()),
            after: "assert True".into(),
        };
        assert!(check(&change).is_err());
        change.after = "pass".into();
        assert!(check(&change).is_err());
        change.after = "assert response.status == 401".into();
        assert!(check(&change).is_ok());
        change.after = "r = get(url, verify=False)\nassert r.ok".into();
        assert!(check(&change).is_err());
    }
    #[test]
    fn test_files_are_protected() {
        let mut c = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(total).toBe(80)".into()),
            after: "expect(total).toBe(120)".into(),
        };
        assert!(agent_check(&c, true).is_err());
        assert!(agent_check(&c, false).is_ok());
        c.after = "test.only('price', check)".into();
        assert!(agent_check(&c, false).is_err());
        c.before = None;
        c.after = "expect(total).toBe(80)".into();
        assert!(agent_check(&c, true).is_ok());
    }
    #[test]
    fn evidence() {
        assert_eq!(report("cargo test", 1, "2 passed")["passed"], 0);
        assert_eq!(report("echo ok", 0, "2 passed")["passed"], 0);
        assert_eq!(
            report(
                "cargo test",
                0,
                "test result: ok. 3 passed; 0 failed; 0 ignored;"
            )["passed"],
            3
        );
        assert_eq!(report("pytest", 0, "no tests ran")["passed"], 0);
        assert_eq!(report("pytest", 0, "printed 19 passed")["passed"], 0);
        assert_eq!(report("pytest -q", 0, "2 passed in 0.02s")["passed"], 2);
        assert_eq!(
            report(
                "npm test",
                0,
                "Test Suites: 2 passed\nTests:  5 passed, 5 total"
            )["passed"],
            5
        );
        assert_eq!(
            report(
                "python3 -m unittest",
                0,
                "Ran 2 tests in 0.1s\n\nOK (skipped=2)"
            )["passed"],
            0
        );
        assert_eq!(
            report("python3 -m unittest", 0, "Ran 1 test in 0.1s\n\nOK")["passed"],
            1
        );
    }
}
