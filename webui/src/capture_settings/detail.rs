//! The page of one capture.

use std::rc::Rc;

use rustmas_webapi_client::{RustmasApiClient, capture::CaptureClientError};
use wasm_bindgen::JsCast;
use web_sys::{HtmlInputElement, HtmlTextAreaElement, InputEvent, KeyboardEvent};
use webapi_model::capture::{
    CaptureDetailsRequest, CaptureKind, CaptureOffset, CaptureRecalculation,
    CaptureRecalculationSource, CaptureResult, CaptureSessionStatus, CaptureSessionSummary,
    CaptureSource, CaptureView, MAX_CAPTURE_DESCRIPTION_LENGTH, MAX_CAPTURE_NAME_LENGTH,
};
use yew::{Callback, Html, Properties, TargetCast, UseReducerHandle, UseStateHandle, html};
use yew_router::prelude::{Navigator, use_navigator};

use super::{
    Ask, CaptureApi, Changes, apply_button, ask, is_active, is_damaged, is_recalculating,
    plot::{self, Plot, Point, Side},
    review::has_pictures,
    texts, use_capture_api, use_captures, use_changes,
};
use crate::{
    Route,
    i18n::{Translator, use_t},
    icons,
    settings::route_link,
    state::AppState,
};

#[derive(Properties, PartialEq)]
pub struct CapturePageProps {
    pub id: String,
    pub state: UseReducerHandle<AppState>,
}

/// What the list doesn't have.
#[derive(Clone, PartialEq)]
struct Details {
    status: CaptureSessionStatus,
    /// The positions, or why there are none.
    result: Result<CaptureResult, String>,
}

async fn load(api: CaptureApi, id: String) -> Result<Details, CaptureClientError> {
    let status = api.session_status(&id).await?;
    let result = api.result(&id).await.map_err(|e| match e {
        CaptureClientError::Api { message, .. } => message,
        e => e.to_string(),
    });
    Ok(Details { status, result })
}

/// The question which is being asked on the page.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Asking {
    DeletePictures,
    Delete,
}

