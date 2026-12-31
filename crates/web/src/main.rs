//! Browser demo for the `community-pulse` library.

mod card;
mod graph;
mod layout;

use std::time::Duration;

use community_pulse_api::{ErrorResponse, GraphResponse};
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::{JsCast, JsValue};
use web_sys::{AbortSignal, FocusOptions, HtmlElement};

use card::{TopicCard, linked};
use graph::{Legend, TopicGraph};

const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// A fetch from Hacker News, which a request may have to wait for, takes up to 20.
const TIMEOUT_MS: u32 = 30_000;
/// Below this size the page opens on cards and draws a taller graph. The height is
/// that of a phone held sideways.
const PHONE_WIDTH: f64 = 768.0;
const PHONE_HEIGHT: f64 = 500.0;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
    if let Some(element) = document().get_element_by_id("fallback") {
        element.remove();
    }
}

/// Ids of elements that get the focus.
const RETRY: &str = "retry";
const TITLE: &str = "title";

#[derive(Clone, Copy, PartialEq)]
enum View {
    Cards,
    Graph,
}

/// A message above the topics.
#[derive(Clone, PartialEq)]
struct Notice {
    message: String,
    /// Whether to offer a reload of the page in place of another try.
    reload: bool,
}

impl From<String> for Notice {
    fn from(message: String) -> Self {
        Self {
            message,
            reload: false,
        }
    }
}

async fn fetch_pulse() -> Result<GraphResponse, Notice> {
    let response = Request::get("/pulse/graph?min_edge_weight=1")
        .abort_signal(Some(&AbortSignal::timeout_with_u32(TIMEOUT_MS)))
        .send()
        .await
        .map_err(|error| {
            leptos::logging::error!("no reply: {error}");
            Notice::from("The server could not be reached.".to_string())
        })?;
    if !response.ok() {
        let status = response.status();
        let detail = response.json::<ErrorResponse>().await.map(|e| e.detail);
        let detail = detail.unwrap_or(format!("The server returned an error ({status})."));
        return Err(detail.into());
    }
    response.json().await.map_err(|error| {
        leptos::logging::error!("unexpected reply: {error}");
        Notice {
            message: "The server sent an unexpected reply. This page may be out of date.".into(),
            reload: true,
        }
    })
}

fn is_phone() -> bool {
    let below = |size: Result<JsValue, JsValue>, limit| {
        size.is_ok_and(|size| size.as_f64().is_some_and(|size| size < limit))
    };
    below(window().inner_width(), PHONE_WIDTH) || below(window().inner_height(), PHONE_HEIGHT)
}

fn focus(id: &str) {
    if let Some(element) = document().get_element_by_id(id) {
        let options = FocusOptions::new();
        options.set_prevent_scroll(true);
        // SVG elements have the same method.
        let element: HtmlElement = element.unchecked_into();
        _ = element.focus_with_options(&options);
    }
}

/// Runs `update`, which redraws elements, and focuses the same one afterwards.
///
/// Without this, someone using a keyboard would start again at the top of the
/// page after each refresh.
fn keep_focus(update: impl FnOnce()) {
    let id = document().active_element().map(|element| element.id());
    update();
    let Some(id) = id.filter(|id| !id.is_empty()) else {
        return;
    };
    request_animation_frame(move || {
        if document().get_element_by_id(&id).is_some() {
            focus(&id);
        } else if id == RETRY {
            // The notice is gone, and the topics follow the title.
            focus(TITLE);
        }
    });
}

