//! Host verifier for a deliberately small independent oracle. Parse pre-existing
//! integer examples without importing project code. Only the candidate module,
//! an input vector and the fixed driver enter a second offline container.
//! Expected results stay in Rust. Project test logs can never certify a run.
use super::*;
use serde::Serialize;

#[derive(Serialize, Debug, PartialEq)]
pub(super) enum Status {
    Verified,
    PassedUntrusted,
    Failed,
    Incomplete,
    Unsupported,
}

#[derive(Debug)]
pub(super) struct Probe {
    archive: Vec<u8>,
    expected: Vec<i64>,
    identity: String,
    pub(super) discovery: Option<Value>,
}
fn identifier(s: &str) -> bool {
    s.len() <= 128
        && s.starts_with(|c: char| c.is_ascii_alphabetic())
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn plan(snap: &Snapshot, change: &Change) -> Option<Probe> {
    let module = change.path.strip_suffix(".py")?;
    if !identifier(module) || module.starts_with("test") {
        return None;
    }
    let mut inputs = vec![];
    let mut expected = vec![];
    let mut methods = 0;
    let mut test_ids = Vec::new();
    let mut imports = Vec::new();
    for (path, bytes, _) in &snap.files {
        if !path.rsplit('/').next()?.starts_with("test") || !path.ends_with(".py") {
            continue;
        }
        let source = std::str::from_utf8(bytes).ok()?;
        let mut funcs = vec![];
        let mut class = None;
        let file = path.strip_suffix(".py")?;
        let prefix = format!("from {module} import ");
        for raw in source.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') || line == "import unittest" {
                continue;
            }
            if let Some(name) = line.strip_prefix(&prefix) {
                if !identifier(name) {
                    return None;
                }
                if funcs.is_empty() && identifier(file) {
                    imports.push(format!("unittest.loader._FailedTest.{file}"));
                }
                funcs.push(name);
                continue;
            }
            if let Some(name) = line
                .strip_prefix("class ")
                .and_then(|s| s.strip_suffix("(unittest.TestCase):"))
            {
                class = identifier(name).then_some(name);
                continue;
            }
            let expr = if line.starts_with("def test") {
                let (name, tail) = line.split_once("(self):")?;
                if !identifier(name.strip_prefix("def ")?) {
                    return None;
                }
                if let Some(class) = class
                    && identifier(file)
                    && !funcs.is_empty()
                {
                    test_ids.push(format!("{file}.{class}.{}", name.strip_prefix("def ")?));
                }
                methods += 1;
                if tail.trim().is_empty() {
                    continue;
                }
                tail.trim()
            } else {
                line
            };
            let assertion = expr.strip_prefix("self.assertEqual(")?.strip_suffix(')')?;
            let (function, rest) = assertion.split_once('(')?;
            if !funcs.contains(&function) {
                return None;
            }
            let (args, want) = rest.split_once(')')?;
            let args = args
                .split(',')
                .map(|s| s.trim().parse::<i64>().ok())
                .collect::<Option<Vec<_>>>()?;
            if args.len() > 12 || inputs.len() >= 128 {
                return None;
            }
            expected.push(want.trim().strip_prefix(',')?.trim().parse::<i64>().ok()?);
            inputs.push(json!([function, args]));
        }
    }
    if inputs.is_empty() || inputs.len() != methods {
        return None;
    }
    let driver = format!(
        r#"import json,os,runpy
_dumps=json.dumps
module=runpy.run_path("candidate.py")
calls={}
observed=[module[name](*args) for name,args in calls]
os.write(1,(_dumps(observed,allow_nan=False)+"\n").encode())
os._exit(0)
"#,
        json!(inputs)
    );
    let probe = Snapshot {
        files: vec![(
            "candidate.py".into(),
            change.after.as_bytes().to_vec(),
            0o600,
        )],
    };
    let archive = probe.archive(None, Some(&driver)).ok()?;
    let identity = hash(&serde_json::to_vec(&(hash(&archive), &expected)).ok()?);
    // For a new module, Python discovers import failures before any test
    // can run. Bind both ID sets to the unchanged test source in the snapshot.
    let discovery = (change.before.is_none() && test_ids.len() == methods && !imports.is_empty())
        .then(|| json!({"missing":module,"imports":imports,"tests":test_ids}));
    Some(Probe {
        archive,
        discovery,
        expected,
        identity,
    })
}

pub(super) async fn observe(id: &str, probe: Probe) -> Result<Value> {
    // -I -S excludes user site configuration and application startup hooks.
    let observation = execute(id, "python3 -I -S .earai-harness.py", probe.archive, false).await?;
    let output = observation["output"].as_str().unwrap_or("");
    let actual = serde_json::from_str::<Vec<i64>>(output);
    let matched = observation["exit"] == 0 && actual.is_ok_and(|v| v == probe.expected);
    Ok(
        json!({"oracle":"python_integer_examples_v1","identity":probe.identity,
        "observed_sha":hash(output.as_bytes()),"exit":observation["exit"],
        "count":probe.expected.len(),"matched":matched}),
    )
}

