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
tab-playlists = Playlisty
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
params-lights-off = Lampki są wyłączone. Wybierz animację lub playlistę, aby je włączyć.
params-none = Ta animacja nie ma parametrów.
params-actions = Akcje
params-reload = Przeładuj
params-reload-hint = Wczytaj wtyczkę ponownie z dysku
params-reset = Przywróć
params-reset-hint = Wróć do ostatnio zapisanych wartości
params-save = Zapisz
params-save-entry = Zaktualizuj
params-entry = Pozycja { $position }, { $name }
params-entry-hint = Zmiany działają do końca tej pozycji. „Zaktualizuj” zachowa je w playliście.
params-add = Dodaj do playlisty
params-add-pick = Z tymi ustawieniami, do…
switch-prompt = Przełączyć na { $next }? Niezapisane zmiany w animacji „{ $current }” przepadną.
switch-confirm = Przełącz
switch-save-first = Zapisz i przełącz
switch-keep = Edytuj dalej

## Playlists

playlists-none = Nie ma jeszcze playlist
playlists-none-hint = Playlista odtwarza po kolei kilka animacji, każdą z własnymi ustawieniami.
playlists-all = Wszystkie playlisty
playlist-new = Nowa playlista
playlist-empty = Pusta
playlist-about = { $count ->
    [one] { $count } animacja, { $length }
    [few] { $count } animacje, { $length }
   *[other] { $count } animacji, { $length }
}
playlist-shuffled = , losowo
playlist-play-name = Odtwórz: { $name }
playlist-play = Odtwórz
playlist-name = Nazwa playlisty
playlist-shuffle = Losowa kolejność
playlist-add = Dodaj
playlist-add-to = Dodaj do: { $name }
playlist-back = Wróć do playlisty
playlist-no-entries = Jeszcze nic tu nie ma. Dodaj animacje albo użyj „Dodaj do playlisty” pod parametrami, aby dodać animację z jej obecnymi ustawieniami.
playlist-delete = Usuń playlistę
playlist-delete-question = Usunąć playlistę „{ $name }”? Tego nie można cofnąć.
playlist-delete-confirm = Usuń
playlist-delete-keep = Zostaw
entry-unavailable = Niezainstalowana, pomijana
entry-shorter = Krócej
entry-longer = Dłużej
entry-play = Odtwórz teraz
entry-up = Przesuń w górę
entry-down = Przesuń w dół
entry-remove = Usuń z playlisty
duration-minutes = { $count } min
duration-hours = { $count } godz.

playlist-left = zostało { $time }
playlist-left-short = { $time }
playlist-paused = bez przełączania
playlist-waiting = czeka na koniec nagrania
playlist-previous = Poprzednia animacja
playlist-next = Następna animacja
playlist-pause = Zostań przy tej animacji
playlist-continue = Wznów playlistę

done-playlist-add = { $animation }: dodano do „{ $playlist }”
done-playlist-delete = Usunięto: { $name }
error-play = Nie udało się odtworzyć: { $name }
error-step = Nie udało się zmienić animacji
error-pause = Nie udało się wstrzymać ani wznowić playlisty
error-playlists-load = Nie udało się wczytać playlist
error-playlist-create = Nie udało się utworzyć playlisty
error-playlist-delete = Nie udało się usunąć playlisty „{ $name }”
error-playlist-change = Nie udało się zmienić playlisty
error-playlist-stale = Ktoś inny właśnie zmienił tę playlistę. Widać ją taką, jaka jest teraz, a Twoja zmiana nie została wprowadzona.
error-playlist-add = Nie udało się dodać animacji „{ $animation }” do „{ $playlist }”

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
done-save-entry = Pozycja zaktualizowana
done-reset = Przywrócono zapisane wartości
done-reload = Animacja przeładowana
done-trigger = Wysłano „{ $name }”
dismiss = Zamknij
lights-reserved = Lampki są zajęte przez sesję wykrywania pozycji
stopped-crashed = Animacja { $name } uległa awarii i została zatrzymana.
stopped-timed-out = Animacja { $name } zbyt długo nie odpowiadała i została zatrzymana.
stopped-out-of-memory = Animacja { $name } potrzebowała zbyt dużo pamięci i została zatrzymana.
stopped-invalid-data = Animacja { $name } zwróciła nieprawidłowe dane i została zatrzymana.
stopped-detail = Lampki są wyłączone. Wybierz animację, aby je włączyć.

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
settings-captures = Nagrania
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

capture-review = Sprawdź
capture-mark-trunk = Zaznacz pień