#[yew::function_component(CapturePage)]
pub fn capture_page(props: &CapturePageProps) -> Html {
    let t = use_t();
    let api = use_capture_api();
    let navigator = use_navigator().expect("a router");
    let captures = use_captures(props.state.captures, props.state.live);
    let refreshes = yew::use_state(|| 0u32);
    let changes = use_changes({
        let (refresh, refreshes) = (captures.refresh.clone(), refreshes.clone());
        Callback::from(move |()| {
            refresh.emit(());
            refreshes.set(*refreshes + 1);
        })
    });
    let details = yew::use_state(|| None::<Rc<Details>>);
    let problem = yew::use_state(|| None::<String>);
    let in_use = yew::use_state(Vec::<Point>::new);
    let editing = yew::use_state(|| false);
    let asking = yew::use_state(|| None::<Asking>);
    let typed = yew::use_state(|| None::<[String; 3]>);
    let to_save = yew::use_state(|| false);

    let summary = captures.find(&props.id).cloned();

    // One request after another, each with what is in the fields by then, so that going quickly from
    // one field to the next loses nothing.
    let saved = details.as_ref().map(|details| offset_of(&details.status));
    yew::use_effect_with((*to_save, *changes.busy, saved), {
        let (typed, to_save) = (typed.clone(), to_save.clone());
        let (changes, id) = (changes.clone(), props.id.clone());
        move |&(wanted, busy, saved)| {
            let new = typed.as_ref().and_then(parse_all);
            if busy {
                return;
            }
            if new.is_some() && new == saved {
                if wanted {
                    to_save.set(false);
                }
                if !editing_offset() {
                    typed.set(None);
                }
            } else if wanted {
                to_save.set(false);
                if let Some([x, y, z]) = new {
                    changes.run(
                        "error-capture-save",
                        None,
                        async move |api| api.set_offset(&id, CaptureOffset { x, y, z }).await,
                        |_| {},
                    );
                }
            }
        }
    });

    // Never for one which holds the lights: see the module. Not for every step of a recalculation
    // either, which changes nothing else.
    let version = summary
        .clone()
        .filter(|summary| !is_active(summary) && !is_damaged(summary))
        .map(|mut summary| {
            if let Some(CaptureRecalculation::Running { done, .. }) = &mut summary.recalculation {
                *done = 0;
            }
            summary
        });
    yew::use_effect_with((version, props.state.captures, *refreshes), {
        let (details, problem) = (details.clone(), problem.clone());
        move |(version, ..)| {
            let cancel = version.as_ref().map(|version| {
                ask(load(api, version.id.clone()), move |answer| match answer {
                    Ok(answer) => {
                        problem.set(None);
                        details.set(Some(Rc::new(answer)));
                    }
                    Err(e) => problem.set(Some(e.to_string())),
                })
            });
            move || {
                if let Some(cancel) = cancel {
                    cancel();
                }
            }
        }
    });

    let points_api = yew::use_context::<RustmasApiClient>().expect("an API client");
    // Without the shared state nothing tells which ones are in use, except the list.
    let applied = summary.as_ref().map(|summary| summary.usage);
    yew::use_effect_with((props.state.points.clone(), applied), {
        let in_use = in_use.clone();
        move |_| {
            ask(
                async move { points_api.get_points().await },
                move |answer| {
                    // The page works without them.
                    if let Ok(points) = answer {
                        let points = points.into_iter();
                        in_use.set(
                            points
                                .map(|(x, y, z)| (x.into(), y.into(), z.into()))
                                .collect(),
                        );
                    }
                },
            )
        }
    });

    let back = |children: Html| {
        let to = Route::Settings {
            section: "captures".into(),
        };
        route_link(&navigator, to, "btn ico plain", false, children)
    };
    let back = back(html! {
        <>{ icons::chevron_left() }<span class="sr-only">{ t.t("capture-back") }</span></>
    });

    let Some(summary) = summary else {
        let text = match (&captures.list, &captures.problem) {
            (Some(_), _) => t.t("capture-unknown"),
            (None, Some(problem)) => format!("{}: {problem}", t.t("error-captures-load")),
            (None, None) => t.t("loading"),
        };
        return html! {
            <>
                <div class="back-row">{ back }<h3>{ t.t("captures-title") }</h3></div>
                <p class="note" role="status">{ text }</p>
            </>
        };
    };

    let details = (*details)
        .clone()
        .filter(|_| !is_active(&summary) && !is_damaged(&summary));
    let changeable = !summary.archived && !is_active(&summary) && !is_recalculating(&summary);
    let page = Page {
        t: t.clone(),
        changeable,
        editable: changeable && !*changes.busy,
        summary,
        changes,
        asking,
        details,
    };
    let title = texts::title(&t, &page.summary);
    let offset = page.offset_card(&navigator, &typed, &to_save);
    let deleted = {
        let navigator = navigator.clone();
        Callback::from(move |()| {
            navigator.push(&Route::Settings {
                section: "captures".into(),
            });
        })
    };

    html! {
        <>
            <div class="back-row">
                { back }
                <h3>{ title }</h3>
                { texts::marks(&t, &page.summary) }
                if !*editing && page.details.is_some() {
                    <button type="button" class="btn" disabled={!page.editable} onclick={{
                        let editing = editing.clone();
                        Callback::from(move |_| editing.set(true))
                    }}>{ t.t("capture-edit") }</button>
                }
            </div>
            if *editing {
                { page.details_form(&editing) }
            } else {
                <div>
                    <p class="note tight">{ texts::meta(&t, &page.summary) }</p>
                    if let Some(description) = &page.summary.description {
                        <p class="note tight description">{ description }</p>
                    }
                </div>
            }
            if is_active(&page.summary) {
                <p class="note tight" role="status">{ t.t("capture-active-hint") }</p>
            }
            if let Some(problem) = &page.summary.problem {
                <p class="note tight" role="alert">{ problem }</p>
            }
            if let Some(problem) = &*problem {
                <p class="note tight" role="alert">
                    { format!("{}: {problem}", t.t("error-capture-load")) }
                </p>
            }
            <div class="two">
                { page.positions_card(&typed, &in_use, apply_button(&page.changes, &page.summary, &captures)) }
                { page.views_card(&navigator) }
                { offset }
                { page.calculation_card() }
                { page.storage_card(deleted) }
            </div>
        </>
    }
}

