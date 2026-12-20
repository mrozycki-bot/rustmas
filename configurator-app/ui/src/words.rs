//! What the screens say about what the driver reports and asks, in English and Polish.

use rustmas_configurator_app_bridge::{
    Lang,
    driver::{Aim, AimReason, Event, Level, Problem, Question, Spoiled},
};
use webapi_model::capture::{
    AnimationReload, CaptureKind, CapturePicture, CaptureSessionState, CaptureStep, CaptureView,
    ReplacePointsResponse,
};

/// Polish 3-form plural selector: 1 (`one`), 2..4 except 12..14 (`few`), everything else (`many`).
pub fn pl_plural<'a>(n: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let rem100 = n % 100;
    let rem10 = n % 10;
    if n == 1 {
        one
    } else if (2..=4).contains(&rem10) && !(12..=14).contains(&rem100) {
        few
    } else {
        many
    }
}

pub const fn app_title(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "Rustmas Configurator",
        Lang::Pl => "Konfigurator Rustmas",
    }
}

/// View name in running text (lowercase).
pub const fn view_name(lang: Lang, view: CaptureView) -> &'static str {
    match (lang, view) {
        (Lang::En, CaptureView::Front) => "front",
        (Lang::En, CaptureView::Right) => "right",
        (Lang::En, CaptureView::Back) => "back",
        (Lang::En, CaptureView::Left) => "left",
        (Lang::Pl, CaptureView::Front) => "przód",
        (Lang::Pl, CaptureView::Right) => "prawa strona",
        (Lang::Pl, CaptureView::Back) => "tył",
        (Lang::Pl, CaptureView::Left) => "lewa strona",
    }
}

/// View label at the start of a line or list item.
pub const fn view_label(lang: Lang, view: CaptureView) -> &'static str {
    match (lang, view) {
        (Lang::En, _) => view_name(Lang::En, view),
        (Lang::Pl, CaptureView::Front) => "Przód",
        (Lang::Pl, CaptureView::Right) => "Prawa strona",
        (Lang::Pl, CaptureView::Back) => "Tył",
        (Lang::Pl, CaptureView::Left) => "Lewa strona",
    }
}

pub fn step(lang: Lang, step: CaptureStep) -> String {
    match (lang, step) {
        (Lang::En, _) => step.to_string(),
        (
            Lang::Pl,
            CaptureStep::Light {
                index,
                picture: CapturePicture::Off,
            },
        ) => format!("zdjęcie z wyłączoną lampką {index}"),
        (
            Lang::Pl,
            CaptureStep::Light {
                index,
                picture: CapturePicture::On,
            },
        ) => format!("zdjęcie z włączoną lampką {index}"),
        (Lang::Pl, CaptureStep::Reference) => "zdjęcie referencyjne".to_owned(),
        (Lang::Pl, CaptureStep::Complete) => "nic, ponieważ widok jest ukończony".to_owned(),
    }
}

fn found(detected: Option<usize>) -> String {
    detected.map_or_else(|| "?".to_owned(), |count| count.to_string())
}

fn spoiled(lang: Lang, reason: Spoiled) -> &'static str {
    match (lang, reason) {
        (Lang::En, Spoiled::Unknown) => "nothing is known about its off picture",
        (Lang::En, Spoiled::CameraReopened) => "the camera has been opened again",
        (Lang::En, Spoiled::UserAsked) => "things may have changed while you were asked",
        (Lang::En, Spoiled::TooOld) => "more than a minute has passed since the off picture",
        (Lang::Pl, Spoiled::Unknown) => "nic nie wiadomo o zdjęciu z wyłączonymi lampkami",
        (Lang::Pl, Spoiled::CameraReopened) => "aparat został otwarty ponownie",
        (Lang::Pl, Spoiled::UserAsked) => "coś mogło się zmienić podczas oczekiwania na odpowiedź",
        (Lang::Pl, Spoiled::TooOld) => "minęła ponad minuta od zdjęcia z wyłączonymi lampkami",
    }
}

