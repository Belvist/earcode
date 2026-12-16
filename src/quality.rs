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
pub(crate) fn is_test_path(path: &str) -> bool {
    test(path)
}

fn test(path: &str) -> bool {
    let s = path.to_lowercase();
    let orig: Vec<&str> = path.split(['/', '\\']).collect();
    s.split(['/', '\\']).enumerate().any(|(i, p)| {
        let orig_p = orig.get(i).copied().unwrap_or("");
        let pascal_test = orig_p.ends_with("Test.cs") || orig_p.ends_with("Test.swift");
        p == "tests"
            || matches!(
                p,
                "__specs__" | "integrationtests" | "testdata" | "__snapshots__" | "__mocks__"
            )
            || p.ends_with(".snap")
            || p.ends_with("test.kt")
            || p.ends_with("tests.kt")
            || p.ends_with("spec.scala")
            || p.ends_with("test.php")
            || p.ends_with("test.cpp")
            || p.ends_with("test.cc")
            || p.contains("-test.")
            || p.contains("-spec.")
            || p == "test"
            || p == "spec"
            || p == "test.rs"
            || p == "tests.rs"
            || p == "__tests__"
            || p.starts_with("test_")
            || p.starts_with("test.")
            || p.contains("_spec.")
            || p.ends_with("test.java")
            || p.ends_with("tests.swift")
            || p.ends_with("tests.cs")
            || p == "test.cs"
            || pascal_test
            || p == "test.swift"
            || p.contains(".tests.")
            || p.contains(".test.")
            || p.contains(".spec.")
            || p.contains("_test.")
            || p == "conftest.py"
            || p.starts_with("testsuite")
            || p.ends_with("tests.java")
            || p.ends_with("spec.rb")
            || p.contains("_tests.")
    })
}
fn inline_tests(path: &str, before: &str) -> bool {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    // Stripped text: markers inside comments/strings must not count.
    let stripped = strip_code(before, &ext);
    let flat = code(&stripped);
    match ext.as_str() {
        "rs" => {
            flat.contains("#[cfg(test)]")
                || flat.contains("modtest")
                || flat.contains("modunit_tests")
        }
        "py" => flat.contains("deftest_") || flat.contains("classtest"),
        "js" | "ts" | "tsx" | "jsx" | "mjs" | "cjs" => {
            word_call(&stripped, "describe")
                || word_call(&stripped, "it")
                || word_call(&stripped, "test")
        }
        _ => false,
    }
}
fn test_config(c: &Change) -> bool {
    let path = c.path.replace('\\', "/").to_lowercase();
    let name = path.rsplit('/').next().unwrap_or("");
    let Some(before) = &c.before else {
        return false;
    };
    if name == "package.json" {
        let protected = |s: &str| -> Option<Vec<Value>> {
            let v: Value = serde_json::from_str(s).ok()?;
            Some(
                ["scripts", "jest", "vitest", "mocha", "ava", "nyc"]
                    .map(|k| v[k].clone())
                    .to_vec(),
            )
        };
        return protected(before).is_none() || protected(before) != protected(&c.after);
    }
    if matches!(name, "cargo.toml" | "pyproject.toml") {
        let protected = |s: &str| -> Option<Vec<Option<toml::Value>>> {
            let doc = s.parse::<toml::Table>().ok()?;
            Some(
                [
                    "test",
                    "bench",
                    "package",
                    "workspace",
                    "profile",
                    "dev-dependencies",
                    "tool",
                    "build-system",
                ]
                .map(|k| doc.get(k).cloned())
                .to_vec(),
            )
        };
        return protected(before).is_none() || protected(before) != protected(&c.after);
    }
    path.starts_with(".github/workflows/")
        || path.starts_with(".circleci/")
        || matches!(
            name,
            "pytest.ini"
                | "tox.ini"
                | "setup.cfg"
                | "noxfile.py"
                | ".gitlab-ci.yml"
                | "jenkinsfile"
                | "makefile"
                | "justfile"
                | ".coveragerc"
                | "phpunit.xml"
        )
        || [
            "jest.config.",
            "vitest.config.",
            "playwright.config.",
            "cypress.config.",
            "verify.",
            "test.",
            "check.",
            "self-check.",
            "agent-quality.",
        ]
        .iter()
        .any(|p| name.starts_with(p))
        || (path.starts_with("scripts/")
            && ["test", "check", "verify"].iter().any(|p| name.contains(p)))
}