review-back = Wróć do nagrania
review-view-front = Widok z przodu
review-view-right = Widok z prawej
review-view-back = Widok z tyłu
review-view-left = Widok z lewej
review-what = Co obejrzeć
review-detections = Lampki
review-trunk = Pień
review-no-pictures = Nie ma zdjęć tego widoku.
review-recalculating = To nagranie jest przeliczane. Będzie można je zmienić, gdy to się skończy.
review-outdated = Ten widok zmienił się w międzyczasie. Pokazano go w obecnej postaci, a Twoja zmiana nie została wprowadzona.
review-filter = Pokazane lampki
review-all = Wszystkie { $count }
review-to-check = Do sprawdzenia { $count }
review-not-found = Niewykryte { $count }
review-rejected = Odrzucone { $count }
review-choose = Kliknij okrąg, aby zobaczyć samą tę lampkę na jej własnym zdjęciu.
review-light = Lampka { $index }
review-light-found = Wykryta. Pewność { $confidence }%.
review-light-to-check = Pewność { $confidence }%. Odrzucona przed przeliczeniem, teraz znaleziona w tym miejscu.
review-light-rejected = Odrzucona. Pewność { $confidence }%.
review-light-not-found = Niewykryta na swoim zdjęciu.
review-light-skipped = Pominięta, nie ma zdjęcia.
review-reject = Odrzuć
review-accept = Zaakceptuj
review-previous = Poprzednia
review-next = Następna
review-keys = Klawisze: ← i → poprzednia i następna lampka, R odrzuca, A akceptuje.

trunk-marked = Zaznaczony.
trunk-not-marked = Niezaznaczony.
trunk-hint = Kliknij pień na dowolnej wysokości albo czubek prostej choinki. Zaznacz go raz z przodu lub z tyłu i raz z prawej lub z lewej.
trunk-remove = Usuń zaznaczenie

captures-title = Nagrania
captures-intro = Gdzie na choince są lampki. Nowe nagrania powstają w aplikacji na telefon.
captures-none = Nie ma jeszcze żadnych nagrań. Zrób pierwsze w aplikacji Rustmas na telefonie: robi zdjęcia choinki z czterech stron, gdy lampki zapalają się po kolei, i znajduje je na zdjęciach.
captures-example = W użyciu jest przykładowy układ. Aby zobaczyć tu własną choinkę, użyj nagrania.
captures-space = Nagrania zajmują { $used }, wolne jest { $free }.
captures-space-used = Nagrania zajmują { $used }.
captures-show-archived = Pokaż zarchiwizowane ({ $count })
captures-hide-archived = Ukryj zarchiwizowane

capture-imported = Zaimportowane pozycje
capture-3d = 3D
capture-2d = 2D
capture-lights = { $count ->
    [one] { $count } lampka
    [few] { $count } lampki
   *[other] { $count } lampek
}
capture-pictures = zdjęcia, { $size }
capture-no-pictures = bez zdjęć
capture-positions-only = tylko pozycje

capture-in-use = W użyciu
capture-changed = Zmienione od zastosowania
capture-damaged = Uszkodzone
capture-active = Trwa nagrywanie
capture-incomplete = Niekompletne: widoki { $done } z { $total }
capture-recalculating = Przeliczanie: { $percent }%
capture-recalculation-failed = Przeliczanie nie powiodło się
capture-to-check = Do sprawdzenia: { $count }
capture-older = Starszy algorytm
capture-archived = W archiwum

capture-use = Użyj tego nagrania
capture-apply-changes = Zastosuj zmiany
capture-open = Otwórz
capture-back = Wróć do nagrań
capture-unknown = Nie ma takiego nagrania. Mogło zostać usunięte.
capture-active-hint = To nagranie jeszcze trwa. Będzie można je obejrzeć i zmienić, gdy odda lampki.

capture-edit = Zmień nazwę
capture-name = Nazwa
capture-description = Opis
capture-save = Zapisz
capture-cancel = Anuluj

capture-positions = Pozycje
capture-positions-incomplete = Pozycje można obliczyć, gdy nagrane są wszystkie widoki. Dokończ nagranie w aplikacji na telefonie.
capture-from-front = Z przodu
capture-from-right = Z prawej
capture-legend-this = to nagranie
capture-legend-in-use = teraz w użyciu
capture-legend-middle = środek
capture-positions-count = { $missing ->
    [0] Lampki z pozycją: wszystkie { $count }
   *[other] Lampki z pozycją: { $count }, bez pozycji: { $missing }
}
capture-download = Pobierz CSV