/// A line for the log of a capture. `None` for what the screen shows in another way.
pub fn event(lang: Lang, event: &Event) -> Option<(Level, String)> {
    let text = match (lang, event) {
        (
            _,
            Event::SessionKnown { .. }
            | Event::SessionForgotten
            | Event::Progress { .. }
            | Event::ProgressEnd
            | Event::Detection(_)
            | Event::Camera { .. },
        ) => return None,
        (Lang::En, Event::SessionRecovered { session }) => {
            format!("The session had been created although the answer got lost: {session}")
        }
        (Lang::Pl, Event::SessionRecovered { session }) => {
            format!("Sesja została utworzona, mimo że odpowiedź zaginęła: {session}")
        }
        (Lang::En, Event::SessionAlreadyActive) => {
            "The session is active already. Make sure that nothing else is capturing it".to_owned()
        }
        (Lang::Pl, Event::SessionAlreadyActive) => {
            "Sesja jest już aktywna. Upewnij się, że nic innego jej nie nagrywa".to_owned()
        }
        (Lang::En, Event::DebugImagesUnavailable) => {
            "The session was created without debug images, which cannot be changed anymore"
                .to_owned()
        }
        (Lang::Pl, Event::DebugImagesUnavailable) => {
            "Sesja została utworzona bez obrazów diagnostycznych i nie można już tego zmienić"
                .to_owned()
        }
        (
            Lang::En,
            Event::Capturing {
                session,
                light_count,
            },
        ) => format!("Capturing session {session} with {light_count} lights"),
        (
            Lang::Pl,
            Event::Capturing {
                session,
                light_count,
            },
        ) => format!(
            "Nagrywanie sesji {session} ({light_count} {})",
            pl_plural(*light_count, "lampka", "lampki", "lampek")
        ),
        (Lang::En, Event::NoPhysicalEndpoints) => {
            "The backend has no physical light endpoints configured: no real lights will light \
             up. Check the `lights` list in its Rustmas.yaml"
                .to_owned()
        }
        (Lang::Pl, Event::NoPhysicalEndpoints) => {
            "Serwer nie ma skonfigurowanych fizycznych sterowników lampek: żadne prawdziwe \
             lampki się nie zapalą. Sprawdź listę `lights` w pliku Rustmas.yaml"
                .to_owned()
        }
        (
            Lang::En,
            Event::ViewAlreadyComplete {
                view,
                detected,
                light_count,
            },
        ) => format!(
            "The {view} view is complete already, with {} of {light_count} lights detected",
            found(*detected)
        ),
        (
            Lang::Pl,
            Event::ViewAlreadyComplete {
                view,
                detected,
                light_count,
            },
        ) => format!(
            "Widok „{}” jest już ukończony (wykryto {} z {light_count} {})",
            view_name(Lang::Pl, *view),
            found(*detected),
            if *light_count == 1 {
                "lampki"
            } else {
                "lampek"
            }
        ),
        (Lang::En, Event::UnfinishedViewRedone { view }) => {
            format!("Capturing the {view} view again was not finished, so it is done now")
        }
        (Lang::Pl, Event::UnfinishedViewRedone { view }) => format!(
            "Ponowne nagrywanie widoku „{}” nie zostało ukończone, więc jest wykonywane teraz",
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Event::ViewStarted { view, .. }) => format!("Capturing the {view} view"),
        (Lang::Pl, Event::ViewStarted { view, .. }) => {
            format!("Nagrywanie widoku „{}”", view_name(Lang::Pl, *view))
        }
        (Lang::En, Event::CameraReopening) => "Opening the camera again".to_owned(),
        (Lang::Pl, Event::CameraReopening) => "Ponowne otwieranie aparatu".to_owned(),
        (_, Event::CameraTrouble { reason }) => reason.clone(),
        (Lang::En, Event::PictureFailed { reason }) => format!("Cannot take a picture: {reason}"),
        (Lang::Pl, Event::PictureFailed { reason }) => {
            format!("Nie można zrobić zdjęcia: {reason}")
        }
        (Lang::En, Event::LightSkipped { view, index }) => {
            format!("Skipped light {index} of the {view} view")
        }
        (Lang::Pl, Event::LightSkipped { view, index }) => format!(
            "Pominięto lampkę {index} w widoku „{}”",
            view_name(Lang::Pl, *view)
        ),
        (
            Lang::En,
            Event::LightGivingUp {
                index,
                attempts,
                error,
            },
        ) => format!("Light {index} could not be turned on in {attempts} attempts: {error}"),
        (
            Lang::Pl,
            Event::LightGivingUp {
                index,
                attempts,
                error,
            },
        ) => format!(
            "Nie udało się włączyć lampki {index} w {attempts} {}: {error}",
            if *attempts == 1 {
                "próbie"
            } else {
                "próbach"
            }
        ),
        (Lang::En, Event::Retaking { index, reason }) => format!(
            "Taking both pictures of light {index} again, as {}",
            spoiled(Lang::En, *reason)
        ),
        (Lang::Pl, Event::Retaking { index, reason }) => format!(
            "Ponowne wykonywanie obu zdjęć lampki {index}, ponieważ {}",
            spoiled(Lang::Pl, *reason)
        ),
        (Lang::En, Event::LightsNotSet { step: s, reason }) => {
            format!("The lights could not be set for {s}: {reason}")
        }
        (Lang::Pl, Event::LightsNotSet { step: s, reason }) => format!(
            "Nie udało się ustawić lampek dla kroku „{}”: {reason}",
            step(Lang::Pl, *s)
        ),
        (Lang::En, Event::CannotSetLights { step: s, error }) => {
            format!("Cannot set the lights for {s}: {error}. Trying again...")
        }
        (Lang::Pl, Event::CannotSetLights { step: s, error }) => format!(
            "Nie można ustawić lampek dla kroku „{}”: {error}. Ponowna próba...",
            step(Lang::Pl, *s)
        ),
        (Lang::En, Event::TakingLightsAgain) => "Taking the lights again".to_owned(),
        (Lang::Pl, Event::TakingLightsAgain) => {
            "Ponowne przejmowanie sterowania lampkami".to_owned()
        }
        (Lang::En, Event::LookingAgain { error }) => {
            format!("Looking at the session again: {error}")
        }
        (Lang::Pl, Event::LookingAgain { error }) => {
            format!("Ponowne sprawdzanie sesji: {error}")
        }
        (
            Lang::En,
            Event::StepRefused {
                step: s,
                view,
                error,
            },
        ) => format!("{s} of the {view} view: {error}"),
        (
            Lang::Pl,
            Event::StepRefused {
                step: s,
                view,
                error,
            },
        ) => format!(
            "Krok „{}” w widoku „{}”: {error}",
            step(Lang::Pl, *s),
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Event::StartRefused { view, error }) => {
            format!("Starting the {view} view: {error}")
        }
        (Lang::Pl, Event::StartRefused { view, error }) => format!(
            "Rozpoczynanie widoku „{}”: {error}",
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Event::TryingAgain { error }) => format!("{error}. Trying again..."),
        (Lang::Pl, Event::TryingAgain { error }) => format!("{error}. Ponowna próba..."),
        (_, Event::BackendFailed { error }) => error.clone(),
        (Lang::En, Event::ListingFailed { error }) => format!("Listing the sessions: {error}"),
        (Lang::Pl, Event::ListingFailed { error }) => {
            format!("Pobieranie listy sesji: {error}")
        }
        (Lang::En, Event::CreateFailed { error }) => format!("Creating the session: {error}"),
        (Lang::Pl, Event::CreateFailed { error }) => format!("Tworzenie sesji: {error}"),
        (Lang::En, Event::OutageBegun { error }) => {
            format!("{error}. Trying again until it works")
        }
        (Lang::Pl, Event::OutageBegun { error }) => format!("{error}. Ponowne próby do skutku"),
        (Lang::En, Event::OutageContinues { seconds, error }) => {
            format!("Still no answer after {seconds}s: {error}")
        }
        (Lang::Pl, Event::OutageContinues { seconds, error }) => {
            format!("Wciąż brak odpowiedzi po {seconds} s: {error}")
        }
        (Lang::En, Event::OutageOver) => "The backend answers again".to_owned(),
        (Lang::Pl, Event::OutageOver) => "Serwer znów odpowiada".to_owned(),
        (
            Lang::En,
            Event::ViewComplete {
                view,
                detected,
                light_count,
                skipped,
            },
        ) => format!(
            "The {view} view is complete: {} of {light_count} lights detected, {skipped} skipped",
            found(*detected)
        ),
        (
            Lang::Pl,
            Event::ViewComplete {
                view,
                detected,
                light_count,
                skipped,
            },
        ) => format!(
            "Widok „{}” jest gotowy: wykryto {} z {light_count}, pominięto {skipped}",
            view_name(Lang::Pl, *view),
            found(*detected)
        ),
        (Lang::En, Event::SkippedLights { view, lights }) => match lights {
            Ok(lights) => format!(
                "Skipped lights of the {view} view: {}",
                lights
                    .iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Err(error) => {
                format!("Some lights of the {view} view were skipped (unknown which: {error})")
            }
        },
        (Lang::Pl, Event::SkippedLights { view, lights }) => {
            let view = view_name(Lang::Pl, *view);
            match lights {
                Ok(lights) => format!(
                    "Pominięte lampki w widoku „{view}”: {}",
                    lights
                        .iter()
                        .map(usize::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Err(error) => format!(
                    "Niektóre lampki w widoku „{view}” zostały pominięte (nie wiadomo które: {error})"
                ),
            }
        }
        (Lang::En, Event::FewLightsFound { view }) => format!(
            "Less than half of the lights were found from the {view}. If that is unexpected, \
             check that the lights work, look at the reference picture, and capture the view \
             again"
        ),
        (Lang::Pl, Event::FewLightsFound { view }) => format!(
            "W widoku „{}” wykryto mniej niż połowę lampek. Jeśli to niespodziewane, sprawdź, \
             czy lampki działają, obejrzyj zdjęcie referencyjne i nagraj ten widok ponownie",
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Event::LightsReleased) => "Released the lights".to_owned(),
        (Lang::Pl, Event::LightsReleased) => "Zwolniono lampki".to_owned(),
        (Lang::En, Event::CouldNotRelease { error }) => format!(
            "Could not release the lights: {error}. The backend gives them back after its idle \
             timeout"
        ),
        (Lang::Pl, Event::CouldNotRelease { error }) => format!(
            "Nie udało się zwolnić lampek: {error}. Serwer zwolni je sam po przekroczeniu czasu \
             bezczynności"
        ),
    };
    Some((event.level(), text))
}

/// What a problem asks the user to fix.
pub fn problem(lang: Lang, problem: &Problem) -> String {
    match (lang, problem) {
        (Lang::En, Problem::CameraCannotOpen { reason }) => format!(
            "The camera cannot be opened: {reason}. Check it, but keep the phone where it was, \
             as all pictures of a view must be taken from the same spot"
        ),
        (Lang::Pl, Problem::CameraCannotOpen { reason }) => format!(
            "Nie można otworzyć aparatu: {reason}. Sprawdź go, ale nie poruszaj telefonu, \
             ponieważ wszystkie zdjęcia jednego widoku muszą być zrobione z tego samego miejsca"
        ),
        (Lang::En, Problem::ViewLost { view, reason }) => {
            format!("{reason}. The {view} view has to be captured again from its first light")
        }
        (Lang::Pl, Problem::ViewLost { view, reason }) => format!(
            "{reason}. Widok „{}” musi zostać nagrany od nowa, od pierwszej lampki",
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Problem::CameraChanged { view, reason }) => format!(
            "{reason}. This may be another camera, and its pictures cannot be mixed with the \
             earlier ones: the {view} view has to be captured again from its first light"
        ),
        (Lang::Pl, Problem::CameraChanged { view, reason }) => format!(
            "{reason}. To może być inny aparat, a jego zdjęć nie można mieszać z wcześniejszymi: \
             widok „{}” musi zostać nagrany od nowa, od pierwszej lampki",
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Problem::LightsBusy { error }) => format!(
            "Cannot take the lights: {error}. Release the other session, or wait until it gives \
             up the lights"
        ),
        (Lang::Pl, Problem::LightsBusy { error }) => format!(
            "Nie można przejąć lampek: {error}. Zwolnij drugą sesję albo poczekaj, aż odda lampki"
        ),
        (Lang::En, Problem::LightsCannotTurnOn { error }) => {
            format!("The lights cannot be turned on: {error}. Please check them")
        }
        (Lang::Pl, Problem::LightsCannotTurnOn { error }) => {
            format!("Nie można włączyć lampek: {error}. Sprawdź je")
        }
        (Lang::En, Problem::LightsCannotTurnOnConflicts { error }) => {
            format!("The lights cannot be turned on: {error}")
        }
        (Lang::Pl, Problem::LightsCannotTurnOnConflicts { error }) => {
            format!("Nie można włączyć lampek: {error}")
        }
        (Lang::En, Problem::BackendKeepsFailing { error }) => {
            format!("The backend keeps failing: {error}")
        }
        (Lang::Pl, Problem::BackendKeepsFailing { error }) => {
            format!("Serwer wciąż zgłasza błąd: {error}")
        }
        (Lang::En, Problem::LightsCannotBeSet { error }) => {
            format!("The lights cannot be set: {error}. Please check them")
        }
        (Lang::Pl, Problem::LightsCannotBeSet { error }) => {
            format!("Nie można ustawić lampek: {error}. Sprawdź je")
        }
        (Lang::En, Problem::ViewCannotStart { view, error }) => {
            format!("The {view} view cannot be started: {error}")
        }
        (Lang::Pl, Problem::ViewCannotStart { view, error }) => format!(
            "Nie można rozpocząć widoku „{}”: {error}",
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Problem::ViewKeepsBeingReplaced) => {
            "The started view keeps being replaced. Is something else capturing this session?"
                .to_owned()
        }
        (Lang::Pl, Problem::ViewKeepsBeingReplaced) => {
            "Rozpoczęty widok jest wciąż zastępowany. Czy coś innego nagrywa tę sesję?".to_owned()
        }
        (
            Lang::En,
            Problem::LightsCannotBeSetFor {
                step: s,
                view,
                error,
            },
        ) => format!(
            "The lights cannot be set for {s} of the {view} view: {error}. Please check them"
        ),
        (
            Lang::Pl,
            Problem::LightsCannotBeSetFor {
                step: s,
                view,
                error,
            },
        ) => format!(
            "Nie można ustawić lampek dla kroku „{}” w widoku „{}”: {error}. Sprawdź je",
            step(Lang::Pl, *s),
            view_name(Lang::Pl, *view)
        ),
        (
            Lang::En,
            Problem::RequestsKeepFailing {
                step: s,
                view,
                error,
            },
        ) => format!("Requests for {s} of the {view} view keep failing: {error}"),
        (
            Lang::Pl,
            Problem::RequestsKeepFailing {
                step: s,
                view,
                error,
            },
        ) => format!(
            "Żądania dla kroku „{}” w widoku „{}” wciąż kończą się błędem: {error}",
            step(Lang::Pl, *s),
            view_name(Lang::Pl, *view)
        ),
        (
            Lang::En,
            Problem::BackendKeepsRefusing {
                step: s,
                view,
                error,
            },
        ) => format!(
            "The backend keeps refusing {s} of the {view} view: {error}. Is something else \
             using it, or is its idle timeout very short?"
        ),
        (
            Lang::Pl,
            Problem::BackendKeepsRefusing {
                step: s,
                view,
                error,
            },
        ) => format!(
            "Serwer wciąż odrzuca krok „{}” w widoku „{}”: {error}. Czy coś innego z niego \
             korzysta albo limit bezczynności jest bardzo krótki?",
            step(Lang::Pl, *s),
            view_name(Lang::Pl, *view)
        ),
        (
            Lang::En,
            Problem::PictureTooLarge {
                step: s,
                view,
                error,
            },
        ) => format!(
            "{s} of the {view} view was refused as too large: {error}. Please fix that, \
             keeping the phone where it is"
        ),
        (
            Lang::Pl,
            Problem::PictureTooLarge {
                step: s,
                view,
                error,
            },
        ) => format!(
            "Zdjęcie dla kroku „{}” w widoku „{}” zostało odrzucone jako zbyt duże: {error}. \
             Popraw to, nie poruszając telefonu",
            step(Lang::Pl, *s),
            view_name(Lang::Pl, *view)
        ),
        (Lang::En, Problem::UploadKeepsFailing { error }) => format!(
            "This keeps failing: {error}. Check the camera, keeping the phone where it was, and \
             the backend"
        ),
        (Lang::Pl, Problem::UploadKeepsFailing { error }) => format!(
            "Wysyłanie wciąż się nie udaje: {error}. Sprawdź aparat, nie poruszając telefonu, \
             oraz serwer"
        ),
        (
            Lang::En,
            Problem::PicturesRetakenOften {
                view,
                index,
                reason,
            },
        ) => format!(
            "The pictures of light {index} of the {view} view have to be taken again and again, \
             as {}. Please check the camera, the lights, the network and the backend, keeping \
             the phone where it is",
            spoiled(Lang::En, *reason)
        ),
        (
            Lang::Pl,
            Problem::PicturesRetakenOften {
                view,
                index,
                reason,
            },
        ) => format!(
            "Zdjęcia lampki {index} w widoku „{}” muszą być wciąż powtarzane, ponieważ {}. \
             Sprawdź aparat, lampki, sieć i serwer, nie poruszając telefonu",
            view_name(Lang::Pl, *view),
            spoiled(Lang::Pl, *reason)
        ),
    }
}

pub fn question(lang: Lang, question: &Question) -> String {
    match question {
        Question::Confirm(p) | Question::RetryOrSkip { problem: p, .. } => problem(lang, p),
    }
}

/// Where to hold the phone.
pub fn side(lang: Lang, kind: CaptureKind, view: CaptureView) -> &'static str {
    match (lang, kind, view) {
        (_, CaptureKind::TwoD, _) => "",
        (Lang::En, _, CaptureView::Front) => "from the front",
        (Lang::En, _, CaptureView::Right) => {
            "from the right (90 degrees counterclockwise around the tree from the front)"
        }
        (Lang::En, _, CaptureView::Back) => "from the back (opposite the front)",
        (Lang::En, _, CaptureView::Left) => {
            "from the left (90 degrees clockwise around the tree from the front)"
        }
        (Lang::Pl, _, CaptureView::Front) => "od przodu",
        (Lang::Pl, _, CaptureView::Right) => {
            "z prawej strony (90 stopni przeciwnie do ruchu wskazówek zegara wokół choinki względem przodu)"
        }
        (Lang::Pl, _, CaptureView::Back) => "od tyłu (naprzeciwko przodu)",
        (Lang::Pl, _, CaptureView::Left) => {
            "z lewej strony (90 stopni zgodnie z ruchem wskazówek zegara wokół choinki względem przodu)"
        }
    }
}

pub fn aim(lang: Lang, aim: &Aim) -> String {
    match (lang, aim.reason) {
        (Lang::En, AimReason::Position) => {
            let side = side(Lang::En, aim.kind, aim.view);
            let side = if side.is_empty() {
                String::new()
            } else {
                format!(" {side}")
            };
            format!(
                "Position the phone to capture the lights{side}, and keep it still afterwards. \
                 All lights are on. Tap Start when ready."
            )
        }
        (Lang::Pl, AimReason::Position) => {
            let side = side(Lang::Pl, aim.kind, aim.view);
            let side = if side.is_empty() {
                String::new()
            } else {
                format!(" {side}")
            };
            format!(
                "Ustaw telefon tak, aby uchwycić lampki{side}, i potem go nie poruszaj. \
                 Wszystkie lampki są włączone. Naciśnij Start, gdy wszystko będzie gotowe."
            )
        }
        (Lang::En, AimReason::CameraReopened) => "The camera has been opened again, and it may \
             not be the same one as before. Check that it is exactly where it was: all pictures \
             of a view must be taken from the same spot. (If it isn't, stop: resuming captures \
             this view again.) Tap Continue when ready."
            .to_owned(),
        (Lang::Pl, AimReason::CameraReopened) => "Aparat został otwarty ponownie i może nie być \
             tym samym co wcześniej. Sprawdź, czy telefon jest dokładnie w tym samym miejscu: \
             wszystkie zdjęcia jednego widoku muszą być zrobione z jednego punktu. (Jeśli nie, \
             zatrzymaj nagrywanie: wznowienie nagra ten widok od nowa.) Naciśnij Kontynuuj, gdy \
             wszystko będzie gotowe."
            .to_owned(),
    }
}

/// What applying the positions has done, in lines.
pub fn applied(lang: Lang, replaced: &ReplacePointsResponse) -> Vec<String> {
    match lang {
        Lang::En => {
            let mut lines = vec![format!(
                "Replaced the active points, there are {} now. The previous points file has been \
                 copied to {} on the backend",
                replaced.point_count, replaced.backup
            )];
            match &replaced.animation {
                AnimationReload::NoAnimation => {}
                AnimationReload::Reloaded { animation_id } => {
                    lines.push(format!("Restarted the animation {animation_id}"));
                }
                AnimationReload::TurnedOff {
                    animation_id,
                    reason,
                } => lines.push(format!(
                    "The animation {animation_id} couldn't be started with the new points and has \
                     been turned off: {reason}"
                )),
            }
            lines.push(
                "A visualizer open in a browser needs a page reload to show the new positions"
                    .to_owned(),
            );
            lines
        }
        Lang::Pl => {
            let mut lines = vec![format!(
                "Zastąpiono aktywne punkty, jest ich teraz {}. Poprzedni plik punktów został \
                 skopiowany do {} na serwerze",
                replaced.point_count, replaced.backup
            )];
            match &replaced.animation {
                AnimationReload::NoAnimation => {}
                AnimationReload::Reloaded { animation_id } => {
                    lines.push(format!("Uruchomiono ponownie animację {animation_id}"));
                }
                AnimationReload::TurnedOff {
                    animation_id,
                    reason,
                } => lines.push(format!(
                    "Nie udało się uruchomić animacji {animation_id} z nowymi punktami, więc \
                     została wyłączona: {reason}"
                )),
            }
            lines.push(
                "Wizualizator otwarty w przeglądarce wymaga odświeżenia strony, aby pokazać nowe \
                 pozycje"
                    .to_owned(),
            );
            lines
        }
    }
}

pub fn progress_line(
    lang: Lang,
    view: CaptureView,
    done: usize,
    total: usize,
    found: usize,
) -> String {
    match lang {
        Lang::En => format!("{view}: light {done} of {total}, {found} found"),
        Lang::Pl => format!(
            "{}: lampka {done} z {total}, wykryto {found}",
            view_label(Lang::Pl, view)
        ),
    }
}

pub fn detection_line(lang: Lang, index: usize, x: usize, y: usize, confidence: f64) -> String {
    match lang {
        Lang::En => format!("Light {index}: found at ({x}, {y}), confidence {confidence:.2}"),
        Lang::Pl => format!("Lampka {index}: wykryto w ({x}, {y}), pewność {confidence:.2}"),
    }
}

pub fn missing_views(lang: Lang, views: &[CaptureView]) -> String {
    let list = views
        .iter()
        .map(|&view| view_name(lang, view))
        .collect::<Vec<_>>()
        .join(", ");
    match lang {
        Lang::En => {
            format!("The positions cannot be computed yet: missing completed views: {list}")
        }
        Lang::Pl => {
            if views.len() == 1 {
                format!("Nie można jeszcze obliczyć pozycji: brakuje ukończonego widoku: {list}")
            } else {
                format!("Nie można jeszcze obliczyć pozycji: brakuje ukończonych widoków: {list}")
            }
        }
    }
}

pub fn positions_summary(lang: Lang, found: usize, missing: usize) -> String {
    match lang {
        Lang::En => format!("{found} lights have a position, {missing} have none."),
        Lang::Pl => format!(
            "{found} {}, {missing} {}.",
            pl_plural(
                found,
                "lampka ma pozycję",
                "lampki mają pozycję",
                "lampek ma pozycję",
            ),
            pl_plural(missing, "nie ma żadnej", "nie mają żadnej", "nie ma żadnej",),
        ),
    }
}

pub fn view_result_line(
    lang: Lang,
    light_count: usize,
    completed: Option<(Option<usize>, usize, usize)>,
) -> String {
    match (lang, completed) {
        (Lang::En, None) => "not captured".to_owned(),
        (Lang::Pl, None) => "nie nagrano".to_owned(),
        (Lang::En, Some((detected, skipped, rejected))) => format!(
            "{} of {light_count} detected, {skipped} skipped, {rejected} rejected",
            found(detected)
        ),
        (Lang::Pl, Some((detected, skipped, rejected))) => format!(
            "wykryto {} z {light_count}, pominięto {skipped}, odrzucono {rejected}",
            found(detected)
        ),
    }
}

pub fn session_summary(
    lang: Lang,
    kind: Option<CaptureKind>,
    light_count: Option<usize>,
    completed: usize,
    total: usize,
    size: &str,
    state: CaptureSessionState,
) -> String {
    let kind_text = |k| match k {
        CaptureKind::ThreeD => "3D",
        CaptureKind::TwoD => "2D",
    };
    let state_text = match (lang, state) {
        (Lang::En, CaptureSessionState::Active) => "holds the lights",
        (Lang::En, CaptureSessionState::Inactive) => "",
        (Lang::En, CaptureSessionState::Damaged) => "damaged",
        (Lang::Pl, CaptureSessionState::Active) => "zajmuje lampki",
        (Lang::Pl, CaptureSessionState::Inactive) => "",
        (Lang::Pl, CaptureSessionState::Damaged) => "uszkodzona",
    };
    let prefix = match (lang, kind, light_count) {
        (Lang::En, Some(k), Some(count)) => format!("{} session, {count} lights. ", kind_text(k)),
        (Lang::Pl, Some(k), Some(count)) => format!(
            "Sesja {}, {count} {}. ",
            kind_text(k),
            pl_plural(count, "lampka", "lampki", "lampek")
        ),
        _ => String::new(),
    };
    let views = match lang {
        Lang::En => format!("{completed} of {total} views captured. {size} "),
        Lang::Pl => format!(
            "Nagrano {completed} z {total} {}. {size} ",
            if total == 1 { "widoku" } else { "widoków" }
        ),
    };
    format!("{prefix}{views}{state_text}")
}

pub fn review_counts(lang: Lang, found: usize, missing: usize, rejected: usize) -> String {
    match lang {
        Lang::En => format!("{found} found, {missing} not found, {rejected} rejected"),
        Lang::Pl => format!("wykryto {found}, nie wykryto {missing}, odrzucono {rejected}"),
    }
}

pub fn review_view_heading(lang: Lang, view: CaptureView) -> String {
    match lang {
        Lang::En => format!("{view} view"),
        Lang::Pl => format!("Widok: {}", view_name(Lang::Pl, view)),
    }
}

pub fn webview_camera_description(
    lang: Lang,
    width: u32,
    height: u32,
    upload_width: u32,
    upload_height: u32,
    locked: &[&str],
    automatic: &[&str],
) -> String {
    let mut description = match (lang, (width, height) == (upload_width, upload_height)) {
        (Lang::En, true) => format!("The camera delivers {width}x{height} pictures"),
        (Lang::En, false) => format!(
            "The camera delivers {width}x{height} pictures, which are uploaded as \
             {upload_width}x{upload_height}"
        ),
        (Lang::Pl, true) => format!("Aparat dostarcza zdjęcia {width}x{height}"),
        (Lang::Pl, false) => format!(
            "Aparat dostarcza zdjęcia {width}x{height}, które są wysyłane jako \
             {upload_width}x{upload_height}"
        ),
    };
    description.push_str(&match (locked.is_empty(), automatic.is_empty(), lang) {
        (true, _, Lang::En) => {
            ". Nothing could be locked: exposure, white balance and focus are automatic".to_owned()
        }
        (true, _, Lang::Pl) => {
            ". Niczego nie udało się zablokować: ekspozycja, balans bieli i ostrość są automatyczne"
                .to_owned()
        }
        (false, true, Lang::En) => format!(". Locked: {}", locked.join(", ")),
        (false, true, Lang::Pl) => format!(". Zablokowane: {}", locked.join(", ")),
        (false, false, Lang::En) => format!(
            ". Locked: {}. Automatic: {}",
            locked.join(", "),
            automatic.join(", ")
        ),
        (false, false, Lang::Pl) => format!(
            ". Zablokowane: {}. Automatyczne: {}",
            locked.join(", "),
            automatic.join(", ")
        ),
    });
    description
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_events_of_the_screens_have_words_and_a_level() {
        let (level, text) = event(
            Lang::En,
            &Event::LightSkipped {
                view: CaptureView::Back,
                index: 4,
            },
        )
        .unwrap();
        assert_eq!(level, Level::Warning);
        assert_eq!(text, "Skipped light 4 of the back view");

        let (level, text) = event(
            Lang::Pl,
            &Event::LightSkipped {
                view: CaptureView::Back,
                index: 4,
            },
        )
        .unwrap();
        assert_eq!(level, Level::Warning);
        assert_eq!(text, "Pominięto lampkę 4 w widoku „tył”");

        assert!(event(Lang::En, &Event::ProgressEnd).is_none());
        assert!(
            event(
                Lang::Pl,
                &Event::Progress {
                    view: CaptureView::Front,
                    done: 1,
                    total: 2,
                    found: 1
                }
            )
            .is_none()
        );
    }

    #[test]
    fn unknown_counts_are_question_marks() {
        let (_, text) = event(
            Lang::En,
            &Event::ViewComplete {
                view: CaptureView::Front,
                detected: None,
                light_count: 5,
                skipped: 0,
            },
        )
        .unwrap();
        assert_eq!(
            text,
            "The front view is complete: ? of 5 lights detected, 0 skipped"
        );

        let (_, text) = event(
            Lang::Pl,
            &Event::ViewComplete {
                view: CaptureView::Front,
                detected: None,
                light_count: 5,
                skipped: 0,
            },
        )
        .unwrap();
        assert_eq!(
            text,
            "Widok „przód” jest gotowy: wykryto ? z 5, pominięto 0"
        );
    }

    #[test]
    fn a_2d_session_is_not_aimed_from_a_side() {
        let text = aim(
            Lang::En,
            &Aim {
                view: CaptureView::Front,
                kind: CaptureKind::TwoD,
                reason: AimReason::Position,
            },
        );
        assert!(text.starts_with("Position the phone to capture the lights, and keep"));
        let text = aim(
            Lang::En,
            &Aim {
                view: CaptureView::Right,
                kind: CaptureKind::ThreeD,
                reason: AimReason::Position,
            },
        );
        assert!(text.contains("from the right (90 degrees counterclockwise"));

        let text = aim(
            Lang::Pl,
            &Aim {
                view: CaptureView::Front,
                kind: CaptureKind::TwoD,
                reason: AimReason::Position,
            },
        );
        assert!(text.starts_with("Ustaw telefon tak, aby uchwycić lampki, i potem"));
        let text = aim(
            Lang::Pl,
            &Aim {
                view: CaptureView::Right,
                kind: CaptureKind::ThreeD,
                reason: AimReason::Position,
            },
        );
        assert!(text.contains("z prawej strony (90 stopni przeciwnie"));
    }

    #[test]
    fn the_outcome_of_applying_is_told() {
        let response = ReplacePointsResponse {
            point_count: 3,
            backup: "captures/backups/x.csv".to_owned(),
            animation: AnimationReload::TurnedOff {
                animation_id: "moon".to_owned(),
                reason: "bad".to_owned(),
            },
        };
        let lines = applied(Lang::En, &response);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("3 now"));
        assert!(lines[1].contains("moon") && lines[1].contains("turned off: bad"));

        let lines = applied(Lang::Pl, &response);
        assert_eq!(lines.len(), 3);
        assert!(lines[0].contains("teraz 3"));
        assert!(lines[1].contains("moon") && lines[1].contains("wyłączona: bad"));
    }

    #[test]
    fn polish_plurals_follow_polish_grammar() {
        assert_eq!(
            positions_summary(Lang::Pl, 1, 0),
            "1 lampka ma pozycję, 0 nie ma żadnej."
        );
        assert_eq!(
            positions_summary(Lang::Pl, 3, 2),
            "3 lampki mają pozycję, 2 nie mają żadnej."
        );
        assert_eq!(
            positions_summary(Lang::Pl, 12, 14),
            "12 lampek ma pozycję, 14 nie ma żadnej."
        );
        assert_eq!(
            positions_summary(Lang::Pl, 22, 1),
            "22 lampki mają pozycję, 1 nie ma żadnej."
        );
        assert_eq!(
            session_summary(
                Lang::Pl,
                Some(CaptureKind::TwoD),
                Some(1),
                1,
                1,
                "12 KiB",
                CaptureSessionState::Active,
            ),
            "Sesja 2D, 1 lampka. Nagrano 1 z 1 widoku. 12 KiB zajmuje lampki"
        );
        assert_eq!(
            session_summary(
                Lang::Pl,
                Some(CaptureKind::ThreeD),
                Some(500),
                2,
                4,
                "3.5 MiB",
                CaptureSessionState::Inactive,
            ),
            "Sesja 3D, 500 lampek. Nagrano 2 z 4 widoków. 3.5 MiB "
        );
    }

    #[test]
    fn missing_views_message_is_localized() {
        let three = [CaptureView::Right, CaptureView::Back, CaptureView::Left];
        assert_eq!(
            missing_views(Lang::En, &three),
            "The positions cannot be computed yet: missing completed views: right, back, left"
        );
        assert_eq!(
            missing_views(Lang::Pl, &three),
            "Nie można jeszcze obliczyć pozycji: brakuje ukończonych widoków: prawa strona, tył, lewa strona"
        );
        assert_eq!(
            missing_views(Lang::Pl, &[CaptureView::Front]),
            "Nie można jeszcze obliczyć pozycji: brakuje ukończonego widoku: przód"
        );
    }
}