/// What the cards of the page share.
struct Page {
    t: Translator,
    summary: CaptureSessionSummary,
    /// `None` until loaded, and for one which holds the lights or is damaged.
    details: Option<Rc<Details>>,
    changes: Changes,
    asking: UseStateHandle<Option<Asking>>,
    /// Whether the backend would accept changes.
    changeable: bool,
    /// The same, and no request is on its way.
    editable: bool,
}

fn offset_of(status: &CaptureSessionStatus) -> [f64; 3] {
    let CaptureOffset { x, y, z } = status.offset;
    [x, y, z]
}

/// Whether one of the fields has the focus.
fn editing_offset() -> bool {
    web_sys::window()
        .and_then(|window| window.document()?.active_element())
        .is_some_and(|element| matches!(element.closest(".offset"), Ok(Some(_))))
}

/// A number as people write it, with a comma in many languages.
fn parse(text: &str) -> Option<f64> {
    let number: f64 = match text.trim() {
        "" => 0.0,
        text => text.replace(',', ".").parse().ok()?,
    };
    // As the backend limits it.
    (number.abs() <= 1000.0).then_some(number)
}

fn parse_all(typed: &[String; 3]) -> Option<[f64; 3]> {
    let [x, y, z] = typed;
    Some([parse(x)?, parse(y)?, parse(z)?])
}

impl Page {
    fn positions_card(
        &self,
        typed: &Option<[String; 3]>,
        in_use: &[Point],
        apply: Option<Html>,
    ) -> Html {
        let t = &self.t;
        let Some(details) = &self.details else {
            return html! {};
        };
        let result = match &details.result {
            Ok(result) => result,
            Err(_) if !self.summary.complete => {
                return html! {
                    <section class="card wide">
                        <h4>{ t.t("capture-positions") }</h4>
                        <span>{ t.t("capture-positions-incomplete") }</span>
                    </section>
                };
            }
            Err(problem) => {
                return html! {
                    <section class="card wide">
                        <h4>{ t.t("capture-positions") }</h4>
                        <span role="alert">{ problem }</span>
                    </section>
                };
            }
        };

        // The result has the saved offset, and the preview the one being typed.
        let saved = offset_of(&details.status);
        let wanted = typed.as_ref().and_then(parse_all).unwrap_or(saved);
        let [dx, dy, dz] = [0, 1, 2].map(|axis| saved[axis] - wanted[axis]);
        let points: Vec<Point> = result
            .points
            .iter()
            .map(|point| match plot::has_position(point) {
                true => (point.0 + dx, point.1 + dy, point.2 + dz),
                false => *point,
            })
            .collect();
        let positioned = result
            .points
            .iter()
            .filter(|p| plot::has_position(p))
            .count();
        // Only one of them is drawn if they are the same.
        let shows_in_use = !self.summary.usage.is_in_use()
            || self.summary.usage == webapi_model::capture::CaptureUsage::InUseChanged
            || wanted != saved;
        let in_use = if shows_in_use {
            in_use.to_vec()
        } else {
            Vec::new()
        };
        // By the saved ones, so that typing moves the dots and doesn't zoom.
        let scale = plot::scale(&result.points).min(plot::scale(&in_use));
        let sides: &[(Side, &str)] = match self.summary.kind {
            Some(CaptureKind::TwoD) if self.summary.source == CaptureSource::Captured => {
                &[(Side::Front, "capture-from-front")]
            }
            _ => &[
                (Side::Front, "capture-from-front"),
                (Side::Right, "capture-from-right"),
            ],
        };
        let counts = [
            ("count", positioned.into()),
            ("missing", (result.points.len() - positioned).into()),
        ];
        let download = {
            let (changes, id) = (self.changes.clone(), self.summary.id.clone());
            Callback::from(move |_| {
                let requested = id.clone();
                let name = format!("lights-{id}.csv");
                changes.run(
                    "error-capture-download",
                    None,
                    async move |api| api.result_csv(&requested).await,
                    move |csv| save_file(&csv, &name),
                );
            })
        };
        html! {
            <section class="card wide">
                <h4>{ t.t("capture-positions") }</h4>
                <div class="plots">
                    { for sides.iter().map(|&(side, label)| html! {
                        <Plot {side} points={points.clone()} in_use={in_use.clone()} {scale}
                            label={t.t(label)} />
                    }) }
                </div>
                <div class="legend">
                    <span><i class="this"></i>{ t.t("capture-legend-this") }</span>
                    if shows_in_use {
                        <span><i class="in-use"></i>{ t.t("capture-legend-in-use") }</span>
                    }
                    <span><i class="middle"></i>{ t.t("capture-legend-middle") }</span>
                    <span>{ t.t_args("capture-positions-count", &counts) }</span>
                </div>
                <div class="row">
                    { apply }
                    <button type="button" class="btn" disabled={*self.changes.busy} onclick={download}>
                        { t.t("capture-download") }
                    </button>
                </div>
            </section>
        }
    }

