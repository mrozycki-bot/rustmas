# Polish translation for Rustmas Configurator.

-app-name = Konfigurator Rustmas

app-title = { -app-name }

# Views & capture steps
view-front = przód
view-right = prawa strona
view-back = tył
view-left = lewa strona

view-label-front = Przód
view-label-right = Prawa strona
view-label-back = Tył
view-label-left = Lewa strona

step-light-off = zdjęcie z wyłączoną lampką { $index }
step-light-on = zdjęcie z włączoną lampką { $index }
step-reference = zdjęcie referencyjne
step-complete = nic, ponieważ widok jest ukończony

# Screen 1: Server
server-intro = Wyznacza położenie lampek za pomocą aparatu w telefonie. Połącz się z serwerem Rustmas, który musi być dostępny z tego telefonu.
server-address-label = Adres serwera
server-settle-label = Czas oczekiwania po zmianie lampek (milisekundy)
server-settle-hint = Zwiększ tę wartość, jeśli zdjęcia nie nadążają za zmianą lampek.
server-native-camera-label = Użyj natywnego aparatu (blokuje ekspozycję, balans bieli i ostrość, jeśli telefon na to pozwala)
server-camera-hint = Jeśli zdjęcia są słabe lub lampki nie są wykrywane, spróbuj drugiego aparatu.
server-connect = Połącz
server-connecting = Łączenie...
server-invalid-settle = czas oczekiwania musi być liczbą milisekund
server-local-network-denied = { $error }. Aplikacja nie ma uprawnień do sieci lokalnej: włącz je w ustawieniach telefonu

# Screen 2: Sessions
sessions-title = Sesje
sessions-refresh = Odśwież
sessions-server = Serwer
sessions-new-title = Nowe nagrywanie
sessions-kind-3d = 3D: cztery strony choinki
sessions-kind-2d = 2D: lampki rozłożone płasko, jedna strona
sessions-light-count-label = Liczba lampek
sessions-light-count-invalid = Liczba lampek musi wynosić od 1 do { $max }
sessions-debug-images-label = Zachowaj obrazy diagnostyczne
sessions-space-both = Szacowane miejsce: { $required } (dostępne { $available })
sessions-space-required = Szacowane miejsce: { $required }
sessions-space-available = Dostępne miejsce: { $available }
sessions-start = Rozpocznij
sessions-empty = Nie ma jeszcze żadnych sesji.
sessions-state-active = zajmuje lampki
sessions-state-damaged = uszkodzona
sessions-summary-prefix =
    Sesja { $kind }, { $count } { $count ->
        [one] lampka
        [few] lampki
       *[other] lampek
    }.{ " " }
sessions-summary-views =
    Nagrano { $completed } z { $total } { $total ->
        [one] widoku
       *[other] widoków
    }. { $size }{ " " }
sessions-redo-view = powtórz: { $view }
sessions-redo-chosen = Nagraj wybrane widoki ponownie
sessions-resume = Wznów
sessions-result = Wynik
sessions-release = Zwolnij lampki
sessions-delete = Usuń
sessions-delete-confirm = Tak, usuń razem ze wszystkimi zdjęciami (bez możliwości cofnięcia)
sessions-delete-cancel = Nie
sessions-no-physical-endpoints = Serwer nie ma skonfigurowanych fizycznych sterowników lampek. Lampki zapalą się tylko, jeśli są połączone przez API wizualizatora (w przeciwnym razie sprawdź listę `lights` w pliku Rustmas.yaml).

# Screen 3: Capture
capture-view-of = { $view } ({ $index } z { $total })
capture-progress-counts = Lampka { $done } z { $total }, wykryto { $found }
capture-elapsed = Czas: { $elapsed }
capture-eta = Pozostało: { $eta }
capture-stop = Zatrzymaj
capture-stopping = Zatrzymywanie...
capture-start = Start
capture-continue = Kontynuuj
capture-try-again = Spróbuj ponownie
capture-skip-light = Pomiń lampkę { $index }
capture-ok = OK
capture-no-video = brak elementu wideo

# Screen 4: Result
result-title = Sesja { $id }
result-reading = Wczytywanie sesji...
result-computing = Obliczanie pozycji...
result-not-available = Nie można jeszcze obliczyć pozycji: { $reason }
result-missing-views =
    { $count ->
        [one] Nie można jeszcze obliczyć pozycji: brakuje ukończonego widoku: { $views }
       *[other] Nie można jeszcze obliczyć pozycji: brakuje ukończonych widoków: { $views }
    }
