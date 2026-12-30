//! The playlists panel: the list of playlists, and one playlist with its entries.

use rustmas_webapi_client::{
    Animation, ParameterValue,
    playlists::{Playlist, PlaylistEntry},
};
use wasm_bindgen::JsCast;
use web_sys::{HtmlElement, HtmlInputElement};
use yew::{Callback, Html, Properties, TargetCast, UseReducerHandle, html};

use crate::{
    animations,
    i18n::use_t,
    icons,
    playlist_edits::{change_length, move_entry},
    state::{AppState, Ops, Pick},
    transport::{PlaylistStatus, Transport, duration},
};

/// How long after a click its button gets the focus back.
const REFOCUS_MS: f64 = 3000.0;

#[derive(Properties, PartialEq)]
pub struct PlaylistsPanelProps {
    pub state: UseReducerHandle<AppState>,
    pub ops: Ops,
    pub on_pick: Callback<Pick>,
    /// The tabs on top of the window.
    pub tabs: Html,
    /// Extra classes (`shown` on the phone's tab, `behind` another window on a desktop).
    pub class: String,
}

fn button(label: String, icon: Html, class: &'static str, onclick: Callback<()>) -> Html {
    let onclick = Callback::from(move |_| onclick.emit(()));
    html! {
        <button type="button" class={format!("btn {class}")} aria-label={label.clone()}
            title={label} {onclick}>{ icon }</button>
    }
}

/// The colour of the first colour parameter, to tell apart entries of the same animation.
fn color(entry: &PlaylistEntry) -> Option<String> {
    entry
        .values
        .iter()
        .filter_map(|(id, value)| match value {
            ParameterValue::Color(color) => Some((id, color)),
            _ => None,
        })
        .min_by_key(|(id, _)| *id)
        .map(|(_, color)| color.to_hex_string())
}

#[yew::function_component(PlaylistsPanel)]
pub fn playlists_panel(props: &PlaylistsPanelProps) -> Html {
    let t = use_t();
    let open = yew::use_state(|| None::<u64>);
    // The name of a playlist just created is selected, ready to be replaced.
    let created = yew::use_state(|| None::<u64>);

    let state = &props.state;
    let playlist = open.and_then(|id| state.find_playlist(id));
    let playing = state.playlist.as_ref();

    let status = playing.map(|playlist| {
        html! {
            <div class="phone-transport">
                <span class="small">
                    <PlaylistStatus playlist={playlist.clone()} received={state.playlist_received} />
                </span>
                <Transport ops={props.ops.clone()} paused={playlist.paused} />
            </div>
        }
    });

    let body = if let Some(playlist) = playlist {
        let on_close = {
            let open = open.clone();
            Callback::from(move |()| open.set(None))
        };
        html! {
            <OnePlaylist key={playlist.id} playlist={playlist.clone()} state={state.clone()}
                ops={props.ops.clone()} on_pick={props.on_pick.clone()} {on_close}
                status={status.unwrap_or_default()} created={*created == Some(playlist.id)} />
        }
    } else {
        let row = |playlist: &Playlist| {
            let on = playing.is_some_and(|p| p.playlist_id == playlist.id);
            let count = playlist.entries.len();
            let mut about = if count == 0 {
                t.t("playlist-empty")
            } else {
                let seconds = playlist.entries.iter().map(|e| e.duration_seconds).sum();
                let length = duration(&t, seconds);
                t.t_args(
                    "playlist-about",
                    &[("count", count.into()), ("length", length.into())],
                )
            };
            if playlist.shuffle {
                about += &t.t("playlist-shuffled");
            }
            let id = playlist.id;
            let onclick = {
                let open = open.clone();
                Callback::from(move |_| open.set(Some(id)))
            };
            let playable = !on && playlist.entries.iter().any(|e| e.available);
            let play = {
                let on_pick = props.on_pick.clone();
                Callback::from(move |()| on_pick.emit(Pick::Playlist { id, entry: None }))
            };
            let label = t.t_args("playlist-play-name", &[("name", (&playlist.name).into())]);
            html! {
                <li key={id} class={if on { "pl sel" } else { "pl" }}>
                    <button type="button" class="rowbtn" {onclick}>
                        <span class={if on { "dot on" } else { "dot" }} aria-hidden="true"></span>
                        <span class="t">
                            <b>{ &playlist.name }</b>
                            <span class="small">{ about }</span>
                        </span>
                    </button>
                    if playable {
                        { button(label, icons::play(), "ico", play) }
                    }
                </li>
            }
        };
        let playlists = state.playlists.as_deref();
        let none = playlists.is_some_and(<[_]>::is_empty);
        let list = match playlists {
            None => html! { <p class="note">{ t.t("loading") }</p> },
            Some([]) => html! {
                <div class="empty">
                    <p><b>{ t.t("playlists-none") }</b></p>
                    <p class="small">{ t.t("playlists-none-hint") }</p>
                </div>
            },
            Some(playlists) => html! {
                <ul class="pl-list" role="list">{ for playlists.iter().map(row) }</ul>
            },
        };
        let create = {
            let ops = props.ops.clone();
            let name = t.t("playlist-new");
            let (open, created) = (open.clone(), created.clone());
            Callback::from(move |_| {
                let (open, created) = (open.clone(), created.clone());
                let show = Callback::from(move |id| {
                    created.set(Some(id));
                    open.set(Some(id));
                });
                ops.create_playlist(name.clone(), show);
            })
        };
        html! {
            <>
                { status }
                <div class="scroll">{ list }</div>
                <div class="pl-foot">
                    <button type="button" class={if none { "btn gold" } else { "btn" }}
                        onclick={create}>{ icons::plus() }{ t.t("playlist-new") }</button>
                </div>
            </>
        }
    };

    html! {
        <section class={format!("panel anims window {}", props.class)}
            aria-label={t.t("tab-playlists")}>
            { props.tabs.clone() }
            { body }
        </section>
    }
}

