# Polish messages of the Rustmas WebUI. See en.ftl.

language-name = Polski

loading = Wczytywanie…
lights-off = Lampki wyłączone

## Top bar

now-playing = Teraz gra
turn-off = Wyłącz
turn-off-label = Wyłącz lampki
settings = Ustawienia
controls = Sterowanie
controls-hide = Ukryj sterowanie

## Tabs of the controls sheet (phone)

tab-animations = Animacje
tab-parameters = Parametry
tab-view = Widok

## Animations panel

animations-search = Szukaj animacji
animations-search-placeholder = { $count ->
    [one] Szukaj w { $count } animacji
   *[other] Szukaj w { $count } animacjach
}
animations-filter = Filtruj animacje
animations-loading = Wczytywanie animacji…
animations-none = Nie ma tu żadnej animacji.
animations-no-match = Żadna animacja nie pasuje do „{ $query }”.
animations-test-tag = test
filter-all = Wszystkie
filter-rainbow = Tęcza
filter-3d = 3D
filter-audio-midi = Dźwięk i MIDI
filter-interactive = Interaktywne
filter-testing = Testowe

## Parameters panel

params-panel = Parametry animacji
params-unsaved = Niezapisane
params-lights-off = Lampki są wyłączone. Wybierz animację, aby je włączyć.
params-none = Ta animacja nie ma parametrów.
params-actions = Akcje
params-reload = Przeładuj
params-reload-hint = Wczytaj wtyczkę ponownie z dysku
params-reset = Przywróć
params-reset-hint = Wróć do ostatnio zapisanych wartości
params-save = Zapisz
switch-prompt = Przełączyć na { $next }? Niezapisane zmiany w animacji „{ $current }” przepadną.
switch-confirm = Przełącz
switch-save-first = Zapisz i przełącz
switch-keep = Edytuj dalej

## Parameter controls

speed-reverse = ◀ Wstecz
speed-paused = Pauza
speed-fast = Szybko ▶
color-warm-white = Ciepła biel { $kelvin } K
color-white = Biały
color-red = Czerwony
color-green = Zielony
color-blue = Niebieski
color-custom = Własny…
color-custom-label = { $name }: własny kolor

## Parameters added to animations by Rustmas (decorators in animation-utils)

param-speed_factor = Prędkość
param-brightness_factor = Jasność
param-off_switch_state = Stan
param-off_switch_state-On = Włączone
param-off_switch_state-Off = Wyłączone
param-off_switch_delay = Czas przełączania

## Event sources: events-<source>, and events-<source>-param-<parameter>

events-beat = Rytm
events-fft = Dźwięk
events-fft-param-device = Urządzenie wejściowe
events-midi = MIDI
events-midi-param-device = Urządzenie wejściowe MIDI

## Toasts after actions

error-load-animations = Nie udało się wczytać animacji
error-load-parameters = Nie udało się wczytać parametrów
error-switch = Nie udało się przełączyć na { $name }
error-save = Nie udało się zapisać parametrów
error-turn-off = Nie udało się wyłączyć lampek
error-change-parameters = Nie udało się zmienić parametrów
error-reset = Nie udało się przywrócić parametrów
error-reload = Nie udało się przeładować animacji
error-trigger = Nie udało się wysłać „{ $name }”
done-turn-off = Lampki wyłączone
done-save = Parametry zapisane
done-reset = Przywrócono zapisane wartości
done-reload = Animacja przeładowana
done-trigger = Wysłano „{ $name }”
dismiss = Zamknij
lights-reserved = Lampki są zajęte przez sesję wykrywania pozycji

## Camera

camera = Kamera
camera-view = Widok kamery
view-front = Przód
view-right = Prawo
view-back = Tył
view-left = Lewo
view-button-hint = Widok: { $view } ({ $key })
auto-rotate = Obracaj
zoom-out = Oddal
zoom-in = Przybliż
camera-reset = Przywróć
drag-mode = Przeciąganie po choince
drag-orbits = Obraca
drag-paints = Maluje
camera-hint = Przeciągnij choinkę, by ją obrócić; zsuń palce, by przybliżyć.

## The tree

scene-no-points = Nie udało się wczytać pozycji lampek.
scene-no-webgl2 = Ta przeglądarka nie narysuje choinki: nie ma WebGL2.
scene-error = Nie da się narysować choinki: { $error }

## Settings

settings-close = Zamknij ustawienia
settings-sections = Sekcje ustawień
settings-back = Wróć
settings-events = Zdarzenia
settings-animations = Animacje
settings-language = Język

events-title = Źródła zdarzeń
events-intro = Rytm, dźwięk i MIDI, na które animacje mogą reagować.
events-restart = Uruchom ponownie
events-loading = Wczytywanie źródeł zdarzeń…
events-none = Żadne źródło zdarzeń nie ma ustawień.
events-restarted = Źródła zdarzeń uruchomione ponownie
error-events-load = Nie udało się wczytać źródeł zdarzeń
error-events-restart = Nie udało się ponownie uruchomić źródeł zdarzeń
error-events-change = Nie udało się zmienić źródeł zdarzeń

install-title = Instalacja animacji
install-intro = Wtyczka to plik .crab.
install-choose = Wybierz plik .crab
install-drop = Upuść tu plik albo go wybierz
install-busy = Instalowanie…
install-button = Zainstaluj animację
installed-title = Zainstalowane animacje
installed-count = { $count ->
    [one] { $count } zarejestrowana.
    [few] { $count } zarejestrowane.
   *[other] { $count } zarejestrowanych.
}
installed-refresh = Odśwież listę
installed-remove = Usuń
installed-remove-label = Usuń { $name }
installed-keep = Zostaw
done-install = Zainstalowano { $name }
done-found = { $count ->
    [one] Znaleziono { $count } animację
    [few] Znaleziono { $count } animacje
   *[other] Znaleziono { $count } animacji
}
done-remove = Usunięto { $name }
error-install = Nie udało się zainstalować { $name }
error-refresh = Nie udało się odświeżyć listy
error-remove = Nie udało się usunąć { $name }

language-title = Język
language-intro = Język tej strony. Animacje są w nim pokazywane tam, gdzie zostały przetłumaczone.
language-automatic = Automatycznie ({ $language })
