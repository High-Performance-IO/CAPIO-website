//! The windows of the program. The page in them is served from this process: its address,
//! `capio://localhost`, exists only there.

use std::borrow::Cow;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::body::{Body, to_bytes};
use axum::http::{Request, Response};
use gtk::prelude::*;
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{
    ControlFlow, EventLoop, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget,
};
use tao::platform::run_return::EventLoopExtRunReturn;
use tao::platform::unix::WindowExtUnix;
use tao::window::{Window, WindowBuilder, WindowId};
use tower::ServiceExt;
use wry::{
    NewWindowResponse, RequestAsyncResponder, WebContext, WebView, WebViewBuilder,
    WebViewBuilderExtUnix,
};

const SCHEME: &str = "capio";
const PAGE: &str = "capio://localhost/";
/// Where a page asks for a file of this machine: only a window can show the dialog.
const PICK: &str = "/api/pick";

/// What a page asks of the program.
enum Asked {
    /// Another window, with the page at this address.
    Open(String),
    /// Another title for a window.
    Title(WindowId, String),
}

/// A window, and the page in it, which goes first.
struct Shown {
    _view: WebView,
    window: Window,
}

/// The windows, before they open.
pub struct Windows {
    events: EventLoop<Asked>,
}

impl Windows {
    /// Connect to the screen.
    pub fn new() -> Result<Windows> {
        if gtk::init().is_err() {
            bail!("there is no screen to open the window on: --help lists the commands without it");
        }
        let events = EventLoopBuilder::with_user_event().build();
        Ok(Windows { events })
    }

    /// Show the page of `router` until the last window is closed.
    pub fn run(mut self, router: Router) -> Result<()> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        // the drafts and the theme are kept there
        let mut context = WebContext::new(data_folder());
        let proxy = self.events.create_proxy();
        // what the first window sets for its context holds for the others too
        let builder = WebViewBuilder::new_with_web_context(&mut context)
            .with_asynchronous_custom_protocol(SCHEME.into(), move |_, request, responder| {
                if request.uri().path() == PICK {
                    return pick_file(request.body(), responder);
                }
                let router = router.clone();
                runtime.spawn(async move { responder.respond(answer(router, request).await) });
            })
            .with_download_started_handler(|_, path| choose_file(path));
        let first = open(&self.events, builder, &proxy, PAGE)?;
        let mut windows = HashMap::from([(first.window.id(), first)]);
        self.events.run_return(|event, target, flow| {
            *flow = ControlFlow::Wait;
            match event {
                Event::UserEvent(Asked::Open(address)) => {
                    let builder = WebViewBuilder::new_with_web_context(&mut context);
                    match open(target, builder, &proxy, &address) {
                        Ok(more) => drop(windows.insert(more.window.id(), more)),
                        Err(error) => eprintln!("cannot open a window: {error:#}"),
                    }
                }
                Event::UserEvent(Asked::Title(id, title)) => {
                    if let Some(shown) = windows.get(&id) {
                        shown.window.set_title(&title);
                    }
                }
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    window_id,
                    ..
                } => {
                    windows.remove(&window_id);
                    if windows.is_empty() {
                        *flow = ControlFlow::Exit;
                    }
                }
                _ => {}
            }
        });
        Ok(())
    }
}

/// Open a window that shows `address`.
fn open(
    target: &EventLoopWindowTarget<Asked>,
    builder: WebViewBuilder,
    proxy: &EventLoopProxy<Asked>,
    address: &str,
) -> Result<Shown> {
    let window = WindowBuilder::new()
        .with_title("capio-tools")
        .with_inner_size(LogicalSize::new(1280.0, 800.0))
        .with_min_inner_size(LogicalSize::new(480.0, 360.0))
        .build(target)?;
    let (id, titles, links) = (window.id(), proxy.clone(), proxy.clone());
    let view = builder
        .with_url(address)
        .with_clipboard(true)
        .with_document_title_changed_handler(move |title| {
            let _ = titles.send_event(Asked::Title(id, title));
        })
        .with_navigation_handler(|address| {
            is_own(&address) || is_file(&address) || browse(&address)
        })
        .with_new_window_req_handler(move |address, _| {
            if is_own(&address) {
                let _ = links.send_event(Asked::Open(address));
            } else {
                browse(&address);
            }
            NewWindowResponse::Deny
        })
        .build_gtk(window.default_vbox().context("the window has no content")?)?;
    Ok(Shown {
        _view: view,
        window,
    })
}

