//! The application on a computer without Python. In its own file, because the interpreter is
//! chosen with an environment variable of the process.

use backaxis_server::plugins::Plugins;
use serde_json::{json, Value};

#[test]
fn plugins_explain_what_to_install() {
    std::env::set_var("BACKAXIS_PYTHON", "/nonexistent/python");
    let dir = tempfile::tempdir().unwrap();
    // Without plugins nobody looks for Python.
    let plugins = Plugins::new(dir.path());
    let status = plugins.status();
    assert_eq!((&status["loaded"], &status["errors"]), (&json!([]), &json!([])));
    assert_eq!((&status["python_missing"], plugins.python()), (&Value::Null, Value::Null));

    std::fs::write(dir.path().join("strategies/mine.py"), "STRATEGY = {}").unwrap();
    plugins.reload();
    let status = plugins.status();
    let text = status["python_missing"].as_str().unwrap();
    assert!(text.contains("pandas") && text.contains("Reload"));
    assert_eq!(status["errors"], json!([{"file": "mine.py", "error": text}]));
    assert!(plugins.all().is_empty());
}