capture-views = Widoki
capture-view-counts = wykryto { $found }, odrzucono { $rejected }
capture-view-missing = Nie nagrano

capture-middle = Środek choinki
capture-middle-x = Od lewej do prawej:
capture-middle-z = Od przodu do tyłu:
capture-middle-trunk = zaznaczony pień.
capture-middle-lights = w połowie odległości między skrajnymi lampkami.
capture-offset = Przesuń ręcznie
capture-offset-hint = Punkt, który stanie się środkiem. Choinka sięga mniej więcej od −1 do 1.
capture-offset-invalid = Podaj liczby od −1000 do 1000.

capture-calculation = Obliczenia
capture-calculation-pictures = Nowszy algorytm znajduje lampki na zdjęciach. Odrzucone lampki, które znajdzie gdzie indziej, pokażą się ponownie do sprawdzenia.
capture-calculation-detections = Nowszy algorytm oblicza pozycje na podstawie wykrytych lampek.
capture-calculation-no-pictures = To najnowsza wersja możliwa bez zdjęć.
capture-calculation-latest = Wszystko jest już w najnowszej wersji.
capture-calculation-progress = Szukanie lampek: { $done } z { $total } par zdjęć
capture-calculation-cancel = Anuluj
capture-calculation-failed = Ponowne szukanie lampek nie powiodło się i nic się nie zmieniło: { $reason }
capture-recalculate-pictures = Przelicz ze zdjęć
capture-recalculate-detections = Przelicz z wykrytych lampek
capture-recalculate-positions = Tylko pozycje

capture-storage = Miejsce na dysku
capture-storage-pictures = Zdjęcia zajmują { $size }. Bez nich pozycje zostaną, ale nie będzie już można sprawdzać wykrytych lampek.
capture-storage-no-pictures = To nagranie nie ma już zdjęć.
capture-storage-in-use = Aby je zarchiwizować lub usunąć, najpierw użyj innego nagrania.
capture-storage-archived = Aby go użyć lub je zmienić, przywróć je z archiwum.
capture-archive = Archiwizuj
capture-unarchive = Przywróć z archiwum
capture-delete-pictures-ask = Usuń zdjęcia…
capture-delete-pictures = Usuń zdjęcia
capture-delete-pictures-question = Usunąć wszystkie zdjęcia tego nagrania, { $size }? Pozycje zostaną, ale nie będzie już można obejrzeć wykrytych lampek ani znaleźć ich ponownie lepszym algorytmem. Tego nie można cofnąć.
capture-delete-ask = Usuń nagranie…
capture-delete = Usuń nagranie
capture-delete-question = Usunąć to nagranie razem z pozycjami i całą resztą, { $size }? Tego nie można cofnąć.
capture-delete-imported-question = Usunąć te pozycje? Tego nie można cofnąć.
capture-delete-active-question = To nagranie jeszcze trwa! Przerwać je i usunąć wszystko, { $size }? Tego nie można cofnąć.
capture-delete-damaged-question = Usunąć to uszkodzone nagranie z całą zawartością? Tego nie można cofnąć.

done-capture-apply = Lampki używają teraz tego nagrania
done-capture-recalculate = Obliczono pozycje
done-capture-delete = Usunięto nagranie
done-capture-delete-pictures = Usunięto zdjęcia
error-captures-load = Nie udało się wczytać nagrań
error-capture-load = Nie udało się wczytać nagrania
error-capture-apply = Nie udało się użyć nagrania
error-capture-save = Nie udało się zapisać zmiany
error-capture-download = Nie udało się wczytać pozycji
error-capture-recalculate = Nie udało się przeliczyć nagrania
error-capture-cancel = Nie udało się anulować
error-capture-archive = Nie udało się zmienić archiwum
error-capture-delete = Nie udało się usunąć nagrania
error-capture-delete-pictures = Nie udało się usunąć zdjęć

language-title = Język
language-intro = Język tej strony. Animacje są w nim pokazywane tam, gdzie zostały przetłumaczone.
language-automatic = Automatycznie ({ $language })

## Harmonogram