result-positions-summary =
    { $found } { $found ->
        [one] lampka ma pozycję
        [few] lampki mają pozycję
       *[other] lampek ma pozycję
    }, { $missing } { $missing ->
        [few] nie mają żadnej
       *[other] nie ma żadnej
    }.
result-view-not-captured = nie nagrano
result-view-completed = wykryto { $detected } z { $total }, pominięto { $skipped }, odrzucono { $rejected }
result-review = Przejrzyj
result-trunk-both = Środek jest w zaznaczonym pniu.
result-trunk-front-only = Patrząc z przodu, środek jest w zaznaczonym pniu. Patrząc z boku, jest w połowie odległości między skrajnymi lampkami: zaznacz pień także w widoku z prawej lub z lewej.
result-trunk-side-only = Patrząc z boku, środek jest w zaznaczonym pniu. Patrząc z przodu, jest w połowie odległości między skrajnymi lampkami: zaznacz pień także w widoku z przodu lub z tyłu.
result-trunk-none = Środek jest w połowie odległości między skrajnymi lampkami. Jeśli pień jest gdzie indziej, zaznacz go.
result-mark-trunk = Zaznacz pień
result-apply = Zastosuj: ustaw jako aktywne punkty
result-back = Powrót do sesji

applied-replaced = Zastąpiono aktywne punkty, jest ich teraz { $count }. Poprzedni plik punktów został skopiowany do { $backup } na serwerze
applied-reloaded = Uruchomiono ponownie animację { $animation }
applied-turned-off = Nie udało się uruchomić animacji { $animation } z nowymi punktami, więc została wyłączona: { $reason }
applied-visualizer-hint = Wizualizator otwarty w przeglądarce wymaga odświeżenia strony, aby pokazać nowe pozycje

# Screen 5: Review
review-back = Wstecz
review-view-heading = Widok: { $view }
review-loading = Wczytywanie zdjęcia...
review-outdated = W międzyczasie ten widok został nagrany ponownie; wyświetlono nowe wykrycia
review-counts = wykryto { $found }, nie wykryto { $missing }, odrzucono { $rejected }
review-hint = Zielone: wykryte. Czerwone: niewykryte. Przekreślone: odrzucone. Stuknij zielony okrąg, aby odrzucić wykrycie (np. odbicie lub ruch), lub przekreślony, aby je przywrócić.
review-one-by-one = Lampka po lampce

# Marking the trunk
trunk-heading = Pień, { $view }
trunk-done = Gotowe
trunk-remove = Usuń
trunk-saving = Zapisywanie...
trunk-marked = zaznaczony
trunk-not-marked = niezaznaczony
trunk-outdated = W międzyczasie ten widok został nagrany ponownie; wyświetlono nowe zdjęcie
trunk-hint = Stuknij pień na dowolnej wysokości. Jeśli go nie widać, a choinka stoi prosto, stuknij jej czubek. Zaznacz go na jednym zdjęciu z przodu lub z tyłu i na jednym z prawej lub z lewej. Stuknij ponownie, aby przesunąć zaznaczenie, a potem stuknij Gotowe i zastosuj.

# Screen 6: single lights
lights-heading = Lampka { $index } (od 0 do { $last })
lights-found = Wykryta (pewność { $confidence }%)
lights-rejected = Odrzucona (pewność { $confidence }%)
lights-not-found = Niewykryta (pewność { $confidence }%)
lights-skipped = Pominięta: brak zdjęcia
lights-previous = Poprzednia
lights-next = Następna
lights-reject = Odrzuć
lights-restore = Przywróć
lights-close-up = Zbliżenie
lights-whole = Całe zdjęcie
lights-loading = Wczytywanie zdjęcia...
lights-hint = Zdjęcie z włączoną tylko tą lampką. Zielone: wykrycie jest używane. Czerwone: niewykryta lub odrzucona. Odrzuć wykrycie, które nie jest tą lampką (np. odbicie lub ruch).

# Aiming & directions
side-front = od przodu
side-right = z prawej strony (90 stopni przeciwnie do ruchu wskazówek zegara wokół choinki względem przodu)
side-back = od tyłu (naprzeciwko przodu)
side-left = z lewej strony (90 stopni zgodnie z ruchem wskazówek zegara wokół choinki względem przodu)

