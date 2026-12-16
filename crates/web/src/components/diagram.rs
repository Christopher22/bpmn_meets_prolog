//! The bpmn-js diagram pane.

use bpmn_engine::{Outcome, Problem, Rendering};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::Closure;

use crate::app::{Analysis, AppState, LastRender};
use crate::bpmn_js::Viewer;

/// CSS class bpmn-js puts on elements that `bpmn_check/2` complains about.
const PROBLEM_MARKER: &str = "bpmn-problem";

/// CSS class bpmn-js puts on elements the behavioural analysis mentions.
const BEHAVIOUR_MARKER: &str = "bpmn-behaviour";

/// The elements the analysis of the last render mentions: `None` while it
/// runs or if nothing was rendered, so the outlines shown stay as they are.
fn behaviour_marks(last: Option<&LastRender>) -> Option<Vec<String>> {
    let last = last?;
    last.xml()?;
    match &last.analysis {
        Analysis::Running => None,
        Analysis::Done {
            result: Ok(Some(behaviour)),
            ..
        } => {
            let mut ids: Vec<String> = behaviour
                .findings
                .iter()
                .flat_map(|finding| finding.elements().iter().cloned())
                .collect();
            ids.sort();
            ids.dedup();
            Some(ids)
        }
        Analysis::Done { .. } | Analysis::Interrupted => Some(Vec::new()),
    }
}

/// What the viewer needs from a successful render.
#[derive(Debug, Clone, PartialEq)]
struct Drawing {
    xml: String,
    flagged: Vec<String>,
}

impl Drawing {
    fn of(last: Option<&LastRender>) -> Option<Self> {
        match last?.result.as_ref().ok()? {
            Rendering {
                outcome: Outcome::Rendered { xml, problems },
                ..
            } => Some(Self {
                xml: xml.clone(),
                flagged: problems
                    .iter()
                    .filter_map(Problem::element)
                    .map(str::to_owned)
                    .collect(),
            }),
            _ => None,
        }
    }
}

/// Keeps the viewer's double-click listener alive.
type Listener = StoredValue<Option<Closure<dyn FnMut(JsValue)>>, LocalStorage>;

/// Creates the viewer; double-clicking an element asks to rename it.
fn create_viewer(
    element: &web_sys::HtmlDivElement,
    state: AppState,
    double_click: Listener,
) -> Result<Viewer, String> {
    let created =
        Viewer::new(element).map_err(|cause| format!("bpmn-js is not available: {cause:?}"))?;
    double_click.set_value(Some(created.on_double_click(move |id| {
        state.rename_request.set(Some(id));
    })));
    Ok(created)
}

/// The behaviour marker on the diagram shown.
#[derive(Clone, Copy)]
struct BehaviourMarks {
    /// The elements that should carry it.
    wanted: Memo<Option<Vec<String>>>,
    /// The elements that carry it.
    marked: StoredValue<Vec<String>>,
    /// Whether an import is running, which will apply `wanted` when done.
    importing: StoredValue<bool>,
}

impl BehaviourMarks {
    fn new(state: AppState) -> Self {
        Self {
            wanted: Memo::new(move |_| state.last.with(|last| behaviour_marks(last.as_ref()))),
            marked: StoredValue::new(Vec::new()),
            importing: StoredValue::new(false),
        }
    }

    /// An analysis finishing does not change the XML: only the markers move.
    fn follow(self, viewer: StoredValue<Option<Viewer>, LocalStorage>) {
        Effect::new(move |_| {
            self.wanted.track();
            if self.importing.get_value() {
                return;
            }
            viewer.with_value(|current| {
                if let Some(current) = current {
                    self.apply(current);
                }
            });
        });
    }

    /// The import replaced every element, and with it the markers.
    fn imported(self, current: &Viewer, ok: bool) {
        self.importing.set_value(false);
        self.marked.set_value(Vec::new());
        if ok {
            self.apply(current);
        }
    }

    fn apply(self, current: &Viewer) {
        let Some(ids) = self.wanted.get_untracked() else {
            return;
        };
        self.marked
            .with_value(|old| current.unmark(old, BEHAVIOUR_MARKER));
        current.mark(&ids, BEHAVIOUR_MARKER);
        self.marked.set_value(ids);
    }
}

/// Shows the latest successfully rendered model. Failed renders leave the
/// previous diagram in place, and the viewport survives re-imports.
#[component]
pub(crate) fn Diagram() -> impl IntoView {
    let state = expect_context::<AppState>();
    let container = NodeRef::<html::Div>::new();
    let viewer = StoredValue::new_local(None::<Viewer>);
    let double_click = StoredValue::new_local(None::<Closure<dyn FnMut(JsValue)>>);
    let error = RwSignal::new(None::<String>);
    let shown = RwSignal::new(false);
    let generation = StoredValue::new(0_u64);

    // Equal XML (say, after editing a comment) is not imported again.
    let drawing = Memo::new(move |_| state.last.with(|last| Drawing::of(last.as_ref())));
    let marks = BehaviourMarks::new(state);
    marks.follow(viewer);

    Effect::new(move |_| {
        let Some(Drawing { xml, flagged }) = drawing.get() else {
            return;
        };
        let Some(element) = container.get() else {
            return;
        };
        let current = match viewer.get_value() {
            Some(current) => current,
            None => match create_viewer(&element, state, double_click) {
                Ok(created) => {
                    viewer.set_value(Some(created.clone()));
                    created
                }
                Err(message) => {
                    error.set(Some(message));
                    return;
                }
            },
        };

        generation.update_value(|count| *count += 1);
        let this_import = generation.get_value();
        let fit = !shown.get_untracked() || state.fit_diagram.get_value();
        state.fit_diagram.set_value(false);
        marks.importing.set_value(true);
        spawn_local(async move {
            let result = current.show(&xml, &flagged, PROBLEM_MARKER, fit).await;
            // A newer import supersedes this one (or the pane is gone).
            if generation.try_get_value() != Some(this_import) {
                return;
            }
            marks.imported(&current, result.is_ok());
            match result {
                Ok(()) => {
                    shown.set(true);
                    error.set(None);
                }
                Err(message) => error.set(Some(message)),
            }
        });
    });

    on_cleanup(move || {
        if let Some(Some(current)) = viewer.try_get_value() {
            current.dispose();
        }
    });

    let on_viewer = move |action: fn(&Viewer)| {
        viewer.with_value(|current| {
            if let Some(current) = current {
                action(current);
            }
        });
    };

    view! {
        <div class="canvas" node_ref=container></div>
        <div class="zoom-controls" role="group" aria-label="Zoom">
            <button
                class="button"
                title="Zoom in"
                aria-label="Zoom in"
                disabled=move || !shown.get()
                on:click=move |_| on_viewer(Viewer::zoom_in)
            >
                "+"
            </button>
            <button
                class="button"
                title="Zoom out"
                aria-label="Zoom out"
                disabled=move || !shown.get()
                on:click=move |_| on_viewer(Viewer::zoom_out)
            >
                "−"
            </button>
            <button
                class="button"
                title="Fit the diagram into the pane"
                aria-label="Fit the diagram into the pane"
                disabled=move || !shown.get()
                on:click=move |_| on_viewer(Viewer::fit)
            >
                "Fit"
            </button>
        </div>
        <Show when=move || !shown.get() && error.with(Option::is_none)>
            <p class="overlay">"Waiting for the first model…"</p>
        </Show>
        {move || error.get().map(|message| view! {
            <p class="overlay error">"Cannot show the diagram: " {message}</p>
        })}
    }
}