#[derive(Properties, PartialEq)]
struct OnePlaylistProps {
    playlist: Playlist,
    state: UseReducerHandle<AppState>,
    ops: Ops,
    on_pick: Callback<Pick>,
    on_close: Callback<()>,
    /// What plays, on a phone.
    status: Html,
    /// It has just been created here.
    created: bool,
}

#[yew::function_component(OnePlaylist)]
fn one_playlist(props: &OnePlaylistProps) -> Html {
    let t = use_t();
    let playlist = &props.playlist;
    let id = playlist.id;
    // The entry whose tools are shown.
    let chosen = yew::use_state(|| None::<u64>);
    let adding = yew::use_state(|| false);
    let deleting = yew::use_state(|| false);
    // The name while it is being typed.
    let draft = yew::use_state(|| None::<String>);
    let name_input = yew::use_node_ref();
    // The button of an entry used last, and when.
    let used = yew::use_mut_ref(|| None::<(HtmlElement, f64)>);

    yew::use_effect_with(props.created, {
        let name_input = name_input.clone();
        move |&created| {
            if created && let Some(input) = name_input.cast::<HtmlInputElement>() {
                input.select();
            }
        }
    });

    // Moving an entry takes the focus away from its buttons.
    yew::use_effect_with(playlist.revision, {
        let used = used.clone();
        move |_| {
            let focused = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.active_element())
                .is_some_and(|e| e.tag_name() != "BODY");
            if !focused
                && let Some((button, at)) = &*used.borrow()
                && js_sys::Date::now() - at < REFOCUS_MS
            {
                let _ = button.focus();
            }
        }
    });

    if *adding {
        let on_close = {
            let adding = adding.clone();
            Callback::from(move |()| adding.set(false))
        };
        let on_add = {
            let ops = props.ops.clone();
            let target = (id, playlist.name.clone());
            Callback::from(move |animation: Animation| {
                ops.add_to_playlist(target.clone(), (animation.id, animation.name), None);
            })
        };
        return html! {
            <AddAnimation playlist={playlist.name.clone()}
                animations={props.state.translated_animations().unwrap_or_default()}
                {on_close} {on_add} />
        };
    }

    let name = html! {
        <input ref={name_input} class="field" aria-label={t.t("playlist-name")} maxlength="100"
            value={draft.as_ref().unwrap_or(&playlist.name).clone()}
            oninput={
                let draft = draft.clone();
                Callback::from(move |e: yew::InputEvent| {
                    draft.set(Some(e.target_unchecked_into::<HtmlInputElement>().value()));
                })
            }
            onchange={
                let (draft, ops) = (draft.clone(), props.ops.clone());
                Callback::from(move |e: yew::Event| {
                    let name = e.target_unchecked_into::<HtmlInputElement>().value();
                    let name = name.trim().to_owned();
                    draft.set(None);
                    // Without a name it keeps the one it has.
                    if !name.is_empty() {
                        ops.edit_playlist(id, move |playlist| playlist.name = name);
                    }
                })
            }
            onkeydown={Callback::from(|e: yew::KeyboardEvent| {
                if e.key() == "Enter" {
                    let _ = e.target_unchecked_into::<HtmlElement>().blur();
                }
            })} />
    };

    let ask_delete = deleting.then(|| {
        let keep = {
            let deleting = deleting.clone();
            Callback::from(move |_| deleting.set(false))
        };
        let delete = {
            let (deleting, ops) = (deleting.clone(), props.ops.clone());
            let name = playlist.name.clone();
            Callback::from(move |_| {
                deleting.set(false);
                ops.delete_playlist(id, name.clone());
            })
        };
        let question = t.t_args(
            "playlist-delete-question",
            &[("name", (&playlist.name).into())],
        );
        html! {
            <div class="prompt" role="alert">
                <span>{ question }</span>
                <div class="actions">
                    <button type="button" class="btn danger" onclick={delete}>
                        { t.t("playlist-delete-confirm") }
                    </button>
                    <button type="button" class="btn plain" onclick={keep}>
                        { t.t("playlist-delete-keep") }
                    </button>
                </div>
            </div>
        }
    });

    let playing = props
        .state
        .playlist
        .as_ref()
        .filter(|p| p.playlist_id == id);
    let row = |(index, entry): (usize, &PlaylistEntry)| {
        let now = playing.is_some_and(|p| p.entry_id == entry.id);
        let expanded = *chosen == Some(entry.id);
        let mut class = "entry".to_owned();
        if now {
            class += " sel";
        }
        if !entry.available {
            class += " broken";
        }
        let entry_id = entry.id;
        let onclick = {
            let chosen = chosen.clone();
            Callback::from(move |_| chosen.set((!expanded).then_some(entry_id)))
        };
        let length = duration(&t, entry.duration_seconds);
        let tools = expanded.then(|| {
            let change = |change: fn(&mut _, u64, bool), argument: bool| {
                let ops = props.ops.clone();
                Callback::from(move |()| {
                    ops.edit_playlist(id, move |playlist| change(playlist, entry_id, argument));
                })
            };
            let play = {
                let on_pick = props.on_pick.clone();
                Callback::from(move |()| {
                    let entry = Some(entry_id);
                    on_pick.emit(Pick::Playlist { id, entry });
                })
            };
            let remove = {
                let ops = props.ops.clone();
                Callback::from(move |()| {
                    ops.edit_playlist(id, move |playlist| {
                        playlist.entries.retain(|e| e.id != Some(entry_id));
                    });
                })
            };
            let remember = {
                let used = used.clone();
                Callback::from(move |e: yew::MouseEvent| {
                    let button = e
                        .target_dyn_into::<web_sys::Element>()
                        .and_then(|e| e.closest("button").ok().flatten())
                        .and_then(|e| e.dyn_into().ok())
                        .map(|button| (button, js_sys::Date::now()));
                    *used.borrow_mut() = button;
                })
            };
            html! {
                <div onclick={remember}>
                    <div class="entry-tools">
                        { button(t.t("entry-shorter"), icons::minus(), "",
                            change(change_length, false)) }
                        <output>{ length.clone() }</output>
                        { button(t.t("entry-longer"), icons::plus(), "",
                            change(change_length, true)) }
                    </div>
                    <div class="entry-tools">
                        if entry.available {
                            { button(t.t("entry-play"), icons::play(), "", play) }
                        }
                        <span class="gap"></span>
                        { button(t.t("entry-up"), icons::up(), "", change(move_entry, false)) }
                        { button(t.t("entry-down"), icons::down(), "", change(move_entry, true)) }
                        { button(t.t("entry-remove"), icons::trash(), "", remove) }
                    </div>
                </div>
            }
        });
        html! {
            <li key={entry.id} {class}>
                <button type="button" class="rowbtn" aria-expanded={expanded.to_string()}
                    aria-current={now.then_some("true")} {onclick}>
                    <span class="num">{ index + 1 }</span>
                    <span class="t">
                        <b>{ props.state.name(&entry.animation_id) }</b>
                        if !entry.available {
                            <span class="small">{ t.t("entry-unavailable") }</span>
                        }
                    </span>
                    if let Some(color) = color(entry) {
                        <span class="dot color" style={format!("background: {color}")}
                            aria-hidden="true"></span>
                    }
                    <span class="len">{ length }</span>
                </button>
                { tools }
            </li>
        }
    };

    let shuffle = {
        let ops = props.ops.clone();
        Callback::from(move |e: yew::Event| {
            let on = e.target_unchecked_into::<HtmlInputElement>().checked();
            ops.edit_playlist(id, move |playlist| playlist.shuffle = on);
        })
    };
    let add = {
        let adding = adding.clone();
        Callback::from(move |_| adding.set(true))
    };
    let play = {
        let on_pick = props.on_pick.clone();
        Callback::from(move |_| on_pick.emit(Pick::Playlist { id, entry: None }))
    };
    let delete = {
        let deleting = deleting.clone();
        Callback::from(move |()| deleting.set(true))
    };
    html! {
        <>
            { props.status.clone() }
            <div class="pl-head">
                { button(t.t("playlists-all"), icons::chevron_left(), "ico plain",
                    props.on_close.clone()) }
                { name }
                { button(t.t("playlist-delete"), icons::trash(), "ico plain", delete) }
            </div>
            { ask_delete }
            <div class="scroll">
                if playlist.entries.is_empty() {
                    <p class="note entries-none">{ t.t("playlist-no-entries") }</p>
                }
                <ul class="entries" role="list">
                    { for playlist.entries.iter().enumerate().map(row) }
                </ul>
                <label class="check-row">
                    <input type="checkbox" checked={playlist.shuffle} onchange={shuffle} />
                    { t.t("playlist-shuffle") }
                </label>
            </div>
            <div class="pl-foot">
                <button type="button" class="btn" onclick={add}>
                    { icons::plus() }{ t.t("playlist-add") }
                </button>
                if playing.is_none() {
                    <button type="button" class="btn gold" onclick={play}
                        disabled={!playlist.entries.iter().any(|e| e.available)}>
                        { icons::play() }{ t.t("playlist-play") }
                    </button>
                }
            </div>
        </>
    }
}