#[component]
fn App() -> impl IntoView {
    let pulse = RwSignal::new(None::<GraphResponse>);
    let notice = RwSignal::new(None::<Notice>);
    let loading = RwSignal::new(false);
    let phone = RwSignal::new(is_phone());
    let view = RwSignal::new(if is_phone() { View::Cards } else { View::Graph });

    let selected = RwSignal::new(None::<String>);

    // Requests can overlap, and a slow one must not undo a later one.
    let sent = StoredValue::new(0_u32);
    let shown = StoredValue::new(0_u32);
    let refresh = move || {
        sent.update_value(|n| *n += 1);
        let number = sent.get_value();
        loading.set(true);
        spawn_local(async move {
            let result = fetch_pulse().await;
            if number == sent.get_value() {
                loading.set(false);
            }
            if number < shown.get_value() {
                return;
            }
            shown.set_value(number);
            keep_focus(|| match result {
                Ok(data) => {
                    notice.set(data.warning.clone().map(Notice::from));
                    if pulse.get_untracked().as_ref() != Some(&data) {
                        pulse.set(Some(data));
                    }
                }
                // Data already on screen stays there, with the notice above it.
                Err(problem) => notice.set(Some(problem)),
            });
        });
    };
    refresh();
    // A hidden tab must not keep the server fetching for nobody.
    let refresh_if_visible = move || {
        if !document().hidden() {
            refresh();
        }
    };
    set_interval(refresh_if_visible, REFRESH_EVERY);
    window_event_listener(leptos::ev::visibilitychange, move |_| refresh_if_visible());
    window_event_listener(leptos::ev::resize, move |_| {
        let now = is_phone();
        if phone.get_untracked() != now {
            phone.set(now);
        }
    });

    let shows_graph = Memo::new(move |_| {
        view.get() == View::Graph && pulse.with(|p| p.as_ref().is_some_and(|p| !p.nodes.is_empty()))
    });

    let tab = move |target: View, label: &'static str| {
        view! {
            <button
                type="button"
                aria-pressed=move || (view.get() == target).to_string()
                on:click=move |_| view.set(target)
            >
                {label}
            </button>
        }
    };

    view! {
        <header>
            <div>
                <h1 id=TITLE tabindex="-1">"Community Pulse"</h1>
                <p class="muted">
                    {move || match pulse.get() {
                        Some(p) => {
                            let time = p.captured_at.strftime("%-d %b, %H:%M");
                            format!("Hacker News topics, {time} UTC")
                        }
                        None => "Emerging topics on Hacker News".into(),
                    }}
                </p>
            </div>
            <nav aria-label="View">{tab(View::Cards, "Cards")} {tab(View::Graph, "Graph")}</nav>
        </header>
        <main>
            {move || {
                notice
                    .get()
                    .map(|Notice { message, reload }| {
                        let act = move |_| {
                            if reload {
                                _ = window().location().reload();
                            } else if !loading.get_untracked() {
                                refresh();
                            }
                        };
                        let label = move || match (reload, loading.get()) {
                            (true, _) => "Reload the page",
                            (false, true) => "Trying…",
                            (false, false) => "Try again",
                        };
                        view! {
                            <div class="notice" role="alert">
                                <span>{message}</span>
                                <button id=RETRY type="button" on:click=act>
                                    {label}
                                </button>
                            </div>
                        }
                    })
            }}
            {move || match pulse.get() {
                None => {
                    notice
                        .get()
                        .is_none()
                        .then(|| view! { <p class="empty">"Loading topics…"</p> })
                        .into_any()
                }
                Some(p) if p.nodes.is_empty() => {
                    view! { <p class="empty">"No known topics on the front page right now."</p> }
                        .into_any()
                }
                Some(p) => {
                    let links = {
                        let (nodes, edges) = (p.nodes.clone(), p.edges.clone());
                        move |slug: &str| linked(slug, &nodes, &edges)
                    };
                    match view.get() {
                        View::Cards => {
                            view! {
                                <div class="cards">
                                    {p
                                        .nodes
                                        .into_iter()
                                        .map(|topic| {
                                            let links = links(&topic.slug);
                                            view! { <TopicCard topic links since=p.trend_since /> }
                                        })
                                        .collect_view()}
                                </div>
                            }
                                .into_any()
                        }
                        View::Graph => {
                            view! { <TopicGraph topics=p.nodes edges=p.edges since=p.trend_since phone selected /> }.into_any()
                        }
                    }
                }
            }}
            {move || shows_graph.get().then(|| view! { <Legend /> })}
        </main>
    }
}