aim-position = Ustaw telefon tak, aby uchwycić lampki, i potem go nie poruszaj. Wszystkie lampki są włączone. Naciśnij Start, gdy wszystko będzie gotowe.
aim-position-side = Ustaw telefon tak, aby uchwycić lampki { $side }, i potem go nie poruszaj. Wszystkie lampki są włączone. Naciśnij Start, gdy wszystko będzie gotowe.
aim-camera-reopened = Aparat został otwarty ponownie i może nie być tym samym co wcześniej. Sprawdź, czy telefon jest dokładnie w tym samym miejscu: wszystkie zdjęcia jednego widoku muszą być zrobione z jednego punktu. (Jeśli nie, zatrzymaj nagrywanie: wznowienie nagra ten widok od nowa.) Naciśnij Kontynuuj, gdy wszystko będzie gotowe.

# Spoiled off-picture reasons
spoiled-unknown = nic nie wiadomo o zdjęciu z wyłączonymi lampkami
spoiled-camera-reopened = aparat został otwarty ponownie
spoiled-user-asked = coś mogło się zmienić podczas oczekiwania na odpowiedź
spoiled-too-old = minęła ponad minuta od zdjęcia z wyłączonymi lampkami

# Driver events
event-session-recovered = Sesja została utworzona, mimo że odpowiedź zaginęła: { $session }
event-session-already-active = Sesja jest już aktywna. Upewnij się, że nic innego jej nie nagrywa
event-debug-images-unavailable = Sesja została utworzona bez obrazów diagnostycznych i nie można już tego zmienić
event-view-already-complete =
    Widok „{ $view }” jest już ukończony (wykryto { $detected } z { $total } { $total ->
        [one] lampki
       *[other] lampek
    })
event-unfinished-view-redone = Ponowne nagrywanie widoku „{ $view }” nie zostało ukończone, więc jest wykonywane teraz
event-camera-reopening = Ponowne otwieranie aparatu
event-picture-failed = Nie można zrobić zdjęcia: { $reason }
event-light-skipped = Pominięto lampkę { $index } w widoku „{ $view }”
event-light-giving-up =
    Nie udało się włączyć lampki { $index } w { $attempts } { $attempts ->
        [one] próbie
       *[other] próbach
    }: { $error }
event-retaking = Ponowne wykonywanie obu zdjęć lampki { $index }, ponieważ { $reason }
event-lights-not-set = Nie udało się ustawić lampek dla kroku „{ $step }”: { $reason }
event-cannot-set-lights = Nie można ustawić lampek dla kroku „{ $step }”: { $error }. Ponowna próba...
event-taking-lights-again = Ponowne przejmowanie sterowania lampkami
event-looking-again = Ponowne sprawdzanie sesji: { $error }
event-step-refused = Krok „{ $step }” w widoku „{ $view }”: { $error }
event-start-refused = Rozpoczynanie widoku „{ $view }”: { $error }
event-trying-again = { $error }. Ponowna próba...
event-listing-failed = Pobieranie listy sesji: { $error }
event-create-failed = Tworzenie sesji: { $error }
event-outage-begun = { $error }. Ponowne próby do skutku
event-outage-continues = Wciąż brak odpowiedzi po { $seconds } s: { $error }
event-outage-over = Serwer znów odpowiada
event-view-complete = Widok „{ $view }” jest gotowy: wykryto { $detected } z { $total }, pominięto { $skipped }
event-skipped-lights = Pominięte lampki w widoku „{ $view }”: { $lights }
event-skipped-lights-unknown = Niektóre lampki w widoku „{ $view }” zostały pominięte (nie wiadomo które: { $error })
event-few-lights-found = W widoku „{ $view }” wykryto mniej niż połowę lampek. Jeśli to niespodziewane, sprawdź, czy lampki działają, obejrzyj zdjęcie referencyjne i nagraj ten widok ponownie
event-lights-released = Zwolniono lampki
event-could-not-release = Nie udało się zwolnić lampek: { $error }. Serwer zwolni je sam po przekroczeniu czasu bezczynności

