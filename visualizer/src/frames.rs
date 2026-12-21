//! Frames from the backend: a websocket at `visualizer/frames/` whose binary messages are the RGB
//! bytes of all lights in index order. The client answers `[1]` for the next frame.

use std::{cell::RefCell, rc::Rc};

use wasm_bindgen::{JsCast, closure::Closure};
use web_sys::{BinaryType, MessageEvent, WebSocket};

/// Copies the colours of a frame into `leds` (three bytes a light). Lights the frame does not
/// cover are turned off; bytes beyond the lights are ignored, and so is an incomplete last
/// triplet.
pub fn decode(frame: &[u8], leds: &mut [u8]) {
    let n = (frame.len() / 3 * 3).min(leds.len());
    leds[..n].copy_from_slice(&frame[..n]);
    leds[n..].fill(0);
}

/// Waits before connecting again after the connection closed.
const RECONNECT_MS: i32 = 2000;

type OnFrame = Box<dyn Fn(&[u8])>;

struct Inner {
    url: String,
    socket: Option<WebSocket>,
    on_frame: OnFrame,
    closed: bool,
    on_message: Option<Closure<dyn Fn(MessageEvent)>>,
    on_close: Option<Closure<dyn Fn()>>,
    retry: Option<(i32, Closure<dyn Fn()>)>,
}

/// The websocket of frames; reconnects when it closes, until dropped.
pub struct Frames(Rc<RefCell<Inner>>);

impl Frames {
    pub fn connect(url: String, on_frame: impl Fn(&[u8]) + 'static) -> Self {
        let inner = Rc::new(RefCell::new(Inner {
            url,
            socket: None,
            on_frame: Box::new(on_frame),
            closed: false,
            on_message: None,
            on_close: None,
            retry: None,
        }));
        open(&inner);
        Self(inner)
    }
}

fn open(inner: &Rc<RefCell<Inner>>) {
    let url = inner.borrow().url.clone();
    let socket = match WebSocket::new(&url) {
        Ok(socket) => socket,
        Err(e) => {
            log::error!("Cannot open the frames websocket at {url}: {e:?}");
            return schedule_reconnect(inner);
        }
    };
    socket.set_binary_type(BinaryType::Arraybuffer);

    let weak = Rc::downgrade(inner);
    let on_message = Closure::<dyn Fn(MessageEvent)>::new(move |event: MessageEvent| {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() else {
            return;
        };
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        let inner = inner.borrow();
        (inner.on_frame)(&bytes);
        if let Some(socket) = &inner.socket {
            let _ = socket.send_with_u8_array(&[1]);
        }
    });
    let weak = Rc::downgrade(inner);
    let on_close = Closure::<dyn Fn()>::new(move || {
        if let Some(inner) = weak.upgrade()
            && !inner.borrow().closed
        {
            schedule_reconnect(&inner);
        }
    });
    socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));

    let mut inner = inner.borrow_mut();
    inner.socket = Some(socket);
    inner.on_message = Some(on_message);
    inner.on_close = Some(on_close);
}

fn schedule_reconnect(inner: &Rc<RefCell<Inner>>) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let weak = Rc::downgrade(inner);
    let retry = Closure::<dyn Fn()>::new(move || {
        if let Some(inner) = weak.upgrade() {
            inner.borrow_mut().retry = None;
            if !inner.borrow().closed {
                open(&inner);
            }
        }
    });
    if let Ok(id) = window.set_timeout_with_callback_and_timeout_and_arguments_0(
        retry.as_ref().unchecked_ref(),
        RECONNECT_MS,
    ) {
        inner.borrow_mut().retry = Some((id, retry));
    }
}

impl Drop for Frames {
    fn drop(&mut self) {
        let mut inner = self.0.borrow_mut();
        inner.closed = true;
        if let Some((id, _)) = inner.retry.take()
            && let Some(window) = web_sys::window()
        {
            window.clear_timeout_with_handle(id);
        }
        if let Some(socket) = inner.socket.take() {
            socket.set_onmessage(None);
            socket.set_onclose(None);
            let _ = socket.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn a_frame_fills_the_lights() {
        let mut leds = [9u8; 6];
        decode(&[1, 2, 3, 4, 5, 6], &mut leds);
        assert_eq!(leds, [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn a_short_frame_turns_off_the_rest() {
        let mut leds = [9u8; 9];
        decode(&[1, 2, 3, 4], &mut leds);
        assert_eq!(leds, [1, 2, 3, 0, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn a_long_frame_is_cut() {
        let mut leds = [0u8; 3];
        decode(&[1, 2, 3, 4, 5, 6], &mut leds);
        assert_eq!(leds, [1, 2, 3]);
    }

    #[test]
    fn an_empty_frame_turns_everything_off() {
        let mut leds = [7u8; 6];
        decode(&[], &mut leds);
        assert_eq!(leds, [0; 6]);
    }
}