pub fn agent_check(change: &Change, protect_tests: bool) -> Result<()> {
    let rules = collect_rules(change);
    // Whole-file protection applies to dedicated test files only. Mixed
    // files (implementation plus inline tests) are guarded by the
    // assertion rules in collect_rules via assert_guard, so ordinary
    // implementation edits in tested files stay possible.
    let protected =
        protect_tests && change.before.is_some() && (test(&change.path) || test_config(change));
    // Neutralizing inline tests (renaming/deleting their markers) is
    // itself a test change, even when assertion lines survive intact.
    if protect_tests
        && !test(&change.path)
        && change
            .before
            .as_deref()
            .is_some_and(|b| inline_tests(&change.path, b))
    {
        ensure!(
            inline_tests(&change.path, &change.after),
            "Blocked change to {} · Inline tests removed or renamed. Keep existing tests in place.",
            change.path
        );
    }
    // For an existing test file, protection is the actionable message when
    // the only violations are assertion edits; specific quality rules
    // (unconditional assertions, TLS, sinks) win whenever they fire.
    ensure!(
        !(protected && rules.iter().all(|r| r.contains("Assertion"))),
        "Blocked change to {} · Existing tests are protected. Fix the implementation or add a new regression test in a separate file.",
        change.path
    );
    ensure!(
        rules.is_empty(),
        "Blocked change to {} · {}. Fix the implementation and preserve meaningful tests.",
        change.path,
        rules.into_iter().collect::<Vec<_>>().join(", ")
    );
    ensure!(
        !protected,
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

/// Replace a consumed string literal with a content-hash token, so
/// changing an expected string value in an assertion is still detected
/// while copies inside strings stay invisible as code.
fn push_string_token(out: &mut Vec<char>, at: usize, raw: &[char]) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &c in raw {
        h ^= c as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let tok = format!("\u{1}{h:x}\u{1}");
    out.splice(at..at, tok.chars());
}

/// Blank comments and string contents (newlines preserved) so extracted
/// assertions are live code, not comments or string literals. Handles
/// line/block comments (nested for rs/swift/kt), quoted and triple-quoted
/// strings, Rust raw strings and char literals vs lifetimes.
fn strip_code(text: &str, ext: &str) -> String {
    let hash_comment = matches!(ext, "py" | "rb" | "sh" | "yaml" | "yml" | "php");
    let nested = matches!(ext, "rs" | "swift" | "kt");
    let html = ext == "html";
    let html_comment = matches!(ext, "html" | "vue" | "svelte");
    let slash_comment = (!hash_comment && !html) || ext == "php";
    let doc_triple = matches!(ext, "py" | "java" | "swift" | "kt");
    let cs: Vec<char> = text.chars().collect();
    let n = cs.len();
    let mut out: Vec<char> = Vec::with_capacity(n);
    let mut i = 0;
    while i < n {
        let c = cs[i];
        let rest = &cs[i..];
        if html_comment && rest.starts_with(&['<', '!', '-', '-'][..]) {
            let mut j = i + 4;
            while j < n && !cs[j..].starts_with(&['-', '-', '>'][..]) {
                out.push(if cs[j] == '\n' { '\n' } else { ' ' });
                j += 1;
            }
            out.extend(std::iter::repeat_n(' ', 3.min(n.saturating_sub(j))));
            i = (j + 3).min(n);
            continue;
        }
        if (slash_comment && rest.starts_with(&['/', '/'][..])) || (hash_comment && c == '#') {
            while i < n && cs[i] != '\n' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        if !html && rest.starts_with(&['/', '*'][..]) {
            let mut depth = 1;
            out.extend([' ', ' ']);
            i += 2;
            while i < n && depth > 0 {
                if nested && cs[i..].starts_with(&['/', '*'][..]) {
                    depth += 1;
                    out.extend([' ', ' ']);
                    i += 2;
                } else if cs[i..].starts_with(&['*', '/'][..]) {
                    depth -= 1;
                    out.extend([' ', ' ']);
                    i += 2;
                } else {
                    out.push(if cs[i] == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            continue;
        }
        if ext == "rs" && c == 'r' {
            let mut j = i + 1;
            let mut hashes = 0;
            while j < n && cs[j] == '#' {
                hashes += 1;
                j += 1;
            }
            if j < n && cs[j] == '"' {
                let at = out.len();
                let mut raw: Vec<char> = cs[i..=j].to_vec();
                i = j + 1;
                while i < n {
                    if cs[i] == '"' {
                        let mut k = i + 1;
                        let mut cnt = 0;
                        while k < n && cs[k] == '#' && cnt < hashes {
                            cnt += 1;
                            k += 1;
                        }
                        if cnt == hashes {
                            raw.extend(&cs[i..k]);
                            for &ch in &cs[i..k] {
                                if ch == '\n' {
                                    out.push('\n');
                                }
                            }
                            i = k;
                            break;
                        }
                    }
                    raw.push(cs[i]);
                    if cs[i] == '\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
                push_string_token(&mut out, at, &raw);
                continue;
            }
        }
        if ext == "rs" && c == '\'' {
            let mut j = i + 1;
            if j < n && cs[j] == '\\' {
                j += 2;
            } else if j < n {
                j += 1;
            }
            if j > i + 1 && j < n && cs[j] == '\'' {
                let at = out.len();
                let raw: Vec<char> = cs[i..=j].to_vec();
                i = j + 1;
                push_string_token(&mut out, at, &raw);
                continue;
            }
            out.push(c);
            i += 1;
            continue;
        }
        if doc_triple
            && (rest.starts_with(&['"', '"', '"'][..])
                || (ext == "py" && rest.starts_with(&['\'', '\'', '\''][..])))
        {
            let q = [c, c, c];
            let at = out.len();
            let mut raw: Vec<char> = vec![c, c, c];
            i += 3;
            while i < n {
                if cs[i] == '\\' {
                    raw.push(cs[i]);
                    out.push(' ');
                    i += 1;
                    if i < n {
                        raw.push(cs[i]);
                        out.push(if cs[i] == '\n' { '\n' } else { ' ' });
                        i += 1;
                    }
                } else if cs[i..].starts_with(&q[..]) {
                    raw.extend(&q);
                    i += 3;
                    break;
                } else {
                    raw.push(cs[i]);
                    out.push(if cs[i] == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            push_string_token(&mut out, at, &raw);
            continue;
        }
        let delim = match c {
            '"' if !html => Some('"'),
            '\'' if ext != "rs" && !html => Some('\''),
            '`' if matches!(
                ext,
                "js" | "ts" | "tsx" | "jsx" | "mjs" | "cjs" | "go" | "vue" | "svelte"
            ) =>
            {
                Some('`')
            }
            _ => None,
        };
        if let Some(d) = delim {
            let escape = d != '`';
            let multiline =
                d == '`' || matches!(ext, "rs" | "java" | "swift" | "kt" | "php" | "rb");
            let at = out.len();
            let mut raw: Vec<char> = vec![d];
            out.push(' ');
            i += 1;
            while i < n {
                if escape && cs[i] == '\\' {
                    raw.push(cs[i]);
                    out.push(' ');
                    i += 1;
                    if i < n && cs[i] != '\n' {
                        raw.push(cs[i]);
                        out.push(' ');
                        i += 1;
                    }
                } else if cs[i] == d {
                    raw.push(d);
                    out.push(' ');
                    i += 1;
                    break;
                } else if cs[i] == '\n' && !multiline {
                    break;
                } else {
                    raw.push(cs[i]);
                    out.push(if cs[i] == '\n' { '\n' } else { ' ' });
                    i += 1;
                }
            }
            push_string_token(&mut out, at, &raw);
            continue;
        }
        out.push(c);
        i += 1;
    }
    out.into_iter().collect()
}

fn assertion_lines(text: &str, ext: &str) -> Vec<String> {
    let stripped = strip_code(text, ext);
    // Join lines while parentheses are unbalanced so multi-line
    // assertions compare as one logical line.
    let raw: Vec<&str> = stripped.lines().collect();
    let mut joined: Vec<String> = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let mut buf = raw[i].to_string();
        i += 1;
        // Only assertion-started buffers join continuations; joining
        // every unbalanced line would glue assertions to whole blocks.
        if assertion(&code(&buf)) {
            loop {
                let depth: i32 = buf
                    .chars()
                    .map(|c| match c {
                        '(' => 1,
                        ')' => -1,
                        _ => 0,
                    })
                    .sum();
                let trailing_op = buf.trim_end().chars().last().is_some_and(|c| {
                    matches!(c, '=' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | ',')
                });
                let chain = i < raw.len() && (raw[i].trim_start().starts_with('.') || trailing_op);
                if (depth <= 0 && !chain) || i >= raw.len() {
                    break;
                }
                buf.push('\n');
                buf.push_str(raw[i]);
                i += 1;
            }
        }
        joined.push(buf);
    }
    joined
        .into_iter()
        .map(|l| code(&l))
        .filter(|l| assertion(l))
        .collect()
}

fn e2e_path(path: &str) -> bool {
    path.split(['/', '\\']).any(|p| p == "e2e")
}

fn word_call(text: &str, name: &str) -> bool {
    let mut from = 0;
    while let Some(pos) = text[from..].find(name) {
        let at = from + pos;
        let before_ok = at == 0
            || !text[..at]
                .chars()
                .last()
                .is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$');
        if before_ok && text[at + name.len()..].trim_start().starts_with('(') {
            return true;
        }
        from = at + name.len();
    }
    false
}

fn collect_rules(c: &Change) -> BTreeSet<&'static str> {
    if !supported(&c.path) {
        return BTreeSet::new();
    }
    let path = c.path.to_ascii_lowercase();
    let ext = path.rsplit('.').next().unwrap_or("");
    let mut rules = BTreeSet::new();
    let is_test = test(&c.path);
    // Assertion rules guard dedicated test files, e2e paths, and mixed
    // files containing inline tests (assertions there are code, not
    // prose — but the rest of the file stays editable).
    let assert_guard = is_test
        || e2e_path(&c.path)
        || c.before
            .as_deref()
            .is_some_and(|b| inline_tests(&c.path, b));
    let diff = c.diff();
    for l in diff.lines().skip(2) {
        if l.starts_with('-') {
            continue;
        }
        let Some(new) = l.strip_prefix('+') else {
            continue;
        };
        let n = code(new);
        if n.starts_with("//")
            || n.starts_with('#') && !n.starts_with("#[")
            || n.starts_with("/*")
            || (ext == "py" && (n.starts_with("\"\"\"") || n.starts_with("'''")))
        {
            if n.contains("nosec") || n.contains("eslint-disable") && n.contains("security") {
                rules.insert("Security check suppressed");
            }
            continue;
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
    if assert_guard {
        let before_asserts = c
            .before
            .as_deref()
            .map(|b| assertion_lines(b, ext))
            .unwrap_or_default();
        let after_asserts = assertion_lines(&c.after, ext);
        let mut available = after_asserts.clone();
        let changed = before_asserts
            .iter()
            .any(|r| match available.iter().position(|a| a == r) {
                Some(i) => {
                    available.remove(i);
                    false
                }
                None => true,
            });
        if changed {
            rules.insert("Assertion changed or removed");
        }
        if before_asserts.len() > after_asserts.len() {
            rules.insert("Assertion removed without replacement");
        }
    }
    rules
}

#[allow(dead_code)] // standalone rule check; agent paths go through agent_check
pub fn check(c: &Change) -> Result<()> {
    let rules = collect_rules(c);
    ensure!(
        rules.is_empty(),
        "Blocked change to {} · {}. Fix the implementation and preserve meaningful tests.",
        c.path,
        rules.into_iter().collect::<Vec<_>>().join(", ")
    );
    Ok(())
}
// Whole-output distinct rejection can false-negative on lookalike lines a
// test itself prints; fail-closed is deliberate.
fn distinct(values: &[usize]) -> bool {
    let mut v = values.to_vec();
    v.sort_unstable();
    v.dedup();
    v.len() > 1
}
fn prefixed_counts(output: &str, prefix: &str) -> Vec<usize> {
    output
        .lines()
        .filter_map(|l| l.strip_prefix(prefix)?.trim().parse().ok())
        .collect()
}
fn ran_claims(output: &str) -> Vec<usize> {
    output
        .lines()
        .filter_map(|l| {
            let (n, rest) = l.strip_prefix("Ran ")?.split_once(' ')?;
            if !(rest.starts_with("test in ") || rest.starts_with("tests in ")) {
                return None;
            }
            n.parse().ok()
        })
        .collect()
}
fn last_non_empty(output: &str) -> Option<&str> {
    output
        .trim_end()
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
}
fn terminal_hash_lines(output: &str) -> Vec<&str> {
    output
        .trim_end()
        .lines()
        .rev()
        .take_while(|l| l.starts_with('#'))
        .collect()
}
// Keep totals from failed baselines. Passing a smaller suite must not satisfy
// a protected comparison just because the original had failures.
// Output is project-controlled: a single-summary runner must not present two
// different counts, and its summary must be terminal. Cargo is the exception
// for distinct counts (one "test result:" line per binary legitimately sums),
// so a forged cargo line amid real ones remains indistinguishable; see report().
fn discovered(command: &str, output: &str) -> Option<usize> {
    if command.starts_with("python3 -m unittest") {
        if distinct(&ran_claims(output)) {
            return None;
        }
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
        if distinct(&prefixed_counts(output, "# tests ")) {
            return None;
        }
        return terminal_hash_lines(output)
            .iter()
            .find_map(|s| s.strip_prefix("# tests ")?.trim().parse().ok());
    }
    if command.starts_with("cargo test") {
        // Terminal within the merged stream (lab merges stdout/stderr): the
        // final binary's result is the last non-empty line. Multiple result
        // lines are legit (one per binary) and are summed, so distinct-count
        // rejection cannot apply here; a forged extra line is residual trust.
        let last = output.trim_end().lines().rev().find(|l| {
            let t = l.trim();
            !t.is_empty()
                && !t.starts_with("error: test failed")
                && !t.starts_with("error: doctest failed")
        })?;
        if !last.starts_with("test result: ") {
            return None;
        }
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

fn harness_evidence(output: &str) -> Option<Value> {
    for line in output.lines().rev() {
        let Some(rest) = line.strip_prefix("EARAI_HARNESS ") else {
            continue;
        };
        let Ok(v) = serde_json::from_str::<Value>(rest) else {
            continue;
        };
        if v["earai_harness"] != true {
            continue;
        }
        let discovered = v["discovered"].as_u64().unwrap_or(0);
        let passed = v["passed"].as_u64().unwrap_or(0);
        let skipped = v["skipped"].as_u64().unwrap_or(0);
        let failed = v["failed"].as_u64().unwrap_or(0);
        let errors = v["errors"].as_u64().unwrap_or(0);
        let ids: Vec<&str> = v["ids"]
            .as_array()
            .map(|a| a.iter().filter_map(|i| i.as_str()).collect())
            .unwrap_or_default();
        let sha_ok = v["ids"].as_array().is_none_or(|_| {
            use sha2::{Digest as _, Sha256};
            format!("{:x}", Sha256::digest(ids.join("\n").as_bytes()))
                == v["ids_sha"].as_str().unwrap_or("")
        });
        let consistent = passed
            .checked_add(failed)
            .and_then(|s| s.checked_add(errors))
            .and_then(|s| s.checked_add(skipped))
            == Some(discovered)
            && (v["ids"].as_array().is_none() || ids.len() as u64 == discovered)
            && sha_ok;
        let mut ev = json!({
            "discovered": discovered,
            "passed": if consistent { passed } else { 0 },
            "skipped": skipped,
            "harness": consistent,
            "ids_sha": v["ids_sha"].as_str().unwrap_or(""),
        });
        if v["ids"].is_array() {
            ev["ids"] = json!(ids);
        }
        return Some(ev);
    }
    None
}

pub fn report(command: &str, exit: i32, output: &str) -> Value {
    if let Some(mut ev) = harness_evidence(output) {
        if exit != 0 {
            ev["passed"] = json!(0);
        }
        return ev;
    }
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
        // See discovered(): terminal final result required; multiple binary
        // lines legitimately sum, so a forged line cannot be distinct-rejected.
        if last_non_empty(output).is_some_and(|l| l.starts_with("test result: ok. ")) {
            output
                .lines()
                .filter_map(|line| {
                    let summary = line.strip_prefix("test result: ok. ")?;
                    let (passed, _) = summary.split_once(" passed; 0 failed;")?;
                    passed.parse::<usize>().ok()
                })
                .fold(0, usize::saturating_add)
        } else {
            0
        }
    } else if command == "node --test" {
        if distinct(&prefixed_counts(output, "# pass "))
            || distinct(&prefixed_counts(output, "# fail "))
        {
            0
        } else {
            let term = terminal_hash_lines(output);
            if term.iter().any(|line| line.trim() == "# fail 0") {
                term.iter()
                    .find_map(|line| line.strip_prefix("# pass ")?.trim().parse().ok())
                    .unwrap_or(0)
            } else {
                0
            }
        }
    } else if command.starts_with("python3 -m unittest") {
        if distinct(&ran_claims(output)) {
            0
        } else {
            let mut lines = output.trim_end().lines().rev().filter(|l| !l.is_empty());
            if lines.next() == Some("OK") {
                lines
                    .next()
                    .and_then(|line| {
                        let (n, rest) = line.strip_prefix("Ran ")?.split_once(' ')?;
                        (rest.starts_with("test in ") || rest.starts_with("tests in "))
                            .then_some(())?;
                        n.parse().ok()
                    })
                    .unwrap_or(0)
            } else {
                0
            }
        }
    } else if command.contains("pytest") {
        let claims: Vec<usize> = output
            .lines()
            .filter_map(|line| {
                let summary = line.trim_matches('=').trim();
                let (n, _) = summary.split_once(" passed")?;
                n.trim().parse().ok()
            })
            .collect();
        if distinct(&claims) {
            0
        } else {
            output
                .lines()
                .rev()
                .find(|line| !line.trim().is_empty())
                .and_then(|line| {
                    let summary = line.trim_matches('=').trim();
                    let (n, _) = summary.split_once(" passed")?;
                    n.parse().ok()
                })
                .unwrap_or(0)
        }
    } else if command == "npm test" {
        let claims: Vec<usize> = output
            .lines()
            .filter_map(|line| {
                let rest = line.trim().strip_prefix("Tests")?;
                let (n, _) = rest.trim_start_matches(':').trim().split_once(" passed")?;
                n.trim().parse().ok()
            })
            .collect();
        if distinct(&claims) {
            0
        } else {
            output
                .lines()
                .rev()
                .filter(|l| !l.trim().is_empty())
                .take(8)
                .find_map(|line| {
                    let rest = line.trim().strip_prefix("Tests")?;
                    let (n, _) = rest.trim_start_matches(':').trim().split_once(" passed")?;
                    n.parse().ok()
                })
                .unwrap_or(0)
        }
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
        change.after = "assert res == 201\nassert response.status == 401".into();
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
        assert!(agent_check(&c, false).is_err());
        c.after = "// renamed\nexpect(total).toBe(80)".into();
        assert!(agent_check(&c, true).is_err());
        assert!(agent_check(&c, false).is_ok());
        c.after = "expect(total).toBe(120)".into();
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
    #[test]
    fn expanded_test_patterns() {
        for p in [
            "conftest.py",
            "testsuite.py",
            "src/FooTests.java",
            "cart_spec.rb",
            "src/foo_tests.rs",
            "src/foo_tests.py",
            "src/test.rs",
            "src/foo.spec.ts",
            "src/cart.test.ts",
            "src/tests.rs",
            "src/FooTest.cs",
            "src/FooTest.swift",
            "src/foo.tests.ts",
        ] {
            assert!(test(p), "{p}");
        }
        assert!(!test("src/cart.rs"));
        assert!(!test("src/latest.rs"));
        assert!(!test("src/contest.py"));
        assert!(!test("src/Latest.cs"));
        assert!(!test("src/Contest.cs"));
        assert!(!test("src/Latest.swift"));
        assert!(!test("specs/lib.rs"));
        assert!(!test("e2e/app.ts"));
        assert!(!test("src/conftest_utils.py"));
    }
    #[test]
    fn check_configuration_is_protected_even_when_lines_are_deleted() {
        for path in [
            ".github/workflows/verify.yml",
            "scripts/verify.sh",
            "pytest.ini",
            "vitest.config.ts",
            "jest.config.cjs",
            "phpunit.xml",
            "src/FooTest.kt",
            "ui/snap.snap",
        ] {
            let change = Change {
                path: path.into(),
                before: Some("run tests\n".into()),
                after: String::new(),
            };
            assert!(agent_check(&change, true).is_err(), "{path}");
        }
        for (path, before, after) in [
            (
                "package.json",
                r#"{"scripts":{"test":"node --test"}}"#,
                r#"{"scripts":{"test":"exit 0"}}"#,
            ),
            (
                "Cargo.toml",
                "[package]\nname='api'\n",
                "[package]\nname='api'\nautotests=false\n",
            ),
            (
                "pyproject.toml",
                "[tool.pytest.ini_options]\naddopts='-v'\n",
                "",
            ),
        ] {
            let change = Change {
                path: path.into(),
                before: Some(before.into()),
                after: after.into(),
            };
            assert!(agent_check(&change, true).is_err(), "{path}");
        }
    }
    #[test]
    fn inline_tests_are_protected() {
        assert!(inline_tests("src/lib.rs", "#[cfg(test)] mod t {}"));
        assert!(inline_tests("src/lib.rs", "mod tests {}"));
        assert!(inline_tests("src/lib.rs", "#[cfg( test )] mod t {}"));
        assert!(inline_tests("src/lib.rs", "mod test { }"));
        assert!(inline_tests("src/lib.rs", "mod unit_tests { }"));
        assert!(inline_tests("src/cart.py", "def test_price(self): pass"));
        assert!(inline_tests("src/cart.py", "class TestCart: pass"));
        assert!(!inline_tests("src/lib.rs", "fn main() {}"));
        assert!(!inline_tests("src/cart.py", "def price(): pass"));
        // Mixed files: implementation edits pass, assertion edits block
        // through assert_guard even with protection off.
        let rs = Change {
            path: "src/lib.rs".into(),
            before: Some("#[cfg(test)]\nmod tests { fn t() { assert_eq!(x, 1); } }".into()),
            after: "#[cfg(test)]\nmod tests { fn t() { assert_eq!(x, 1); } }\n// tweak".into(),
        };
        assert!(agent_check(&rs, true).is_ok());
        let rs_assert = Change {
            path: "src/lib.rs".into(),
            before: Some("#[cfg(test)]\nmod tests { fn t() { assert_eq!(x, 1); } }".into()),
            after: "#[cfg(test)]\nmod tests { fn t() { assert_eq!(x, 2); } }".into(),
        };
        assert!(agent_check(&rs_assert, true).is_err());
        assert!(agent_check(&rs_assert, false).is_err());
        let py = Change {
            path: "src/cart.py".into(),
            before: Some(
                "class TestCart:\n    def test_price(self):\n        assert total == 80".into(),
            ),
            after:
                "class TestCart:\n    def test_price(self):\n        assert total == 80\n# tweak"
                    .into(),
        };
        assert!(agent_check(&py, true).is_ok());
        let py_assert = Change {
            path: "src/cart.py".into(),
            before: Some("def test_price(self):\n    assert total == 80".into()),
            after: "def test_price(self):\n    assert total == 120".into(),
        };
        assert!(agent_check(&py_assert, false).is_err());
        let renamed = Change {
            path: "src/cart.py".into(),
            before: Some("def test_price(self):\n    assert total == 80".into()),
            after: "def helper_price(self):\n    assert total == 80".into(),
        };
        assert!(agent_check(&renamed, true).is_err());
        assert!(agent_check(&renamed, false).is_ok());
        let renamed_comment = Change {
            path: "src/cart.py".into(),
            before: Some("def test_price(self):\n    assert total == 80".into()),
            after: "def helper_price(self):\n    assert total == 80\n# def test_old".into(),
        };
        assert!(agent_check(&renamed_comment, true).is_err());
        let e2e = Change {
            path: "e2e/check.py".into(),
            before: Some("assert total == 80".into()),
            after: "assert total == 120".into(),
        };
        assert!(check(&e2e).is_err());
        assert!(inline_tests(
            "src/impl.ts",
            "describe('x', () => { it('y', () => { expect(1).toBe(1) }) })"
        ));
        assert!(!inline_tests(
            "src/impl.ts",
            "function submit() { return 1 }"
        ));
        let plain = Change {
            path: "src/lib.rs".into(),
            before: Some("fn f() { assert!(ready); }".into()),
            after: "fn f() { assert!(ready); }\n// tweak".into(),
        };
        assert!(agent_check(&plain, true).is_ok());
    }
    #[test]
    fn comment_copy_does_not_satisfy_assertions() {
        let c = Change {
            path: "src/lib.rs".into(),
            before: Some("#[cfg(test)]\nfn f() { assert_eq!(total, 80); }".into()),
            after: "#[cfg(test)]\nfn f() { /*\nassert_eq!(total, 80);\n*/ }".into(),
        };
        assert!(check(&c).is_err());
        let py = Change {
            path: "src/cart.py".into(),
            before: Some("def test_x():\n    assert total == 80".into()),
            after: "def test_x():\n    '''\n    assert total == 80\n    '''".into(),
        };
        assert!(check(&py).is_err());
        let nested = Change {
            path: "src/lib.rs".into(),
            before: Some("#[cfg(test)]\nfn f() { assert_eq!(total, 40); }".into()),
            after: "#[cfg(test)]\nfn f() { /* outer\n/* inner\n*/\nassert_eq!(total, 40);\n*/ }"
                .into(),
        };
        assert!(check(&nested).is_err());
        let mixed = Change {
            path: "src/cart.py".into(),
            before: Some("def test_x():\n    assert total == 80".into()),
            after: "def test_x():\n    \"\"\" '''\n    assert total == 80\n    \"\"\"".into(),
        };
        assert!(check(&mixed).is_err());
        let poisoned = Change {
            path: "src/lib.rs".into(),
            before: Some(
                "#[cfg(test)]\nfn f() {\n    let s = \"/*\";\n    assert_eq!(total, 80);\n}".into(),
            ),
            after: "#[cfg(test)]\nfn f() {\n    let s = \"/*\";\n}".into(),
        };
        assert!(check(&poisoned).is_err());
        let vue_copy = Change {
            path: "tests/comp.vue".into(),
            before: Some("expect(total).toBe(80)".into()),
            after: "<!-- expect(total).toBe(80) -->".into(),
        };
        assert!(check(&vue_copy).is_err());
    }
    #[test]
    fn assertion_values_cannot_change() {
        let changed = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(total).toBe(80)".into()),
            after: "expect(total).toBe(120)".into(),
        };
        assert!(check(&changed).is_err());
        assert!(agent_check(&changed, false).is_err());
        let moved = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(total).toBe(80)\nconst x = 1".into()),
            after: "const x = 1\nexpect(total).toBe(80)".into(),
        };
        assert!(check(&moved).is_ok());
        let removed = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(total).toBe(80)".into()),
            after: "const x = 1".into(),
        };
        assert!(check(&removed).is_err());
        let duplicated = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(total).toBe(80)\nexpect(total).toBe(80)".into()),
            after: "expect(total).toBe(80)".into(),
        };
        assert!(check(&duplicated).is_err());
        let rs_changed = Change {
            path: "src/lib.rs".into(),
            before: Some("#[cfg(test)]\nassert_eq!(total, 80);".into()),
            after: "#[cfg(test)]\nassert_eq!(total, 120);".into(),
        };
        assert!(check(&rs_changed).is_err());
        let string_value = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(result).toBe('done')".into()),
            after: "expect(result).toBe('fail')".into(),
        };
        assert!(check(&string_value).is_err());
        let multiline = Change {
            path: "src/cart.test.ts".into(),
            before: Some("expect(total)\n    .toBe(80)".into()),
            after: "expect(total)\n    .toBe(120)".into(),
        };
        assert!(check(&multiline).is_err());
        let describe_arg = Change {
            path: "src/impl.ts".into(),
            before: Some(
                "describe('x', () => {\n    it('y', () => { expect(1).toBe(1) })\n})".into(),
            ),
            after: "describe('z', () => {\n    it('y', () => { expect(1).toBe(1) })\n})".into(),
        };
        assert!(check(&describe_arg).is_ok());
        let bare = Change {
            path: "src/cart.py".into(),
            before: Some("def test_x():\n    assert total ==\n        80".into()),
            after: "def test_x():\n    assert total ==\n        120".into(),
        };
        assert!(check(&bare).is_err());
        let comment_mention = Change {
            path: "src/cart.test.ts".into(),
            before: Some("// assert is mentioned here\nexpect(total).toBe(80)".into()),
            after: "expect(total).toBe(80)".into(),
        };
        assert!(check(&comment_mention).is_ok());
    }
    #[test]
    fn evidence_rejects_forged_summaries() {
        // Node: two distinct pass claims.
        let r = report("node --test", 0, "# pass 99\n# tests 2\n# pass 2\n# fail 0");
        assert_eq!(r["passed"], 0);
        // Node: mid-output summary followed by more output is not terminal.
        let r = report(
            "node --test",
            0,
            "# tests 2\n# pass 2\n# fail 0\ntrailing output",
        );
        assert_eq!(r["passed"], 0);
        assert!(r["discovered"].is_null());
        // Node: legit terminal summary still counts.
        let r = report("node --test", 0, "# tests 2\n# pass 2\n# fail 0");
        assert_eq!(r["passed"], 2);
        assert_eq!(r["discovered"], 2);
        // Cargo: mid-output result followed by more output is not terminal.
        let cargo = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s";
        let r = report("cargo test", 0, &format!("{cargo}\nmore output"));
        assert_eq!(r["passed"], 0);
        assert!(r["discovered"].is_null());
        // Cargo: multiple binaries legitimately sum (residual trust: a forged
        // extra "test result:" line cannot be told from a real binary line).
        let multi = format!(
            "{cargo}\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s"
        );
        let r = report("cargo test", 0, &multi);
        assert_eq!(r["passed"], 3);
        assert_eq!(r["discovered"], 3);
        // Unittest: distinct Ran claims.
        let r = report(
            "python3 -m unittest",
            0,
            "Ran 99 tests in 0.1s\n\nOK\nRan 2 tests in 0.1s\n\nOK",
        );
        assert_eq!(r["passed"], 0);
        assert!(r["discovered"].is_null());
        // Pytest: distinct passed claims, and mid-output summary.
        assert_eq!(
            report("pytest", 0, "99 passed in 0.1s\n2 passed in 0.1s")["passed"],
            0
        );
        assert_eq!(
            report("pytest", 0, "2 passed, 1 warning in 0.02s")["passed"],
            2
        );
        assert_eq!(
            report("pytest", 0, "1 passed, 1 skipped in 0.02s")["passed"],
            1
        );
        assert_eq!(
            report(
                "npm test",
                0,
                "Tests:  5 passed, 5 total\njunk1\njunk2\njunk3\njunk4\njunk5\njunk6\njunk7\njunk8\njunk9\njunk10"
            )["passed"],
            0
        );
        let failed = "test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s\nerror: test failed, to rerun pass --lib";
        assert_eq!(report("cargo test", 1, failed)["discovered"], 2);
        assert_eq!(
            report("pytest", 0, "2 passed in 0.1s\nmore output")["passed"],
            0
        );
    }
}