settings-schedule = Harmonogram
schedule = Harmonogram
schedule-intro = Sam włącza i wyłącza lampki. Poza tymi godzinami są wyłączone.
schedule-loading = Wczytywanie harmonogramu…
schedule-zone = Wszystkie godziny są w strefie czasowej lampek: { $zone }.
schedule-follow = Działaj według harmonogramu
schedule-empty = Harmonogram jest pusty
schedule-empty-about = Lampki pokazują to, co wybierzesz, dopóki ich nie wyłączysz.
schedule-add = Dodaj godziny
schedule-paused = Harmonogram jest wstrzymany. Lampki pozostaną bez zmian, dopóki czegoś nie wybierzesz.
schedule-all-off = Wszystkie pozycje są wyłączone, więc harmonogram nic nie robi. Lampki pozostaną bez zmian, dopóki czegoś nie wybierzesz.
schedule-week = Najbliższe siedem dni
schedule-today = Dzisiaj
schedule-from = od { $time }
schedule-to = do { $time }
schedule-times = Godziny
schedule-times-about = Gdy się nakładają, liczy się pozycja wyżej na liście.
schedule-now = Teraz
schedule-on = Włączone
schedule-edit = Edytuj
schedule-up = Wyższy priorytet
schedule-down = Niższy priorytet

schedule-range = { $from } – { $to }
schedule-every-day = Codziennie
schedule-weekdays = Od poniedziałku do piątku
schedule-weekends = Weekendy
schedule-with-weekly = razem z godzinami tygodniowymi
schedule-without-weekly = zamiast godzin tygodniowych

schedule-playing = { $name } gra teraz.
schedule-dark = Lampki są wyłączone.
schedule-until = Według harmonogramu do { $time }
schedule-as-planned = Według harmonogramu
schedule-starts = { $name }: początek { $time }
schedule-nothing-else = W harmonogramie nie ma nic więcej
schedule-held = Zmienione ręcznie, do { $time }
schedule-held-forever = Zmienione ręcznie
schedule-tomorrow = jutro, { $time }
schedule-until-tomorrow = jutra, { $time }
schedule-return = Wróć do harmonogramu
schedule-return-short = Wróć

schedule-edit-title = Edycja godzin
schedule-back = Wróć do harmonogramu
schedule-what = Co ma grać
schedule-one-animation = Jedna animacja, z zapisanymi ustawieniami
schedule-repeats = Powtarzanie
schedule-weekly = Co tydzień
schedule-on-dates = W wybrane dni
schedule-days = Dni tygodnia
schedule-date = Data
schedule-first-date = Pierwszy dzień
schedule-last-date = Ostatni dzień
schedule-last-date-about = Ta sama data oznacza jeden dzień.
schedule-keep-day = Zachowaj też godziny z tego dnia tygodnia
schedule-keep-days = Zachowaj też godziny z tych dni tygodnia
schedule-between = Tylko między tymi datami
schedule-start = Początek
schedule-start-time = Godzina początku
schedule-end = Koniec
schedule-end-time = Godzina końca
schedule-random = Losowy zakres
schedule-exactly = Dokładnie
schedule-starts-at = Początek o { $time }
schedule-starts-between = Początek między { $from } a { $to }
schedule-ends-at = koniec o { $time }
schedule-ends-between = koniec między { $from } a { $to }
schedule-next-day = następnego dnia
schedule-is-random = Dokładna godzina jest losowa.
schedule-is-random-daily = Dokładna godzina jest losowa, każdego dnia inna.
schedule-passed = Te dni już minęły.
schedule-save = Zapisz
schedule-cancel = Anuluj
schedule-delete = Usuń

schedule-invalid = Uzupełnij wszystkie daty i godziny.
schedule-no-days = Wybierz co najmniej jeden dzień.
schedule-last-before-first = Ostatni dzień wypada przed pierwszym.
schedule-too-short = To trwa { $length }, nie dłużej niż oba losowe zakresy razem ({ $ranges }), więc koniec mógłby wypaść przed początkiem.
schedule-no-playlist = Ta playlista już nie istnieje. Wybierz coś innego.
schedule-not-installed = Ta animacja nie jest zainstalowana, więc lampki będą wtedy wyłączone.
schedule-meets = O { $time } styka się z „{ $name }”, ale ma inny losowy zakres, więc może powstać przerwa albo nakładka. Z tym samym zakresem nie będzie przerwy.

done-schedule-save = Harmonogram zapisany
done-schedule-delete = Usunięto z harmonogramu
error-schedule-load = Nie udało się wczytać harmonogramu
error-schedule-check = Nie udało się sprawdzić tych godzin
error-schedule-change = Nie udało się zmienić harmonogramu
error-schedule-stale = Ktoś inny właśnie zmienił harmonogram. Widać go takiego, jaki jest teraz, a Twoja zmiana nie została wprowadzona.
error-schedule-return = Nie udało się wrócić do harmonogramu
error-playlist-scheduled = Harmonogram używa playlisty „{ $name }”. Najpierw go zmień.
