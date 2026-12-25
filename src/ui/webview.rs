//! The manual inside the window, on macOS: a WKWebView laid over the place of the page. It reads the
//! manual that the program carries, at `capio://manual/`, and opens the links to the web in the
//! browser. Linux opens the manual in the browser (see `docs.rs`).

use std::borrow::Cow;

use eframe::egui;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::http::{Request, Response, StatusCode, header::CONTENT_TYPE};
use wry::{Rect, WebView, WebViewBuilder, WebViewId};

use super::docs;
use crate::manual;

const SCHEME: &str = "capio";
const ORIGIN: &str = "capio://manual/";
const WEBSITE: &str = "https://capio.hpc4ai.it/docs/";

/// The webview, made when the manual is first shown.
#[derive(Default)]
pub struct Manual {
    view: Option<WebView>,
    /// The page to show when the webview is made.
    first: String,
    shown: bool,
    pub error: String,
}

/// The address of a place of the manual, as `capio/capio_user.html#anchor`.
fn address(place: &str) -> String {
    if manual::is_here() {
        format!("{ORIGIN}{place}")
    } else {
        format!("{WEBSITE}{place}")
    }
}

/// A file of the manual, for the webview.
fn serve(_: WebViewId, request: Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let name = request.uri().path().trim_start_matches('/');
    let name = if name.is_empty() { docs::FIRST } else { name };
    match manual::find(name) {
        Some((kind, content)) => Response::builder()
            .header(CONTENT_TYPE, kind)
            .body(Cow::Owned(content)),
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(CONTENT_TYPE, "text/plain")
            .body(Cow::Borrowed(b"This page is not in the manual.".as_slice())),
    }
    .expect("a response")
}

/// Whether the webview goes to `url` itself: the manual does, the rest opens in the browser.
fn stays(url: &str) -> bool {
    let inside = url.starts_with(ORIGIN) || url.starts_with("about:");
    if inside || (!manual::is_here() && url.starts_with(WEBSITE)) {
        return true;
    }
    docs::browse(url);
    false
}

impl Manual {
    /// Show `place` of the manual.
    pub fn go(&mut self, place: &str) {
        match &self.view {
            Some(view) => {
                if let Err(error) = view.load_url(&address(place)) {
                    self.error = error.to_string();
                }
            }
            None => self.first = place.to_string(),
        }
    }

    /// The place of the manual that is shown, to open it elsewhere.
    pub fn place(&self) -> String {
        let url = self.view.as_ref().and_then(|v| v.url().ok());
        match url {
            Some(url) if url.starts_with(ORIGIN) => url[ORIGIN.len()..].to_string(),
            Some(url) if url.starts_with(WEBSITE) => url[WEBSITE.len()..].to_string(),
            _ => self.first.clone(),
        }
    }

    /// Back or forward in what the manual showed.
    pub fn history(&self, back: bool) {
        if let Some(view) = &self.view {
            let _ = view.evaluate_script(if back {
                "history.back()"
            } else {
                "history.forward()"
            });
        }
    }

    /// Lay the manual over `rect` of the window, which `window` is.
    pub fn show(&mut self, window: &eframe::Frame, ctx: &egui::Context, rect: egui::Rect) {
        // the points of egui are those of macOS, times the zoom of the window
        let zoom = ctx.zoom_factor();
        let bounds = Rect {
            position: LogicalPosition::new(rect.min.x * zoom, rect.min.y * zoom).into(),
            size: LogicalSize::new(rect.width() * zoom, rect.height() * zoom).into(),
        };
        match &self.view {
            Some(view) => {
                let _ = view.set_bounds(bounds);
                if !self.shown {
                    let _ = view.set_visible(true);
                }
            }
            None => {
                let first = if self.first.is_empty() {
                    docs::FIRST.to_string()
                } else {
                    self.first.clone()
                };
                let built = WebViewBuilder::new()
                    .with_bounds(bounds)
                    .with_custom_protocol(SCHEME.into(), serve)
                    .with_navigation_handler(|url| stays(&url))
                    .with_new_window_req_handler(|url, _| {
                        docs::browse(&url);
                        wry::NewWindowResponse::Deny
                    })
                    .with_url(address(&first))
                    .build_as_child(window);
                match built {
                    Ok(view) => self.view = Some(view),
                    Err(error) => {
                        self.error = format!("The manual cannot be shown: {error}");
                        return;
                    }
                }
            }
        }
        self.shown = true;
    }

    /// Take the manual away: something else is shown, or a dialog is over the window.
    pub fn hide(&mut self) {
        if self.shown {
            if let Some(view) = &self.view {
                let _ = view.set_visible(false);
                let _ = view.focus_parent();
            }
            self.shown = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(url: &str) -> Response<Cow<'static, [u8]>> {
        let request = Request::builder().uri(url).body(Vec::new()).unwrap();
        serve(WebViewId::from("manual"), request)
    }

    #[test]
    fn the_pages_of_the_manual_are_served_with_their_type() {
        if !manual::is_here() {
            return;
        }
        let page = get(&address(docs::FIRST));
        assert_eq!(page.status(), StatusCode::OK);
        assert!(
            page.headers()[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
        assert_eq!(get("capio://manual/").status(), StatusCode::OK);
        assert_eq!(
            get("capio://manual/no/such.html").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn the_manual_stays_in_the_window() {
        assert!(stays(&address(docs::FIRST)));
        assert!(stays("about:blank"));
    }
}
