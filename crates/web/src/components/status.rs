//! The panel below the editor: syntax, Prolog status and findings.

use bpmn_engine::{Behaviour, Outcome, Rendering};
use leptos::prelude::*;

use super::editor::reveal;
use crate::app::{Analysis, AppState, EngineState, LastRender, Notice, TIMEOUT_MS};

#[component]
pub(crate) fn Status() -> impl IntoView {
    view! {
        <div class="status" aria-live="polite">
            <SyntaxLine />
            <EngineLine />
            <Findings />
        </div>
    }
}

#[component]
fn SyntaxLine() -> impl IntoView {
    let state = expect_context::<AppState>();
    move || {
        state.syntax.with(|report| match &report.result {
            Ok(summary) => {
                let model = (!summary.defines_model).then(|| {
                    view! {
                        <p class="line warn">"model/1 is not defined, so there is nothing to draw."</p>
                    }
                });
                let clauses = match summary.clauses {
                    1 => "1 clause".to_owned(),
                    n => format!("{n} clauses"),
                };
                view! {
                    <p class="line ok">
                        "✓ Syntax OK · " {clauses} " · checked in " {millis(report.millis)}
                    </p>
                    {model}
                }
                .into_any()
            }
            Err(error) => {
                let position = error.position;
                view! {
                    <button
                        class="line error jump"
                        title="Show in editor"
                        on:click=move |_| reveal(state.editor, position.line, position.column)
                    >
                        "✗ " {error.to_string()}
                    </button>
                }
                .into_any()
            }
        })
    }
}

#[component]
fn EngineLine() -> impl IntoView {
    let state = expect_context::<AppState>();
    move || {
        let notice = state.notice.get();
        let stale = (state.syntax.with(|report| report.result.is_err()) || notice.is_some())
            && state.last.with(Option::is_some);
        let stale = stale.then(|| {
            view! {
                <p class="line muted">"Diagram and findings are from the last successful run."</p>
            }
        });
        let engine = match state.engine.get() {
            EngineState::Starting => "⏳ Starting Prolog…".to_owned(),
            EngineState::Busy => "⏳ Prolog is running…".to_owned(),
            EngineState::Unavailable => "✗ Prolog is unavailable".to_owned(),
            EngineState::Ready => {
                let took = state
                    .last
                    .with(|last| last.as_ref().map(|last| last.millis));
                match (&notice, took) {
                    (None, Some(ms)) => format!("✓ Prolog finished in {}", millis(ms)),
                    _ => "✓ Prolog is ready".to_owned(),
                }
            }
        };
        let notice = notice.map(|notice| {
            let text = match notice {
                Notice::TimedOut => format!(
                    "⚠ Prolog did not answer within {} s and was restarted.",
                    TIMEOUT_MS / 1000
                ),
                Notice::Crashed(message) => {
                    format!("⚠ Prolog crashed and was restarted: {message}")
                }
                Notice::Unavailable(message) => {
                    format!("✗ Prolog could not start (reload to retry): {message}")
                }
            };
            view! { <p class="line error">{text}</p> }
        });
        view! {
            <p class="line">{engine}</p>
            {notice}
            {stale}
        }
    }
}