    /// The way to a view, unless there is nothing to look at.
    fn view_link(
        &self,
        navigator: &Navigator,
        view: CaptureView,
        trunk: bool,
        text: Html,
    ) -> Option<Html> {
        let status = &self.details.as_ref()?.status;
        has_pictures(status, view).then(|| {
            let route = Route::view(&self.summary.id, view, trunk);
            route_link(navigator, route, "btn", false, text)
        })
    }

    fn views_card(&self, navigator: &Navigator) -> Html {
        let t = &self.t;
        let Some(details) = &self.details else {
            return html! {};
        };
        if details.status.source == CaptureSource::Imported {
            return html! {};
        }
        html! {
            <section class="card">
                <h4>{ t.t("capture-views") }</h4>
                <div>
                    { for details.status.views.iter().map(|view| html! {
                        <div class="view-row" key={view.view.name()}>
                            <b>{ texts::view(t, view.view) }</b>
                            <span class="n">
                                if let Some(attempt) = &view.completed {
                                    if let Some(problem) = &attempt.problem {
                                        { problem }
                                    } else {
                                        { t.t_args("capture-view-counts", &[
                                            ("found", attempt.detected.unwrap_or_default().into()),
                                            ("rejected", attempt.rejected.into()),
                                        ]) }
                                    }
                                    if attempt.to_check > 0 {
                                        <strong class="check">
                                            { t.t_args("capture-to-check",
                                                &[("count", attempt.to_check.into())]) }
                                        </strong>
                                    }
                                } else {
                                    { t.t("capture-view-missing") }
                                }
                            </span>
                            { self.view_link(navigator, view.view, false, html! {
                                <>
                                    { t.t("capture-review") }
                                    <span class="sr-only">{ format!(" {}", texts::view(t, view.view)) }</span>
                                </>
                            }) }
                        </div>
                    }) }
                </div>
            </section>
        }
    }