#[derive(Properties, PartialEq)]
struct AddAnimationProps {
    /// The name of the playlist.
    playlist: String,
    animations: Vec<Animation>,
    on_close: Callback<()>,
    on_add: Callback<Animation>,
}

/// All animations, to add some to a playlist.
#[yew::function_component(AddAnimation)]
fn add_animation(props: &AddAnimationProps) -> Html {
    let t = use_t();
    let query = yew::use_state(String::new);
    let rows: Vec<_> = props
        .animations
        .iter()
        .filter(|animation| animations::found(animation, &query))
        .collect();
    let title = t.t_args("playlist-add-to", &[("name", (&props.playlist).into())]);
    let oninput = {
        let query = query.clone();
        Callback::from(move |e: yew::InputEvent| {
            query.set(e.target_unchecked_into::<HtmlInputElement>().value());
        })
    };
    html! {
        <>
            <div class="pl-head">
                { button(t.t("playlist-back"), icons::chevron_left(), "ico plain",
                    props.on_close.clone()) }
                <b>{ title }</b>
            </div>
            <div class="pl-search">
                { animations::search(&t, props.animations.len(), &query, oninput) }
            </div>
            <div class="scroll">
                if rows.is_empty() {
                    <p class="note entries-none">
                        { t.t_args("animations-no-match", &[("query", query.trim().into())]) }
                    </p>
                }
                <ul class="anim-list" role="list">
                    { for rows.into_iter().map(|animation| {
                        let onclick = {
                            let on_add = props.on_add.clone();
                            let animation = animation.clone();
                            Callback::from(move |_| on_add.emit(animation.clone()))
                        };
                        html! {
                            <li key={animation.id.clone()}>
                                <button type="button" class="item" {onclick}>
                                    <span class="name">{ &animation.name }</span>
                                    { icons::plus() }
                                </button>
                            </li>
                        }
                    }) }
                </ul>
            </div>
        </>
    }
}