/// Answer a request of a page.
async fn answer(router: Router, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let Ok(response) = router.oneshot(request.map(Body::from)).await;
    let (parts, body) = response.into_parts();
    let body = to_bytes(body, usize::MAX).await.unwrap_or_default();
    Response::from_parts(parts, Cow::Owned(body.into()))
}

/// Whether an address is one of the pages of this program.
fn is_own(address: &str) -> bool {
    address.starts_with(PAGE)
}

/// Whether an address is a file that the page made, to save it.
fn is_file(address: &str) -> bool {
    address.strip_prefix("blob:").is_some_and(is_own)
}

/// Open a web address in the browser of the user. The window itself does not go there.
fn browse(address: &str) -> bool {
    if (address.starts_with("https://") || address.starts_with("http://"))
        && let Err(error) =
            gtk::gio::AppInfo::launch_default_for_uri(address, None::<&gtk::gio::AppLaunchContext>)
    {
        eprintln!("cannot open {address}: {error}");
    }
    false
}

/// The dialog of the system that asks for a file, over the window in use.
fn file_dialog(title: &str, action: gtk::FileChooserAction) -> gtk::FileChooserNative {
    let windows = gtk::Window::list_toplevels().into_iter();
    let mut windows = windows.filter_map(|window| window.downcast::<gtk::Window>().ok());
    let window = windows.find(|window| window.is_active());
    gtk::FileChooserNative::new(Some(title), window.as_ref(), action, None, None)
}

/// Ask for a configuration file, and answer with its path, or null. `near` is the path that the
/// page has now, as JSON: the dialog starts in its folder.
fn pick_file(near: &[u8], responder: RequestAsyncResponder) {
    let dialog = file_dialog("Open a configuration", gtk::FileChooserAction::Open);
    for (name, patterns) in [
        ("CAPIO configuration (YAML)", &["*.yaml", "*.yml"][..]),
        ("All files", &["*"]),
    ] {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(name));
        patterns.iter().for_each(|one| filter.add_pattern(one));
        dialog.add_filter(filter);
    }
    let near: String = serde_json::from_slice(near).unwrap_or_default();
    if let Some(folder) = Path::new(&near).parent().filter(|folder| folder.is_dir()) {
        dialog.set_current_folder(folder);
    }
    // the dialog lives until it is answered: nothing else holds it
    let waiting = Cell::new(Some((responder, dialog.clone())));
    dialog.connect_response(move |dialog, response| {
        let Some((responder, _open)) = waiting.take() else {
            return;
        };
        let chosen = dialog
            .filename()
            .filter(|_| response == gtk::ResponseType::Accept);
        let path = chosen.map(|path| path.to_string_lossy().into_owned());
        let text = serde_json::json!({ "path": path }).to_string();
        responder.respond(Response::new(text.into_bytes()));
    });
    dialog.show();
}

/// Ask where to save a file that the page made. `path` is the suggestion, and then the choice.
fn choose_file(path: &mut PathBuf) -> bool {
    let dialog = file_dialog("Save the file", gtk::FileChooserAction::Save);
    dialog.set_do_overwrite_confirmation(true);
    if let Some(folder) = path.parent() {
        dialog.set_current_folder(folder);
    }
    if let Some(name) = path.file_name() {
        dialog.set_current_name(&name.to_string_lossy());
    }
    let chosen = dialog.run() == gtk::ResponseType::Accept;
    match dialog.filename().filter(|_| chosen) {
        Some(file) => *path = file,
        None => return false,
    }
    true
}

/// Where the program keeps the data of the page.
fn data_folder() -> Option<PathBuf> {
    let given = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let folder = given.filter(|folder| folder.is_absolute()).or_else(|| {
        let home = std::env::var_os("HOME")?;
        Some(PathBuf::from(home).join(".local/share"))
    })?;
    Some(folder.join("capio-tools"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pages_of_the_program_are_its_own() {
        assert!(is_own("capio://localhost/#/manual/capio"));
        for other in [
            "https://localhost/",
            "capio://localhost.example/",
            "file:///etc/passwd",
        ] {
            assert!(!is_own(other) && !is_file(other), "{other}");
        }
        assert!(is_file("blob:capio://localhost/5d1c"));
        assert!(!is_file("blob:https://localhost/5d1c"));
    }
}