# Driver problems
problem-camera-cannot-open = Nie można otworzyć aparatu: { $reason }. Sprawdź go, ale nie poruszaj telefonu, ponieważ wszystkie zdjęcia jednego widoku muszą być zrobione z tego samego miejsca
problem-view-lost = { $reason }. Widok „{ $view }” musi zostać nagrany od nowa, od pierwszej lampki
problem-camera-changed = { $reason }. To może być inny aparat, a jego zdjęć nie można mieszać z wcześniejszymi: widok „{ $view }” musi zostać nagrany od nowa, od pierwszej lampki
problem-lights-busy = Nie można przejąć lampek: { $error }. Zwolnij drugą sesję albo poczekaj, aż odda lampki
problem-lights-cannot-turn-on = Nie można włączyć lampek: { $error }. Sprawdź je
problem-lights-cannot-turn-on-conflicts = Nie można włączyć lampek: { $error }
problem-backend-keeps-failing = Serwer wciąż zgłasza błąd: { $error }
problem-lights-cannot-be-set = Nie można ustawić lampek: { $error }. Sprawdź je
problem-view-cannot-start = Nie można rozpocząć widoku „{ $view }”: { $error }
problem-view-keeps-being-replaced = Rozpoczęty widok jest wciąż zastępowany. Czy coś innego nagrywa tę sesję?
problem-lights-cannot-be-set-for = Nie można ustawić lampek dla kroku „{ $step }” w widoku „{ $view }”: { $error }. Sprawdź je
problem-requests-keep-failing = Żądania dla kroku „{ $step }” w widoku „{ $view }” wciąż kończą się błędem: { $error }
problem-backend-keeps-refusing = Serwer wciąż odrzuca krok „{ $step }” w widoku „{ $view }”: { $error }. Czy coś innego z niego korzysta albo limit bezczynności jest bardzo krótki?
problem-picture-too-large = Zdjęcie dla kroku „{ $step }” w widoku „{ $view }” zostało odrzucone jako zbyt duże: { $error }. Popraw to, nie poruszając telefonu
problem-upload-keeps-failing = Wysyłanie wciąż się nie udaje: { $error }. Sprawdź aparat, nie poruszając telefonu, oraz serwer
problem-pictures-retaken-often = Zdjęcia lampki { $index } w widoku „{ $view }” muszą być wciąż powtarzane, ponieważ { $reason }. Sprawdź aparat, lampki, sieć i serwer, nie poruszając telefonu

# Camera descriptions & lock names
camera-name-back = tylny
camera-name-front = przedni
camera-lock-exposure = ekspozycja
camera-lock-white-balance = balans bieli
camera-lock-focus = ostrość

camera-desc-native = { $width }×{ $height } ({ $name })
camera-desc-webview = { $width }×{ $height }
camera-desc-webview-scaled = { $width }×{ $height } → { $uploadWidth }×{ $uploadHeight }
camera-locks-none = · wszystko auto
camera-locks-all = · zablokowane: { $locked }
camera-locks-partial = · zablokowane: { $locked } · auto: { $automatic }

# Camera & plugin errors
camera-err-no-window = brak okna przeglądarki
camera-err-no-document = brak dokumentu
camera-err-no-canvas-2d = element canvas nie ma kontekstu 2D
camera-err-no-media-devices = widok sieciowy nie ma dostępu do aparatu
camera-err-no-pictures = aparat nie dostarcza obrazu
camera-err-no-video-track = aparat nie ma ścieżki wideo
camera-err-jpeg-encode = nie udało się zakodować zdjęcia jako JPEG
camera-err-timeout-locking = blokowanie trwało dłużej niż { $seconds } s
camera-err-timeout-video = uruchamianie wideo trwało dłużej niż { $seconds } s
camera-err-timeout-frame = oczekiwanie na kolejną klatkę przekroczyło { $seconds } s
camera-err-permission-android = Brak uprawnień do aparatu. Zezwól tej aplikacji na dostęp do aparatu w ustawieniach telefonu (Ustawienia, Aplikacje, { -app-name }, Uprawnienia), a następnie spróbuj ponownie
camera-err-permission-ios = Brak uprawnień do aparatu. Zezwól tej aplikacji na dostęp do aparatu w ustawieniach telefonu (Ustawienia, { -app-name }, Aparat), a następnie spróbuj ponownie
camera-err-not-found = To urządzenie nie ma aparatu, którego można użyć
camera-err-in-use = Nie można użyć aparatu: prawdopodobnie korzysta z niego inna aplikacja. Zamknij ją i spróbuj ponownie
camera-err-no-desktop-native = na komputerze nie ma natywnego aparatu
camera-err-no-camera = to urządzenie nie ma aparatu
camera-err-no-stream-config = aparat nie udostępnia konfiguracji strumienia
camera-err-disconnected = aparat został rozłączony
camera-err-device-error = błąd aparatu (kod { $code })
camera-err-did-not-open = nie udało się otworzyć aparatu
camera-err-configure-failed = nie udało się skonfigurować aparatu
camera-err-not-configured = aparat nie został skonfigurowany
camera-err-no-usable-size = aparat nie ma obsługiwanej rozdzielczości
camera-err-preview-failed = nie udało się wyświetlić podglądu
camera-err-cannot-use = nie można użyć aparatu
camera-err-cannot-deliver-frames = aparat nie może dostarczać klatek
camera-err-not-open = aparat nie jest otwarty
camera-err-frame-no-picture = klatka nie zawiera obrazu
camera-err-encode-failed = nie udało się zakodować zdjęcia
camera-err-encode-failed-detail = nie udało się zakodować zdjęcia: { $detail }
camera-err-closed = aparat został zamknięty
camera-err-open-failed = nie udało się otworzyć aparatu
camera-err-no-picture = brak zdjęcia

