//! Inline stroke icons (section 4.1 of the redesign plan: never emoji).

use yew::{Html, html};

fn stroke(size: u32, width: &'static str, paths: Html) -> Html {
    html! {
        <svg width={size.to_string()} height={size.to_string()} viewBox="0 0 24 24" fill="none"
            stroke="currentColor" stroke-width={width} stroke-linecap="round"
            stroke-linejoin="round" aria-hidden="true" focusable="false">
            { paths }
        </svg>
    }
}

pub fn star() -> Html {
    html! {
        <svg width="22" height="22" viewBox="0 0 11 11" aria-hidden="true" focusable="false"
            shape-rendering="crispEdges">
            <path d="M5 0h1v3H5zM5 8h1v3H5zM0 5h3v1H0zM8 5h3v1H8zM4 4h3v3H4z" fill="#ffcb00" />
        </svg>
    }
}

pub fn power() -> Html {
    stroke(
        18,
        "2.2",
        html! { <><path d="M12 3v8" /><path d="M6.3 7.3a8 8 0 1 0 11.4 0" /></> },
    )
}

pub fn gear() -> Html {
    stroke(
        18,
        "2",
        html! {
            <>
                <circle cx="12" cy="12" r="3" />
                <path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z" />
            </>
        },
    )
}

pub fn search() -> Html {
    html! {
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#444"
            stroke-width="2.2" stroke-linecap="round" aria-hidden="true" focusable="false">
            <circle cx="11" cy="11" r="7" /><path d="M20 20l-3.5-3.5" />
        </svg>
    }
}

pub fn sliders() -> Html {
    stroke(
        18,
        "2.4",
        html! {
            <>
                <path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12" />
                <circle cx="16" cy="6" r="2" />
                <circle cx="10" cy="12" r="2" />
                <circle cx="18" cy="18" r="2" />
            </>
        },
    )
}

pub fn chevron_left() -> Html {
    stroke(18, "2.4", html! { <path d="M15 6l-6 6 6 6" /> })
}

pub fn rotate() -> Html {
    stroke(
        18,
        "2.2",
        html! { <><path d="M21 12a9 9 0 1 1-3-6.7" /><path d="M21 4v5h-5" /></> },
    )
}

pub fn minus() -> Html {
    stroke(18, "2.4", html! { <path d="M5 12h14" /> })
}

pub fn plus() -> Html {
    stroke(18, "2.4", html! { <path d="M5 12h14M12 5v14" /> })
}

pub fn upload() -> Html {
    html! {
        <svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="#111"
            stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"
            focusable="false">
            <path d="M12 16V4M7 9l5-5 5 5" />
            <path d="M4 16v3a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-3" />
        </svg>
    }
}

pub fn trash() -> Html {
    stroke(
        18,
        "2",
        html! { <path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3" /> },
    )
}

pub fn close() -> Html {
    stroke(16, "2.4", html! { <path d="M6 6l12 12M18 6L6 18" /> })
}

pub fn play() -> Html {
    stroke(
        18,
        "2.4",
        html! { <path d="M7 5l12 7-12 7z" fill="currentColor" /> },
    )
}

pub fn pause() -> Html {
    stroke(18, "4", html! { <path d="M8 5v14M16 5v14" /> })
}

pub fn previous() -> Html {
    stroke(
        18,
        "2.4",
        html! { <path d="M18 5L8 12l10 7zM5 5v14" fill="currentColor" /> },
    )
}

pub fn next() -> Html {
    stroke(
        18,
        "2.4",
        html! { <path d="M6 5l10 7-10 7zM19 5v14" fill="currentColor" /> },
    )
}

pub fn up() -> Html {
    stroke(18, "2.4", html! { <path d="M6 15l6-6 6 6" /> })
}

pub fn down() -> Html {
    stroke(18, "2.4", html! { <path d="M6 9l6 6 6-6" /> })
}