pub(super) fn new_module_ids(report: &Value, before: &Value, after: &Value) -> bool {
    let expected = &report["discovery"];
    let Some(module) = expected["missing"].as_str().filter(|m| identifier(m)) else {
        return false;
    };
    let exact = |observed: &Value, planned: &Value| {
        let (Some(ids), Some(want)) = (observed["ids"].as_array(), planned.as_array()) else {
            return false;
        };
        !want.is_empty()
            && want.len() == ids.len()
            && observed["discovered"] == ids.len()
            && want
                .iter()
                .all(|id| id.is_string() && ids.iter().filter(|i| *i == id).count() == 1)
            && ids.iter().all(|id| want.contains(id))
    };
    before["harness"] == true
        && after["harness"] == true
        && report["before"]["exit"] == 1
        && before["passed"] == 0
        && exact(before, &expected["imports"])
        && exact(after, &expected["tests"])
        && report["before"]["output"].as_str().is_some_and(|output| {
            output
                .lines()
                .filter(|s| *s == format!("ModuleNotFoundError: No module named '{module}'"))
                .count()
                == expected["imports"].as_array().unwrap().len()
        })
}

pub(super) fn status(report: &Value, suite_ok: bool, standard: bool) -> Status {
    let Some(exit) = report["after"]["exit"].as_i64() else {
        return Status::Incomplete;
    };
    if exit != 0 {
        return Status::Failed;
    }
    if !standard {
        return Status::Unsupported;
    }
    if report["after"]["evidence"]["passed"].as_u64().unwrap_or(0) == 0 {
        return Status::Incomplete;
    }
    if report["before"].is_null() {
        return Status::PassedUntrusted;
    }
    if !suite_ok {
        return Status::Incomplete;
    }
    let check = &report["supervisor"];
    if check.is_null() {
        return Status::PassedUntrusted;
    }
    if check["matched"] != true || check["exit"] != 0 {
        return Status::Failed;
    }
    if check["count"] != report["after"]["evidence"]["passed"]
        || (check["count"] != report["before"]["evidence"]["discovered"]
            && !new_module_ids(
                report,
                &report["before"]["evidence"],
                &report["after"]["evidence"],
            ))
    {
        return Status::Incomplete;
    }
    Status::Verified
}

/// Hash only the fields emitted by the engine. UI eligibility and rendering
/// metadata are deliberately outside this receipt. This is not a signature.
pub(super) fn binding(report: &Value) -> String {
    let mut hash = Sha256::new();
    for field in [
        "runtime",
        "discovery",
        "image_id",
        "snapshot",
        "candidate_sha",
        "command",
        "changeset_sha",
        "before",
        "after",
        "supervisor",
        "status",
    ] {
        hash.update(serde_json::to_vec(&report[field]).expect("serializable value"));
        hash.update([0]);
    }
    format!("{hash:x}", hash = hash.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passing_project_output_has_no_authority() {
        let mut report = json!({"before":{"evidence":{"discovered":1}},"after":{"exit":0,"evidence":{"passed":1}}});
        assert_eq!(status(&report, true, true), Status::PassedUntrusted);
        report["supervisor"] = json!({"count":1,"matched":false,"exit":0});
        assert_eq!(status(&report, true, true), Status::Failed);
        report["supervisor"]["matched"] = json!(true);
        assert_eq!(status(&report, true, true), Status::Verified);
        let digest = binding(&report);
        for field in [
            "changeset_sha",
            "snapshot",
            "candidate_sha",
            "image_id",
            "command",
            "after",
            "supervisor",
            "status",
        ] {
            let mut altered = report.clone();
            altered[field] = json!("changed");
            assert_ne!(binding(&altered), digest);
        }
    }
    #[test]
    fn new_module_requires_source_ids_and_matching_import_failure() {
        let source=b"from add import add\nclass T(unittest.TestCase):\n def test_a(self):self.assertEqual(add(1,2),3)\n def test_b(self):self.assertEqual(add(1,4),5)";
        let snapshot = Snapshot {
            files: vec![("test_add.py".into(), source.to_vec(), 0o600)],
        };
        let mut change = Change {
            path: "add.py".into(),
            before: None,
            after: "def add(a,b):return a+b".into(),
        };
        let discovery = plan(&snapshot, &change).unwrap().discovery.unwrap();
        let mut report = json!({"discovery":discovery,"before":{"exit":1,"output":"ModuleNotFoundError: No module named 'add'\n"}});
        let before = json!({"harness":true,"passed":0,"discovered":1,"ids":["unittest.loader._FailedTest.test_add"]});
        let after = json!({"harness":true,"passed":2,"discovered":2,"ids":["test_add.T.test_b","test_add.T.test_a"]});
        assert!(new_module_ids(&report, &before, &after));
        let mut wrong = after.clone();
        wrong["ids"][1] = json!("test_add.T.test_c");
        assert!(!new_module_ids(&report, &before, &wrong));
        report["before"]["output"] = json!("ModuleNotFoundError: No module named 'other'");
        assert!(!new_module_ids(&report, &before, &after));
        change.before = Some("existing".into());
        assert!(plan(&snapshot, &change).unwrap().discovery.is_none());
    }

    #[test]
    fn expected_values_stay_out_of_the_container() {
        let source =
            b"from total import total\ndef test_add(self):self.assertEqual(total(6,3),1782365)";
        let snap = Snapshot {
            files: vec![("test_total.py".into(), source.to_vec(), 0o600)],
        };
        let c = Change {
            path: "total.py".into(),
            before: None,
            after: "def total(a,b):return a+b".into(),
        };
        let probe = plan(&snap, &c).unwrap();
        assert_eq!(probe.expected, [1782365]);
        assert!(!String::from_utf8_lossy(&probe.archive).contains("1782365"));
    }
}