    fn offset_card(
        &self,
        navigator: &Navigator,
        typed: &UseStateHandle<Option<[String; 3]>>,
        to_save: &UseStateHandle<bool>,
    ) -> Html {
        let t = &self.t;
        let Some((details, result)) = self
            .details
            .as_ref()
            .and_then(|details| Some((details, details.result.as_ref().ok()?)))
        else {
            return html! {};
        };
        let saved = offset_of(&details.status);
        let shown = (**typed)
            .clone()
            .unwrap_or_else(|| saved.map(|value| value.to_string()));

        let save = {
            let (typed, to_save) = (typed.clone(), to_save.clone());
            Callback::from(move |()| match typed.as_ref().map(parse_all) {
                Some(Some(new)) if new == saved => typed.set(None),
                Some(Some(_)) => to_save.set(true),
                // The field says that it is wrong, and keeps what was typed.
                Some(None) | None => {}
            })
        };
        let field = |axis: usize, name: &'static str| {
            let oninput = {
                let (typed, shown) = (typed.clone(), shown.clone());
                Callback::from(move |e: InputEvent| {
                    let input: HtmlInputElement = e.target_unchecked_into();
                    let mut new = shown.clone();
                    new[axis] = input.value();
                    typed.set(Some(new));
                })
            };
            let onkeydown = {
                let (save, typed) = (save.clone(), typed.clone());
                Callback::from(move |e: KeyboardEvent| match e.key().as_str() {
                    "Enter" => save.emit(()),
                    "Escape" => typed.set(None),
                    _ => {}
                })
            };
            let invalid = parse(&shown[axis]).is_none();
            html! {
                <label>
                    { name }
                    <input class="field" type="text" inputmode="decimal" value={shown[axis].clone()}
                        aria-invalid={invalid.to_string()} disabled={!self.changeable}
                        {oninput} {onkeydown} onblur={save.reform(|_| ())} />
                </label>
            }
        };
        let invalid = parse_all(&shown).is_none();
        let views = details.status.kind.views().iter();
        let mark_trunk = views.copied().find_map(|view| {
            let text = html! { { t.t("capture-mark-trunk") } };
            self.view_link(navigator, view, true, text)
        });
        let trunk = |marked: bool| match marked {
            true => t.t("capture-middle-trunk"),
            false => t.t("capture-middle-lights"),
        };
        let captured_3d = self.summary.source == CaptureSource::Captured
            && self.summary.kind == Some(CaptureKind::ThreeD);
        html! {
            <section class="card">
                <h4>{ t.t("capture-middle") }</h4>
                if captured_3d {
                    <span>
                        { format!("{} {}", t.t("capture-middle-x"), trunk(result.trunk.x)) }<br />
                        { format!("{} {}", t.t("capture-middle-z"), trunk(result.trunk.z)) }
                    </span>
                    { mark_trunk }
                }
                <span class="control-name">{ t.t("capture-offset") }</span>
                <div class="offset">
                    { field(0, "x") }{ field(1, "y") }{ field(2, "z") }
                </div>
                if invalid {
                    <span class="check" role="alert">{ t.t("capture-offset-invalid") }</span>
                }
                <span class="control-desc">{ t.t("capture-offset-hint") }</span>
            </section>
        }
    }

    /// See the table in the design of this page: what can be calculated again depends on what is old
    /// and whether there are pictures.
    fn calculation_card(&self) -> Html {
        let t = &self.t;
        if self.summary.source == CaptureSource::Imported || is_damaged(&self.summary) {
            return html! {};
        }
        let recalculate = |from: CaptureRecalculationSource| {
            let (changes, id) = (self.changes.clone(), self.summary.id.clone());
            Callback::from(move |_| {
                let id = id.clone();
                let done = match from {
                    CaptureRecalculationSource::Detections => Some("done-capture-recalculate"),
                    CaptureRecalculationSource::Pictures => None,
                };
                changes.run(
                    "error-capture-recalculate",
                    done,
                    async move |api| api.recalculate(&id, from).await,
                    |_| {},
                );
            })
        };
        let button = |label: &str, class: &'static str, from| {
            html! {
                <button type="button" {class} disabled={!self.editable} onclick={recalculate(from)}>
                    { t.t(label) }
                </button>
            }
        };
        let from_detections = CaptureRecalculationSource::Detections;

        let content = if let Some(CaptureRecalculation::Running { done, total }) =
            &self.summary.recalculation
        {
            let cancel = {
                let (changes, id) = (self.changes.clone(), self.summary.id.clone());
                Callback::from(move |_| {
                    let id = id.clone();
                    changes.run(
                        "error-capture-cancel",
                        None,
                        async move |api| api.cancel_recalculation(&id).await,
                        |_| {},
                    );
                })
            };
            let percent = texts::percent(*done, *total);
            let counts = [("done", (*done).into()), ("total", (*total).into())];
            let label = t.t_args("capture-calculation-progress", &counts);
            html! {
                <>
                    <span>{ label.clone() }</span>
                    <div class="progress" role="progressbar" aria-label={label} aria-valuemin="0"
                        aria-valuemax="100" aria-valuenow={percent.to_string()}>
                        <div style={format!("width: {percent}%")}></div>
                    </div>
                    <button type="button" class="btn" disabled={*self.changes.busy} onclick={cancel}>
                        { t.t("capture-calculation-cancel") }
                    </button>
                </>
            }
        } else {
            let Some(details) = self.details.as_ref().filter(|_| self.summary.complete) else {
                return html! {};
            };
            let outdated = details.status.outdated;
            // Only the pictures of the views in question matter.
            let from_pictures = details
                .status
                .views
                .iter()
                .filter_map(|view| view.completed.as_ref())
                .any(|attempt| attempt.outdated && attempt.pictures);
            if from_pictures {
                html! {
                    <>
                        <span>{ t.t("capture-calculation-pictures") }</span>
                        { button("capture-recalculate-pictures", "btn", CaptureRecalculationSource::Pictures) }
                        if outdated.positions {
                            { button("capture-recalculate-positions", "btn plain", from_detections) }
                        }
                    </>
                }
            } else if outdated.positions {
                html! {
                    <>
                        <span>{ t.t("capture-calculation-detections") }</span>
                        { button("capture-recalculate-detections", "btn", from_detections) }
                    </>
                }
            } else if outdated.detections {
                html! { <span>{ t.t("capture-calculation-no-pictures") }</span> }
            } else {
                html! { <span>{ t.t("capture-calculation-latest") }</span> }
            }
        };
        html! {
            <section class="card">
                <h4>{ t.t("capture-calculation") }</h4>
                if let Some(CaptureRecalculation::Failed { reason }) = &self.summary.recalculation {
                    <span class="check" role="alert">
                        { t.t_args("capture-calculation-failed", &[("reason", reason.as_str().into())]) }
                    </span>
                }
                { content }
            </section>
        }
    }

    fn storage_card(&self, deleted: Callback<()>) -> Html {
        let t = &self.t;
        let summary = &self.summary;
        let size = texts::size(t, summary.size_bytes);
        let size = [("size", size.as_str().into())];
        let captured = summary.source == CaptureSource::Captured;
        let ask = |what: Asking| {
            let asking = self.asking.clone();
            Callback::from(move |_| asking.set(Some(what)))
        };
        let answered = |change: Callback<()>| {
            let asking = self.asking.clone();
            Callback::from(move |yes| {
                if yes {
                    change.emit(());
                }
                asking.set(None);
            })
        };

        let pictures = if !summary.complete || !captured {
            html! {}
        } else if !summary.pictures {
            html! { <span>{ t.t("capture-storage-no-pictures") }</span> }
        } else {
            let delete = {
                let (changes, id) = (self.changes.clone(), summary.id.clone());
                Callback::from(move |()| {
                    let id = id.clone();
                    changes.run(
                        "error-capture-delete-pictures",
                        Some("done-capture-delete-pictures"),
                        async move |api| api.delete_pictures(&id).await,
                        |_| {},
                    );
                })
            };
            html! {
                <>
                    <span>{ t.t_args("capture-storage-pictures", &size) }</span>
                    if *self.asking == Some(Asking::DeletePictures) {
                        <Ask question={t.t_args("capture-delete-pictures-question", &size)}
                            confirm={t.t("capture-delete-pictures")} keep={t.t("installed-keep")}
                            disabled={!self.editable} on_answer={answered(delete)} />
                    } else {
                        <button type="button" class="btn" disabled={!self.editable}
                            onclick={ask(Asking::DeletePictures)}>
                            { t.t("capture-delete-pictures-ask") }
                        </button>
                    }
                </>
            }
        };

        let in_use = summary.usage.is_in_use();
        let archive = {
            let (changes, id) = (self.changes.clone(), summary.id.clone());
            let archived = !summary.archived;
            Callback::from(move |_| {
                let id = id.clone();
                changes.run(
                    "error-capture-archive",
                    None,
                    async move |api| api.set_archived(&id, archived).await,
                    |_| {},
                );
            })
        };
        let delete = {
            let (changes, id) = (self.changes.clone(), summary.id.clone());
            Callback::from(move |()| {
                let (id, deleted) = (id.clone(), deleted.clone());
                changes.run(
                    "error-capture-delete",
                    Some("done-capture-delete"),
                    async move |api| api.delete_session(&id).await,
                    move |()| deleted.emit(()),
                );
            })
        };
        let question = if is_active(summary) {
            t.t_args("capture-delete-active-question", &size)
        } else if !captured {
            t.t("capture-delete-imported-question")
        } else {
            t.t_args("capture-delete-question", &size)
        };
        let busy = *self.changes.busy;
        html! {
            <section class="card">
                <h4>{ t.t("capture-storage") }</h4>
                { pictures }
                if *self.asking == Some(Asking::Delete) && !in_use {
                    <Ask {question} confirm={t.t("capture-delete")} keep={t.t("installed-keep")}
                        disabled={busy} on_answer={answered(delete)} />
                } else {
                    <div class="row">
                        if !is_damaged(summary) {
                            <button type="button" class="btn" onclick={archive}
                                disabled={busy || in_use || is_active(summary) || is_recalculating(summary)}>
                                { t.t(if summary.archived { "capture-unarchive" } else { "capture-archive" }) }
                            </button>
                        }
                        <button type="button" class="btn danger" disabled={busy || in_use}
                            onclick={ask(Asking::Delete)}>{ t.t("capture-delete-ask") }</button>
                    </div>
                }
                if in_use {
                    <span class="control-desc">{ t.t("capture-storage-in-use") }</span>
                } else if summary.archived {
                    <span class="control-desc">{ t.t("capture-storage-archived") }</span>
                }
            </section>
        }
    }

    fn details_form(&self, editing: &UseStateHandle<bool>) -> Html {
        let t = &self.t;
        let onsubmit = {
            let (changes, id) = (self.changes.clone(), self.summary.id.clone());
            let editing = editing.clone();
            Callback::from(move |e: yew::SubmitEvent| {
                e.prevent_default();
                let Some(form) = e.target_dyn_into::<web_sys::HtmlFormElement>() else {
                    return;
                };
                let value = |name: &str| {
                    let field = form.elements().named_item(name)?;
                    let value = match field.dyn_into::<HtmlInputElement>() {
                        Ok(input) => input.value(),
                        Err(field) => field.dyn_into::<HtmlTextAreaElement>().ok()?.value(),
                    };
                    let value = value.trim().to_owned();
                    (!value.is_empty()).then_some(value)
                };
                let request = CaptureDetailsRequest {
                    name: Some(value("name")),
                    description: Some(value("description")),
                };
                let (id, editing) = (id.clone(), editing.clone());
                changes.run(
                    "error-capture-save",
                    None,
                    async move |api| api.set_details(&id, &request).await,
                    move |_| editing.set(false),
                );
            })
        };
        let cancel = {
            let editing = editing.clone();
            Callback::from(move |_| editing.set(false))
        };
        html! {
            <form class="card" {onsubmit}>
                <label>
                    <span class="control-name">{ t.t("capture-name") }</span>
                    <input class="field" type="text" name="name" autocomplete="off"
                        maxlength={MAX_CAPTURE_NAME_LENGTH.to_string()}
                        placeholder={texts::title(t, &CaptureSessionSummary { name: None, ..self.summary.clone() })}
                        value={self.summary.name.clone().unwrap_or_default()} />
                </label>
                <label>
                    <span class="control-name">{ t.t("capture-description") }</span>
                    <textarea class="field" name="description" rows="3"
                        maxlength={MAX_CAPTURE_DESCRIPTION_LENGTH.to_string()}
                        value={self.summary.description.clone().unwrap_or_default()} />
                </label>
                <div class="row">
                    <button type="submit" class="btn gold" disabled={!self.editable}>
                        { t.t("capture-save") }
                    </button>
                    <button type="button" class="btn plain" onclick={cancel}>
                        { t.t("capture-cancel") }
                    </button>
                </div>
            </form>
        }
    }
}

