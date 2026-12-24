//! CAPIO-CL and the class of the configuration of the CAPIO server, from their own C++ code
//! (`native/`): the files that the tools write are checked by the programs that read them.

use std::ffi::{CStr, c_char};

use anyhow::{Context, Result, bail};
use serde_json::Value;

mod raw {
    use std::ffi::c_char;

    unsafe extern "C" {
        pub fn capio_tools_workflow(
            text: *const c_char,
            length: usize,
            ok: *mut bool,
        ) -> *mut c_char;
        pub fn capio_tools_configuration_template(ok: *mut bool) -> *mut c_char;
        pub fn capio_tools_configuration(
            text: *const c_char,
            length: usize,
            overrides: *const c_char,
            overrides_length: usize,
            ok: *mut bool,
        ) -> *mut c_char;
        pub fn capio_tools_free(text: *mut c_char);
    }
}

/// The text that a native function returns, or its error.
fn call(work: impl FnOnce(*mut bool) -> *mut c_char) -> Result<String> {
    let mut ok = false;
    let text = work(&mut ok);
    if text.is_null() {
        bail!("out of memory");
    }
    // SAFETY: the native functions return a text that ends with a NUL, which is ours until it is
    // given back, here and once.
    let copy = unsafe {
        let copy = CStr::from_ptr(text).to_string_lossy().into_owned();
        raw::capio_tools_free(text);
        copy
    };
    if ok { Ok(copy) } else { bail!(copy) }
}

fn json(text: &str) -> Result<Value> {
    serde_json::from_str(text).context("the native part did not write JSON")
}

/// Check a CAPIO-CL document of any version, in YAML or JSON, and write it with the latest version:
/// `version` is the one that it had, `document` the new one, and `yaml` the file.
pub fn workflow(text: &str) -> Result<Value> {
    // SAFETY: the pointer and the length are those of `text`, which outlives the call.
    json(&call(|ok| unsafe {
        raw::capio_tools_workflow(text.as_ptr().cast(), text.len(), ok)
    })?)
}

/// `RuntimeConfiguration::writeTemplate`: a YAML file with every option, its help and its default.
pub fn configuration_template() -> Result<String> {
    // SAFETY: `ok` is valid for the call.
    call(|ok| unsafe { raw::capio_tools_configuration_template(ok) })
}

/// Make a `RuntimeConfiguration` from the content of a file and `key=value` overrides, and write
/// every value that it has, as YAML.
pub fn configuration(text: &str, overrides: &[String]) -> Result<String> {
    let mut list = String::new();
    for setting in overrides {
        if setting.contains('\0') {
            bail!("a setting cannot contain a NUL");
        }
        list.push_str(setting);
        list.push('\0');
    }
    // SAFETY: as in `workflow`, for both texts.
    call(|ok| unsafe {
        raw::capio_tools_configuration(
            text.as_ptr().cast(),
            text.len(),
            list.as_ptr().cast(),
            list.len(),
            ok,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_workflow_is_checked_and_written_by_capio_cl() {
        let document = json!({"version": "2.0", "name": "genome", "graph": [
            {"out/*.txt": {"type": "file", "producers": ["a"], "consumers": ["b"],
                "streaming": {"commit": "on_close:2", "mode": "no_update"},
                "storage": {"media": "memory"}}},
        ]});
        let written = workflow(&document.to_string()).unwrap();
        let yaml = written["yaml"].as_str().unwrap();
        assert!(yaml.contains("commit: on_close:2"), "{yaml}");
        assert_eq!(written["document"]["name"], "genome");
        // what it wrote is read back as the same
        let again = workflow(yaml).unwrap();
        assert_eq!(again["document"], written["document"]);
        assert_eq!(again["yaml"], written["yaml"]);
    }

    #[test]
    fn an_old_workflow_is_upgraded() {
        let old = json!({"name": "old", "IO_Graph": [
            {"name": "writer", "input_stream": [], "output_stream": ["file0"],
                "streaming": [{"name": ["file0"], "committed": "on_close"}]},
        ]});
        let written = workflow(&old.to_string()).unwrap();
        assert_eq!(written["version"], "1.0");
        assert_eq!(written["document"]["version"], "2.0");
        let rule = &written["document"]["graph"][0]["file0"];
        assert_eq!(rule["producers"], json!(["writer"]));
    }

    #[test]
    fn a_wrong_workflow_tells_why() {
        let wrong = json!({"version": "2.0", "name": "x", "graph": [
            {"f": {"type": "file", "streaming": {"commit": "never"}}}]});
        let error = workflow(&wrong.to_string()).unwrap_err().to_string();
        println!("{error}");
        assert!(
            error.contains("commit") || error.contains("never"),
            "{error}"
        );
        assert!(workflow("[1, 2").is_err());
        assert!(workflow("").is_err());
    }
}
