//! CAPIO-CL and the class of the configuration of the CAPIO server, from their own C++ code
//! (`native/`): the files that the tools write are checked by the programs that read them.

use std::ffi::{CStr, CString, c_char};
use std::os::fd::FromRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde_json::Value;

mod raw {
    use std::ffi::{c_char, c_int, c_uint};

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
        pub fn capio_tools_control(ok: *mut bool) -> *mut c_char;
        pub fn capio_tools_tailnet_join(
            control_url: *const c_char,
            auth_key: *const c_char,
            host_name: *const c_char,
            state_dir: *const c_char,
            show_login_url: extern "C" fn(*const c_char),
            ok: *mut bool,
        ) -> *mut c_char;
        pub fn capio_tools_tailnet_leave();
        pub fn capio_tools_tailnet_log(ok: *mut bool) -> *mut c_char;
        pub fn capio_tools_tailnet_servers(tag: *const c_char, ok: *mut bool) -> *mut c_char;
        pub fn capio_tools_tailnet_dial(host: *const c_char, port: c_uint) -> c_int;
        pub fn capio_tools_mtcl_connect(address: *const c_char) -> c_int;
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

/// The control protocol of the server.
pub fn control() -> Result<Value> {
    // SAFETY: `ok` is valid for the call.
    json(&call(|ok| unsafe { raw::capio_tools_control(ok) })?)
}

/// Who is shown the address that adds the node to the tailnet.
static SHOW_LOGIN_URL: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

extern "C" fn show_login_url(url: *const c_char) {
    // SAFETY: the node gives a text that ends with a NUL and lasts for the call.
    let url = unsafe { CStr::from_ptr(url) }.to_string_lossy();
    if let Some(show) = SHOW_LOGIN_URL.get() {
        show(&url);
    }
}

/// Join a tailnet as a monitor of the machine `host`, in place of the node that there was: the name
/// of the node. It waits until it is done. Without a key, `show` gets the address where the user
/// adds the node.
pub fn join(url: &str, key: &str, host: &str, state: &Path, show: fn(&str)) -> Result<String> {
    let _ = SHOW_LOGIN_URL.set(show);
    let (url, key, host) = (CString::new(url)?, CString::new(key)?, CString::new(host)?);
    let state = CString::new(state.as_os_str().as_bytes())?;
    // SAFETY: the texts end with a NUL and outlive the call; `show_login_url` does not unwind.
    call(|ok| unsafe {
        raw::capio_tools_tailnet_join(
            url.as_ptr(),
            key.as_ptr(),
            host.as_ptr(),
            state.as_ptr(),
            show_login_url,
            ok,
        )
    })
}

/// Leave the tailnet, if this process is in one.
pub fn leave() {
    // SAFETY: it takes nothing, and can be called at any time.
    unsafe { raw::capio_tools_tailnet_leave() }
}

/// The last lines that libtailscale logged since the node started to join: how far it is.
pub fn tailnet_log() -> Vec<String> {
    // SAFETY: `ok` is valid for the call.
    call(|ok| unsafe { raw::capio_tools_tailnet_log(ok) })
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// A machine of the tailnet.
#[derive(Debug, Deserialize)]
pub struct Machine {
    pub name: String,
    pub online: bool,
}

/// The machines of the tailnet with `tag`, all if it is empty, but the monitors.
pub fn tailnet_servers(tag: &str) -> Result<Vec<Machine>> {
    let tag = CString::new(tag)?;
    // SAFETY: the text ends with a NUL and outlives the call.
    let list = call(|ok| unsafe { raw::capio_tools_tailnet_servers(tag.as_ptr(), ok) })?;
    serde_json::from_str(&list).context("the native part did not write JSON")
}

/// Connect to `port` of the machine `host` of the tailnet. It may wait for long.
pub fn dial(host: &str, port: u16) -> Option<UnixStream> {
    let host = CString::new(host).ok()?;
    // SAFETY: the text ends with a NUL and outlives the call. The descriptor is one end of a pair of
    // Unix sockets, whose other end libtailscale has, and it is ours.
    unsafe {
        let connection = raw::capio_tools_tailnet_dial(host.as_ptr(), port.into());
        (connection >= 0).then(|| UnixStream::from_raw_fd(connection))
    }
}

/// Connect to the server whose MTCL backend listens on `address`. It may wait for some seconds.
pub fn connect_mtcl(address: &str) -> Option<UnixStream> {
    let address = CString::new(address).ok()?;
    // SAFETY: as in `dial`; a thread of the native part has the other end.
    unsafe {
        let connection = raw::capio_tools_mtcl_connect(address.as_ptr());
        (connection >= 0).then(|| UnixStream::from_raw_fd(connection))
    }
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

    #[test]
    fn a_node_that_cannot_keep_its_identity_does_not_join() {
        // this also starts Go, which libtailscale is written in
        let state = Path::new("/proc/no/such/place");
        let error = join("https://hs.example.org", "k3y", "host", state, |_| {}).unwrap_err();
        assert!(error.to_string().contains("/proc/no/such/place"), "{error}");
        assert!(dial("host", 1).is_none());
        assert!(tailnet_servers("").is_err());
    }
}