/// Offers a file for download, also if the API has another address than the page.
fn save_file(content: &[u8], name: &str) {
    let save = || -> Result<(), wasm_bindgen::JsValue> {
        let bytes = js_sys::Array::of1(&js_sys::Uint8Array::from(content));
        let options = web_sys::BlobPropertyBag::new();
        options.set_type("text/csv");
        let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&bytes, &options)?;
        let url = web_sys::Url::create_object_url_with_blob(&blob)?;
        let document = web_sys::window().and_then(|w| w.document());
        let link = document
            .ok_or("no document")?
            .create_element("a")?
            .dyn_into::<web_sys::HtmlAnchorElement>()?;
        link.set_href(&url);
        link.set_download(name);
        link.click();
        // Not at once, as the download may not have started.
        gloo_timers::callback::Timeout::new(60_000, move || {
            let _ = web_sys::Url::revoke_object_url(&url);
        })
        .forget();
        Ok(())
    };
    if let Err(e) = save() {
        log::error!("Cannot save {name}: {e:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_as_people_write_them() {
        assert_eq!(parse("0,25"), Some(0.25));
        assert_eq!(parse(" -0.5 "), Some(-0.5));
        assert_eq!(parse(""), Some(0.0));
        for wrong in ["abc", "1.2.3", "1001", "NaN", "inf"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
    }
}
