//! Browser demo for the `community-pulse` library.

mod card;
mod graph;
mod layout;

use std::time::Duration;

use community_pulse::GraphResponse;
use gloo_net::http::Request;
use leptos::prelude::*;
use leptos::task::spawn_local;

use card::TopicCard;
use graph::TopicGraph;

const REFRESH_EVERY: Duration = Duration::from_secs(60);
/// Below this width the page uses its phone layout. Matches `style.css`.
const PHONE_WIDTH: f64 = 768.0;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(App);
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Cards,
    Graph,
}

async fn fetch_pulse() -> Result<GraphResponse, String> {
    let response = Request::get("/pulse/graph?min_edge_weight=1")
        .send()
        .await
        .map_err(|_| "The server could not be reached.".to_string())?;
    match response.status() {
        200 => response
            .json()
            .await
            .map_err(|_| "The server sent an unexpected reply.".into()),
        429 => Err("Too many requests. Try again shortly.".into()),
        503 => Err("Hacker News is unavailable right now.".into()),
        status => Err(format!("The server returned an error ({status}).")),
    }
}

fn is_phone() -> bool {
    window()
        .inner_width()
        .ok()
        .and_then(|width| width.as_f64())
        .is_some_and(|width| width < PHONE_WIDTH)
}

#[component]
fn App() -> impl IntoView {
    let pulse = RwSignal::new(None::<GraphResponse>);
    let error = RwSignal::new(None::<String>);
    let phone = RwSignal::new(is_phone());
    let view = RwSignal::new(if is_phone() { View::Cards } else { View::Graph });

    let selected = RwSignal::new(None::<String>);

    let refresh = move || {
        spawn_local(async move {
            match fetch_pulse().await {
                Ok(data) => {
                    error.set(data.warning.clone());
                    if pulse.get_untracked().as_ref() != Some(&data) {
                        pulse.set(Some(data));
                    }
                }
                // Data already on screen stays there, with the error above it.
                Err(message) => error.set(Some(message)),
            }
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
                <h1>"Community Pulse"</h1>
                <p class="muted">
                    {move || match pulse.get() {
                        Some(p) => {
                            format!("Hacker News topics at {} UTC", p.captured_at.format("%H:%M"))
                        }
                        None => "Emerging topics on Hacker News".into(),
                    }}
                </p>
            </div>
            <nav aria-label="View">{tab(View::Cards, "Cards")} {tab(View::Graph, "Graph")}</nav>
        </header>
        <main>
            {move || {
                error
                    .get()
                    .map(|message| {
                        view! {
                            <div class="notice" role="alert">
                                <span>{message}</span>
                                <button type="button" on:click=move |_| refresh()>
                                    "Try again"
                                </button>
                            </div>
                        }
                    })
            }}
            {move || match pulse.get() {
                None => {
                    error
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
                    match view.get() {
                        View::Cards => {
                            view! {
                                <div class="cards">
                                    {p
                                        .nodes
                                        .into_iter()
                                        .map(|topic| view! { <TopicCard topic /> })
                                        .collect_view()}
                                </div>
                            }
                                .into_any()
                        }
                        View::Graph => {
                            view! { <TopicGraph topics=p.nodes edges=p.edges phone selected /> }.into_any()
                        }
                    }
                }
            }}
        </main>
    }
}