# Core & settings errors
error-no-server = nie podano jeszcze adresu serwera
error-not-an-address = nieprawidłowy adres: { $detail }
error-expected-address = oczekiwano adresu takiego jak http://192.168.1.10:8081/
error-settle-too-large = czas oczekiwania może wynosić maksymalnie 10000 milisekund
error-cannot-save-settings = nie można zapisać ustawień: { $detail }
error-capture-already-running = nagrywanie jest już w toku
error-cannot-start-capture = nie można rozpocząć nagrywania: { $detail }
error-picture-not-base64 = zdjęcie nie jest zakodowane w base64: { $detail }
error-picture-not-jpeg = zdjęcie nie jest plikiem JPEG
error-picture-wrong-size = zdjęcie ma rozmiar { $actualWidth }x{ $actualHeight }, a nie podane { $expectedWidth }x{ $expectedHeight }
error-app-gone = aplikacja przestała odpowiadać

error-no-answer = brak odpowiedzi od serwera: { $detail }
error-api = { $message } (HTTP { $status })
error-api-too-large = { $message } (HTTP 413). Odwrotne proxy przed serwerem może wymagać większego limitu rozmiaru żądania (dla nginx: client_max_body_size 15m)
error-api-missing-views =
    { $count ->
        [one] brakuje ukończonego widoku: { $views } (HTTP { $status })
       *[other] brakuje ukończonych widoków: { $views } (HTTP { $status })
    }
error-unexpected = nieoczekiwana odpowiedź (HTTP { $status }): { $detail }
error-unexpected-too-large = nieoczekiwana odpowiedź (HTTP 413): { $detail }. Odwrotne proxy przed serwerem może wymagać większego limitu rozmiaru żądania (dla nginx: client_max_body_size 15m)
error-unexpected-client = nieoczekiwana odpowiedź (HTTP { $status }): { $detail }. Sprawdź, czy adres serwera wskazuje na serwer Rustmas
error-invalid-session-id = "{ $id }" nie jest identyfikatorem sesji

error-cmd-create-client = nie można utworzyć klienta: { $detail }
error-cmd-list-sessions = nie można pobrać listy sesji: { $detail }
error-cmd-read-session = nie można odczytać sesji: { $detail }
error-cmd-delete-session = nie można usunąć sesji: { $detail }
error-cmd-release-lights = nie można zwolnić lampek: { $detail }
error-cmd-compute-positions = nie można obliczyć pozycji: { $detail }
error-cmd-apply-positions = nie można zastosować pozycji: { $detail }
error-cmd-read-detections = nie można odczytać wykryć: { $detail }
error-cmd-read-reference = nie można odczytać zdjęcia referencyjnego: { $detail }
error-cmd-read-light-picture = nie można odczytać zdjęcia lampki: { $detail }
error-cmd-reject-detections = nie można odrzucić wykryć: { $detail }
error-cmd-restore-detections = nie można przywrócić wykryć: { $detail }
error-cmd-mark-trunk = nie można zapisać położenia pnia: { $detail }