#[component]
fn Findings() -> impl IntoView {
    let state = expect_context::<AppState>();
    move || {
        state.last.with(|last| {
            let Some(LastRender {
                result, analysis, ..
            }) = last
            else {
                return ().into_any();
            };
            let rendering = match result {
                Ok(rendering) => rendering,
                Err(message) => {
                    return view! { <p class="line error">"Engine error: " {message.clone()}</p> }
                        .into_any();
                }
            };
            let Rendering {
                outcome,
                diagnostics,
                output,
            } = rendering;

            let rendered = matches!(outcome, Outcome::Rendered { .. });
            let outcome = match outcome {
                Outcome::Rendered { problems, .. } if problems.is_empty() => {
                    view! { <p class="line ok">"✓ bpmn_check/2 found no problems"</p> }.into_any()
                }
                Outcome::Rendered { problems, .. } => view! {
                    <p class="line warn">"bpmn_check/2 found " {problems.len()} " problem(s):"</p>
                    <ul class="findings">
                        {problems.iter().map(|problem| view! { <li>{problem.to_string()}</li> }).collect_view()}
                    </ul>
                }
                .into_any(),
                Outcome::NoModel => view! { <p class="line warn">"No model/1 to render."</p> }.into_any(),
                Outcome::Failed { message } => {
                    view! { <p class="line error">"model/1: " {message.clone()}</p> }.into_any()
                }
            };

            let diagnostics = (!diagnostics.is_empty()).then(|| {
                let items = diagnostics
                    .iter()
                    .map(|diagnostic| {
                        let line = diagnostic.line;
                        view! {
                            <li>
                                <button
                                    class="jump"
                                    title="Show in editor"
                                    on:click=move |_| reveal(state.editor, line, 1)
                                >
                                    {diagnostic.to_string()}
                                </button>
                            </li>
                        }
                    })
                    .collect_view();
                view! {
                    <p class="line warn">"Not loaded:"</p>
                    <ul class="findings">{items}</ul>
                }
            });

            let output = (!output.is_empty()).then(|| {
                view! {
                    <details class="output" open>
                        <summary>"Output"</summary>
                        <pre>{output.clone()}</pre>
                    </details>
                }
            });

            let behaviour = rendered.then(|| behaviour(analysis));

            view! { {outcome} {behaviour} {diagnostics} {output} }.into_any()
        })
    }
}

/// The result of the behavioural analysis of a rendered model.
fn behaviour(analysis: &Analysis) -> AnyView {
    match analysis {
        Analysis::Running => {
            view! { <p class="line muted behaviour">"⏳ Checking how the model behaves…"</p> }
                .into_any()
        }
        Analysis::Interrupted => view! {
            <p class="line warn behaviour">"The behaviour was not checked: Prolog was restarted."</p>
        }
        .into_any(),
        Analysis::Done { result: Err(message), .. } => view! {
            <p class="line error behaviour">"Behaviour check failed: " {message.clone()}</p>
        }
        .into_any(),
        Analysis::Done { result: Ok(None), .. } => ().into_any(),
        Analysis::Done {
            result: Ok(Some(behaviour)),
            millis: ms,
        } => findings(behaviour, *ms),
    }
}

fn findings(behaviour: &Behaviour, ms: f64) -> AnyView {
    let checked = format!("{} states checked in {}", behaviour.states, millis(ms));
    let (class, headline) = if behaviour.truncated {
        (
            "line warn behaviour",
            format!(
                "⚠ Soundness undecided: the model has more states than the analysis explores \
                 ({checked})"
            ),
        )
    } else if behaviour.sound {
        (
            "line ok behaviour",
            format!("✓ Sound: every run can end properly ({checked})"),
        )
    } else {
        ("line warn behaviour", format!("✗ Not sound ({checked}):"))
    };
    let list = |items: Vec<String>| {
        (!items.is_empty()).then(|| {
            view! {
                <ul class="findings behaviour">
                    {items.into_iter().map(|item| view! { <li>{item}</li> }).collect_view()}
                </ul>
            }
        })
    };
    let errors = list(behaviour.errors().map(ToString::to_string).collect());
    let warnings: Vec<_> = behaviour.warnings().map(ToString::to_string).collect();
    let warnings = (!warnings.is_empty()).then(|| {
        view! {
            <p class="line warn behaviour">"Worth a look:"</p>
            {list(warnings)}
        }
    });
    view! {
        <p class=class>{headline}</p>
        {errors}
        {warnings}
    }
    .into_any()
}

fn millis(ms: f64) -> String {
    if ms < 0.1 {
        "< 0.1 ms".to_owned()
    } else if ms < 10.0 {
        format!("{ms:.1} ms")
    } else {
        format!("{ms:.0} ms")
    }
}
