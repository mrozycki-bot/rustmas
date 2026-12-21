//! The yellow title tab on top of a window, after BeOS: the window's name, and a close box for
//! windows that can close. The window itself carries its accessible name (`aria-label` or a
//! heading), so the title is only drawn.

use web_sys::MouseEvent;
use yew::{Callback, Html, html};

/// A tab titled `title`, with a close box when `close` gives its action and its label.
pub fn tab(title: &'static str, close: Option<(Callback<MouseEvent>, &'static str)>) -> Html {
    html! {
        <div class="win-tab">
            if let Some((onclick, label)) = close {
                <button type="button" class="close-box" aria-label={label} title={label}
                    {onclick}></button>
            }
            <span class="win-title" aria-hidden="true">{ title }</span>
        </div>
    }
}

/// The tab of a panel that is drawn as a window on a desktop only (on a phone it sits in the
/// controls sheet, which has its own).
pub fn panel_tab(title: &'static str) -> Html {
    html! { <div class="desktop-only">{ tab(title, None) }</div> }
}
