const LANG_KEY = "sc_lang_v1";
const initialLang = localStorage.getItem(LANG_KEY) || "en";
const BUILTIN_LOCALES = {
    pl: {
    "_meta":  {
                  "name":  "Polski"
              },
    "audio.autoLeveling":  "Automatyczne wyrównywanie głośności mikrofonu (AGC)",
    "audio.clearShort":  "Wyczyść",
    "audio.deafenHotkey":  "Globalny skrót — wyciszenie ogólne (Deafen)",
    "audio.devices":  "Urządzenia",
    "audio.disabled":  "Wyłączone",
    "audio.input":  "Mikrofon (Wejście)",
    "audio.masterGain":  "Głośność ogólna rozmówców (Master)",
    "audio.micGain":  "Wzmocnienie mikrofonu",
    "audio.micTestActive":  "Test aktywny — słyszysz siebie (nie nadajesz na kanał)",
    "audio.micTestHint":  "Odsłuch lokalny z wyłączonym wysyłaniem głosu do innych.",
    "audio.micTestStart":  "Testuj mikrofon",
    "audio.micTestStop":  "Zatrzymaj test",
    "audio.muteHotkey":  "Globalny skrót — wyciszenie mikrofonu (Mute)",
    "audio.nsEnabled":  "Tłumienie szumów tła (RNNoise / nnnoiseless)",
    "audio.output":  "Słuchawki / Głośniki (Wyjście)",
    "audio.pressKey":  "Wciśnij klawisz…",
    "audio.ptt":  "Push-to-Talk (PTT)",
    "audio.pttHint":  "Przytrzymaj wybrany klawisz, aby mówić (podtrzymanie 200 ms po puszczeniu).",
    "audio.pttKey":  "Klawisz Push-to-Talk (działa globalnie, również w grach)",
    "audio.recordKey":  "Nagraj klawisz",
    "audio.recordShort":  "Nagraj",
    "audio.refresh":  "Odśwież listę",
    "audio.sfxChannelOnly":  "Powiadomienia o wejściu/wyjściu tylko na moim kanale",
    "audio.sfxEnabled":  "Włącz dźwięki zdarzeń (wejście, wyjście, mute, czat)",
    "audio.sfxTitle":  "Dźwięki akcji (SFX)",
    "audio.sfxVol":  "Głośność dźwięków SFX",
    "audio.speechGuard":  "Redukcja klikniec i szurania",
    "audio.sysDefault":  "Domyślne systemowe",
    "audio.vad":  "Aktywacja głosem (VAD)",
    "audio.vadHint":  "Ustaw znacznik tuż powyżej szumu tła — gdy pasek go przekroczy, mikrofon nadaje.",
    "audio.vadHintLive":  "Ustaw żółty znacznik tuż powyżej szumu tła — gdy pasek go przekroczy, mikrofon nadaje.",
    "audio.vadHintOffline":  "Ustaw znacznik tuż powyżej szumu tła. Połącz się z serwerem, aby widzieć pasek na żywo.",
    "audio.vadOff":  "Wył. (ciągły)",
    "audio.vadThreshold":  "Próg bramki szumów",
    "audio.volumeNs":  "Głośność i tłumienie tła",
    "bmc.support":  "Wesprzyj SquadTalk (Buy Me a Coffee)",
    "btn.authorize":  "Autoryzuj",
    "btn.banPermanent":  "Zbanuj trwale",
    "btn.cancel":  "Anuluj",
    "btn.changeAvatar":  "Zmień awatar",
    "btn.clearLogs":  "Wyczyść logi",
    "btn.confirmDelete":  "Potwierdź usunięcie",
    "btn.create":  "Utwórz",
    "btn.defaults":  "Domyślne",
    "btn.deleteChannel":  "Usuń kanał",
    "btn.done":  "Gotowe",
    "btn.join":  "Wejdź",
    "btn.joinChannel":  "Dołącz do kanału",
    "btn.kick":  "Wyrzuć",
    "btn.kickDots":  "Wyrzuć…",
    "btn.move":  "Przenieś",
    "btn.remove":  "Usuń",
    "btn.removeAvatar":  "Usuń awatar",
    "btn.send":  "Wyślij",
    "chat.attachTitle":  "Załącz obraz (PNG/JPG/WebP/GIF)",
    "chat.connectPrompt":  "Połącz się z serwerem, aby pisać na czacie.",
    "chat.empty":  "Brak wiadomości.",
    "chat.inputPh":  "Wiadomość lub Ctrl+V, aby wkleić obraz...",
    "chat.placeholderChannel":  "Napisz na kanale...",
    "chat.placeholderServer":  "Napisz na serwerze...",
    "ctx.connectServer":  "Połącz z serwerem",
    "ctx.copyChannelId":  "Kopiuj ID kanału (#{id})",
    "ctx.deafen":  "Wycisz dźwięk",
    "ctx.joinChannel":  "Wejdź na kanał",
    "ctx.kickFromServer":  "Wyrzuć z serwera…",
    "ctx.moveToChannel":  "Przenieś do kanału",
    "ctx.muteMic":  "Wycisz mikrofon",
    "ctx.newChannel":  "Nowy kanał…",
    "ctx.resetVolume":  "Przywróć głośność (100%)",
    "ctx.undeafen":  "Włącz dźwięk",
    "ctx.unmuteMic":  "Włącz mikrofon",
    "details.channelId":  "ID kanału",
    "details.channelsCount":  "Kanały",
    "details.codec":  "Kodek",
    "details.kindChannel":  "Kanał",
    "details.kindServer":  "Serwer",
    "details.localVolume":  "Głośność lokalna",
    "details.members":  "Uczestnicy",
    "details.no":  "Nie",
    "details.noiseSuppression":  "Tłumienie tła",
    "details.offlineHint":  "Połącz się z serwerem, aby zobaczyć kanały i użytkowników.",
    "details.offlineSub":  "Rozłączono",
    "details.passwordProtected":  "Ochrona hasłem",
    "details.role":  "Rola",
    "details.securedBy":  "Szyfrowanie TLS 1.3 + tożsamość Ed25519",
    "details.usersOnline":  "Użytkownicy online",
    "details.voiceChannel":  "Kanał głosowy",
    "details.voiceLevel":  "Poziom głosu",
    "details.yes":  "Tak",
    "details.yourProfile":  "Twój profil",
    "details.yourRole":  "Twoja rola",
    "fav.remove":  "Usuń z Ulubionych",
    "fav.tlsPinned":  "TLS przypięty",
    "favorites.empty":  "Kliknij ☆ obok adresu serwera, aby zapisać.",
    "favorites.label":  "Ulubione",
    "log.audioDevicesErr":  "Nie udało się pobrać urządzeń audio: {err}",
    "log.avatarSaved":  "Zapisano własny awatar.",
    "log.connected":  "Połączono z {server} jako {nick}.",
    "log.connecting":  "Łączenie z {server} jako {nick}...",
    "log.connectTimeout":  "Przekroczono czas oczekiwania na połączenie.",
    "log.connectToSend":  "Połącz się z serwerem, aby wysyłać wiadomości.",
    "log.copiedChannelId":  "Skopiowano ID kanału: {id}",
    "log.disconnectFirst":  "Najpierw się rozłącz, aby przełączyć na inny serwer.",
    "log.favRemoved":  "Usunięto {addr} z Ulubionych.",
    "log.imgOnlyAllowed":  "Dozwolone są wyłącznie obrazy PNG, JPEG, WebP i GIF.",
    "log.imgReadErr":  "Nie udało się odczytać wybranego obrazu.",
    "log.ready":  "Gotowe.",
    "log.runViaTauri":  "Uruchom aplikację przez `cargo tauri dev`.",
    "log.tlsPinned":  "Przypięto odcisk TLS dla {server}.",
    "modal.adminTitle":  "Autoryzacja administratora",
    "modal.adminTokenLabel":  "Token administratora (z konsoli serwera lub admin_token.txt)",
    "modal.channelDesc":  "Opis (opcjonalny)",
    "modal.channelLimit":  "Limit osób (0 = brak)",
    "modal.channelName":  "Nazwa kanału",
    "modal.channelPass":  "Hasło (opcjonalne)",
    "modal.kickReason":  "Powód (opcjonalny)",
    "modal.kickReasonPh":  "np. Naruszenie regulaminu",
    "modal.kickTitle":  "Wyrzuć: {nick} (#{id})",
    "modal.kickUser":  "Wyrzuć użytkownika",
    "modal.newChannelTitle":  "Nowy kanał",
    "modal.pwDefaultTitle":  "Hasło do kanału",
    "modal.pwLabel":  "Podaj hasło",
    "modal.pwTitle":  "Hasło do kanału: {channel}",
    "p2p.addrPh":  "Twój adres IP:port (np. 192.168.1.10:4433)",
    "p2p.badgeTitle":  "Szyfrowanie End-to-End (X25519 + ChaCha20-Poly1305)",
    "p2p.btnTitle":  "Tryb P2P (E2EE) — Utwórz pokój lub dołącz przez Invite Code",
    "p2p.copied":  "Invite Code skopiowany do schowka.",
    "p2p.copyBtn":  "Kopiuj kod",
    "p2p.createBtn":  "Generuj Invite Code",
    "p2p.createHead":  "Utwórz pokój P2P (generuj Invite Code)",
    "p2p.decodeBtn":  "Sprawdź kod",
    "p2p.errPrefix":  "Błąd: {err}",
    "p2p.generated":  "Kod P2P (E2EE) wygenerowany.",
    "p2p.inPh":  "Wklej kod ST-P2P-...",
    "p2p.joinHead":  "Dołącz przez Invite Code",
    "p2p.outPh":  "Wygenerowany kod ST-P2P-...",
    "p2p.passTag":  " [hasło]",
    "p2p.ready":  "🔒 E2EE gotowe — Pokój: {room} ({addr}){pass}",
    "p2p.requirePass":  "Wymagaj hasła",
    "p2p.roomPh":  "Nazwa pokoju (np. Squad)",
    "p2p.title":  "Tryb P2P — Szyfrowanie E2EE 🔒",
    "pane.channels":  "Kanały",
    "pane.details":  "Szczegóły",
    "pane.newChannelTitle":  "Utwórz nowy kanał (Admin)",
    "role.admin":  "Administrator",
    "role.adminKey":  "Administrator (klucz)",
    "role.user":  "Użytkownik",
    "sb.add":  "Dodaj",
    "sb.btnTitle":  "Soundboard (lokalne pliki WAV)",
    "sb.defaultClip":  "Klip",
    "sb.monitor":  "Odsłuch lokalny",
    "sb.namePh":  "Nazwa (np. Fanfary)",
    "sb.pathPh":  "Pełna ścieżka do .wav (np. C:\\audio\\klip.wav)",
    "sb.remove":  "Usuń",
    "sb.stop":  "■ Stop",
    "sb.title":  "Soundboard (WAV)",
    "sb.volume":  "Głośność:",
    "settings.accentColor":  "Własny kolor akcentu",
    "settings.accentHint":  "Zmienia kolor przycisków, aktywnych zakładek i obwódek w całym SquadTalk.",
    "settings.bgHint":  "Własny kolor tła (panele dobierają się automatycznie).",
    "settings.bgPreset":  "Kolor tła",
    "settings.langHint":  "Nowe języki dodasz przez wrzucenie pliku .json do folderu locales/.",
    "settings.languageLabel":  "Język interfejsu",
    "settings.tabAppearance":  "Wygląd i kolory",
    "settings.tabAudio":  "Audio",
    "settings.tabLanguage":  "Język",
    "settings.themePreset":  "Motyw kolorystyczny",
    "settings.title":  "Ustawienia",
    "settings.trayIcons":  "Ikona w zasobniku (Tray)",
    "settings.trayIdle":  "Kolor ikony: cisza (Idle)",
    "settings.traySpeaking":  "Kolor ikony: mówienie (Speaking)",
    "splitter.hTitle":  "Zmień wysokość panelu",
    "splitter.vTitle":  "Zmień szerokość panelu",
    "status.adminActive":  "Masz aktywne stałe uprawnienia administratora",
    "status.connected":  "Połączono: {server} · {nick}",
    "status.connectedShort":  "Połączono",
    "status.connectingTo":  "Łączenie z {server}...",
    "status.disabled":  "Wyłączone",
    "status.disconnected":  "Rozłączono",
    "status.enabledNs":  "Włączone (RNNoise)",
    "status.tlsPinned":  "TLS przypięty",
    "status.txModeTitle":  "Tryb transmisji (kliknij, aby otworzyć Ustawienia)",
    "tab.channelChat":  "Czat kanału",
    "tab.events":  "Zdarzenia",
    "tab.serverChat":  "Czat serwera",
    "topbar.admin":  "Admin",
    "topbar.adminTitle":  "Zaloguj jako administrator (token)",
    "topbar.connect":  "Połącz",
    "topbar.connecting":  "Łączenie...",
    "topbar.deafenTitle":  "Wycisz / włącz dźwięk",
    "topbar.disconnect":  "Rozłącz",
    "topbar.favTitle":  "Dodaj / usuń z Ulubionych",
    "topbar.mic":  "Mic Mute",
    "topbar.muteTitle":  "Wycisz / włącz mikrofon",
    "topbar.nick":  "Nick",
    "topbar.nickTitle":  "Twój widoczny nick",
    "topbar.server":  "Serwer",
    "topbar.serverTitle":  "Adres serwera (IP:PORT lub domena:PORT)",
    "topbar.settings":  "Ustawienia",
    "topbar.settingsTitle":  "Ustawienia audio, wyglądu i języka",
    "topbar.sound":  "Away",
    "tree.offline":  "Offline",
    "user.active":  "Aktywny",
    "user.deafened":  "Wyciszony dźwięk",
    "user.deafenedShort":  "głuchy",
    "user.muted":  "Wyciszony mikrofon",
    "user.mutedShort":  "wycisz.",
    "user.you":  "Ty",
    "sb.pickBtn":  "Wybierz .wav",
    "sb.empty":  "Brak klipów. Kliknij Wybierz .wav albo przeciągnij plik .wav na to okno.",
    "p2p.errNoAddr":  "Nie udało się wykryć adresu hosta.",
    "sb.hotkeyPress":  "Naciśnij kombinację (Esc = anuluj, Backspace = wyczyść)",
    "sb.hotkeySet":  "Przypisz kombinację klawiszy",
    "p2p.codeOk":  "Kod OK:",
    "p2p.relayCreated":  "Pokój zarejestrowany na relayu:",
    "p2p.relayJoined":  "Połączono z relayem:",
    "sb.hotkeyBtn":  "Skrót",
    "p2p.errorPrefix":  "Błąd:",
    "p2p.lanCreated":  "Wygenerowano kod LAN/bezpośredni:",
    "settings.defaults":  "Domyślne",
    "settings.done":  "Gotowe",
    "conn.connect":  "Połącz",
    "settings.devices":  "Urządzenia",
    "audio.noiseSuppress":  "Tłumienie szumów (Noise Suppression)",
    "settings.refreshList":  "Odśwież listę",
    "audio.txMode":  "Tryb nadawania",
    "settings.speechGuard":  "Click \u0026 rustle reduction (SpeechGuard)",
    "settings.micTestHint":  "Blokuje nadawanie TX na czas testu.",
    "settings.micTest":  "Mic Test (Loopback)",
    "settings.spkOutput":  "Słuchawki / Głośniki (Wyjście)",
    "settings.micInput":  "Mikrofon (Wejście)",
    "audio.sysDefaultNamed":  "Domyślne urządzenie systemowe",
    "fav.empty":  "Brak ulubionych serwerów. Kliknij gwiazdkę przy połączeniu, aby dodać.",
    "settings.masterVol":  "Głośność ogólna rozmówców (Master)",
    "settings.agc":  "Auto-leveling (AGC — wyrównywanie głośności przed enkoderem)",
    "settings.micBoost":  "Wzmocnienie mikrofonu",
    "audio.hotkeysTitle":  "Globalne skróty (Mute / Deafen)",
    "audio.hotkeyPlaceholder":  "Brak (kliknij, aby przypisać)",
    "conn.save":  "Zapisz",
    "conn.passwordOpt":  "Hasło (opcj.)",
    "conn.passwordTitle":  "Hasło serwera (opcjonalnie)",
    "fav.savePassword":  "Zapisz hasło",
    "fav.savePasswordTitle":  "Zapisz hasło serwera w ulubionych",
        "update.title": "Aktualizacje",
    "update.currentVersion": "Wersja",
    "update.checkBtn": "Sprawdź aktualizacje",
    "update.applyBtn": "Zainstaluj aktualizację",
    "update.checking": "Sprawdzanie aktualizacji...",
    "update.available": "Dostępna wersja: {version}",
    "update.upToDate": "Masz najnowszą wersję.",
    "update.notFound": "Nie znaleziono opublikowanego wydania (404).",
    "update.checkFailed": "Błąd sprawdzania aktualizacji: {error}",
    "update.applying": "Pobieranie i instalacja aktualizacji...",
    "update.started": "Uruchomiono aktualizację. Aplikacja zamknie się, aby zastosować zmiany.",
    "update.downloadNotFound": "Nie można pobrać wydania (404).",
    "update.applyFailed": "Aktualizacja nie powiodła się: {error}",
},
    en: {
    "_meta":  {
                  "name":  "English"
              },
    "audio.autoLeveling":  "Automatic microphone gain leveling (AGC)",
    "audio.clearShort":  "Clear",
    "audio.deafenHotkey":  "Global hotkey — Deafen audio",
    "audio.devices":  "Devices",
    "audio.disabled":  "Disabled",
    "audio.input":  "Microphone (Input)",
    "audio.masterGain":  "Master Output Volume",
    "audio.micGain":  "Microphone Gain",
    "audio.micTestActive":  "Test active — hearing yourself (not transmitting to channel)",
    "audio.micTestHint":  "Local loopback monitoring with voice transmission blocked.",
    "audio.micTestStart":  "Test microphone",
    "audio.micTestStop":  "Stop test",
    "audio.muteHotkey":  "Global hotkey — Mute microphone",
    "audio.nsEnabled":  "Background noise suppression (RNNoise / nnnoiseless)",
    "audio.output":  "Headphones / Speakers (Output)",
    "audio.pressKey":  "Press a key…",
    "audio.ptt":  "Push-to-Talk (PTT)",
    "audio.pttHint":  "Hold the selected key to talk (200 ms release delay).",
    "audio.pttKey":  "Push-to-Talk Key (works globally, including in games)",
    "audio.recordKey":  "Record key",
    "audio.recordShort":  "Record",
    "audio.refresh":  "Refresh list",
    "audio.sfxChannelOnly":  "Join/leave notifications only in my channel",
    "audio.sfxEnabled":  "Enable event sounds (join, leave, mute, chat)",
    "audio.sfxTitle":  "Action Sounds (SFX)",
    "audio.sfxVol":  "SFX Volume",
    "audio.speechGuard":  "Click \u0026 rustle reduction",
    "audio.sysDefault":  "System default",
    "audio.vad":  "Voice Activity (VAD)",
    "audio.vadHint":  "Set the marker just above background noise — mic transmits when the bar crosses it.",
    "audio.vadHintLive":  "Set the yellow marker just above background noise — mic transmits when the bar crosses it.",
    "audio.vadHintOffline":  "Set the marker just above background noise. Connect to a server to see the live meter.",
    "audio.vadOff":  "Off (continuous)",
    "audio.vadThreshold":  "Noise Gate Threshold",
    "audio.volumeNs":  "Volume \u0026 Noise Suppression",
    "bmc.support":  "Support SquadTalk (Buy Me a Coffee)",
    "btn.authorize":  "Authorize",
    "btn.banPermanent":  "Ban permanently",
    "btn.cancel":  "Cancel",
    "btn.changeAvatar":  "Change avatar",
    "btn.clearLogs":  "Clear logs",
    "btn.confirmDelete":  "Confirm delete",
    "btn.create":  "Create",
    "btn.defaults":  "Defaults",
    "btn.deleteChannel":  "Delete channel",
    "btn.done":  "Done",
    "btn.join":  "Join",
    "btn.joinChannel":  "Join channel",
    "btn.kick":  "Kick",
    "btn.kickDots":  "Kick…",
    "btn.move":  "Move",
    "btn.remove":  "Remove",
    "btn.removeAvatar":  "Remove avatar",
    "btn.send":  "Send",
    "chat.attachTitle":  "Attach image (PNG/JPG/WebP/GIF)",
    "chat.connectPrompt":  "Connect to a server to chat.",
    "chat.empty":  "No messages.",
    "chat.inputPh":  "Message or Ctrl+V to paste image...",
    "chat.placeholderChannel":  "Message channel...",
    "chat.placeholderServer":  "Message server...",
    "ctx.connectServer":  "Connect to server",
    "ctx.copyChannelId":  "Copy channel ID (#{id})",
    "ctx.deafen":  "Deafen audio",
    "ctx.joinChannel":  "Join channel",
    "ctx.kickFromServer":  "Kick from server…",
    "ctx.moveToChannel":  "Move to channel",
    "ctx.muteMic":  "Mute microphone",
    "ctx.newChannel":  "New channel…",
    "ctx.resetVolume":  "Reset volume (100%)",
    "ctx.undeafen":  "Undeafen audio",
    "ctx.unmuteMic":  "Unmute microphone",
    "details.channelId":  "Channel ID",
    "details.channelsCount":  "Channels",
    "details.codec":  "Codec",
    "details.kindChannel":  "Channel",
    "details.kindServer":  "Server",
    "details.localVolume":  "Local volume",
    "details.members":  "Participants",
    "details.no":  "No",
    "details.noiseSuppression":  "Noise suppression",
    "details.offlineHint":  "Connect to a server to inspect channels and users.",
    "details.offlineSub":  "Disconnected",
    "details.passwordProtected":  "Password protection",
    "details.role":  "Role",
    "details.securedBy":  "TLS 1.3 encryption + Ed25519 identity",
    "details.usersOnline":  "Users online",
    "details.voiceChannel":  "Voice channel",
    "details.voiceLevel":  "Voice level",
    "details.yes":  "Yes",
    "details.yourProfile":  "Your profile",
    "details.yourRole":  "Your role",
    "fav.remove":  "Remove from Favorites",
    "fav.tlsPinned":  "TLS pinned",
    "favorites.empty":  "Click ☆ next to the server address to save it.",
    "favorites.label":  "Favorites",
    "log.audioDevicesErr":  "Failed to fetch audio devices: {err}",
    "log.avatarSaved":  "Custom avatar saved.",
    "log.connected":  "Connected to {server} as {nick}.",
    "log.connecting":  "Connecting to {server} as {nick}...",
    "log.connectTimeout":  "Connection timed out.",
    "log.connectToSend":  "Connect to a server to send messages.",
    "log.copiedChannelId":  "Copied channel ID: {id}",
    "log.disconnectFirst":  "Disconnect first to switch to another server.",
    "log.favRemoved":  "Removed {addr} from Favorites.",
    "log.imgOnlyAllowed":  "Only PNG, JPEG, WebP, and GIF images are allowed.",
    "log.imgReadErr":  "Failed to read the selected image.",
    "log.ready":  "Ready.",
    "log.runViaTauri":  "Run the app via `cargo tauri dev`.",
    "log.tlsPinned":  "Pinned TLS fingerprint for {server}.",
    "modal.adminTitle":  "Administrator Authorization",
    "modal.adminTokenLabel":  "Admin token (from server console or admin_token.txt)",
    "modal.channelDesc":  "Description (optional)",
    "modal.channelLimit":  "User limit (0 = unlimited)",
    "modal.channelName":  "Channel name",
    "modal.channelPass":  "Password (optional)",
    "modal.kickReason":  "Reason (optional)",
    "modal.kickReasonPh":  "e.g. Rule violation",
    "modal.kickTitle":  "Kick: {nick} (#{id})",
    "modal.kickUser":  "Kick user",
    "modal.newChannelTitle":  "New channel",
    "modal.pwDefaultTitle":  "Channel password",
    "modal.pwLabel":  "Enter password",
    "modal.pwTitle":  "Channel password: {channel}",
    "p2p.addrPh":  "Your IP:port (e.g. 192.168.1.10:4433)",
    "p2p.badgeTitle":  "End-to-End Encryption (X25519 + ChaCha20-Poly1305)",
    "p2p.btnTitle":  "P2P Mode (E2EE) — Host a room or join via Invite Code",
    "p2p.copied":  "Invite Code copied to clipboard.",
    "p2p.copyBtn":  "Copy code",
    "p2p.createBtn":  "Generate Invite Code",
    "p2p.createHead":  "Create P2P room (generate Invite Code)",
    "p2p.decodeBtn":  "Check code",
    "p2p.errPrefix":  "Error: {err}",
    "p2p.generated":  "P2P invite code (E2EE) generated.",
    "p2p.inPh":  "Paste code ST-P2P-...",
    "p2p.joinHead":  "Join via Invite Code",
    "p2p.outPh":  "Generated code ST-P2P-...",
    "p2p.passTag":  " [password]",
    "p2p.ready":  "🔒 E2EE ready — Room: {room} ({addr}){pass}",
    "p2p.requirePass":  "Require password",
    "p2p.roomPh":  "Room name (e.g. Squad)",
    "p2p.title":  "P2P Mode — E2EE Encryption 🔒",
    "pane.channels":  "Channels",
    "pane.details":  "Details",
    "pane.newChannelTitle":  "Create new channel (Admin)",
    "role.admin":  "Administrator",
    "role.adminKey":  "Administrator (key)",
    "role.user":  "User",
    "sb.add":  "Add",
    "sb.btnTitle":  "Soundboard (local WAV files)",
    "sb.defaultClip":  "Clip",
    "sb.monitor":  "Local monitoring",
    "sb.namePh":  "Name (e.g. Fanfare)",
    "sb.pathPh":  "Full path to .wav (e.g. C:\\audio\\clip.wav)",
    "sb.remove":  "Remove",
    "sb.stop":  "■ Stop",
    "sb.title":  "Soundboard (WAV)",
    "sb.volume":  "Volume:",
    "settings.accentColor":  "Custom Accent Color",
    "settings.accentHint":  "Changes buttons, active tabs, and borders across SquadTalk.",
    "settings.bgHint":  "Custom background color (panels adjust automatically).",
    "settings.bgPreset":  "Background Color",
    "settings.langHint":  "Add new languages by dropping a .json file into the locales/ folder.",
    "settings.languageLabel":  "Interface Language",
    "settings.tabAppearance":  "Appearance \u0026 Colors",
    "settings.tabAudio":  "Audio",
    "settings.tabLanguage":  "Language",
    "settings.themePreset":  "Color Theme",
    "settings.title":  "Settings",
    "settings.trayIcons":  "System Tray Icon",
    "settings.trayIdle":  "Icon color: silent (Idle)",
    "settings.traySpeaking":  "Icon color: transmitting (Speaking)",
    "splitter.hTitle":  "Resize panel height",
    "splitter.vTitle":  "Resize panel width",
    "status.adminActive":  "Permanent administrator privileges active",
    "status.connected":  "Connected: {server} · {nick}",
    "status.connectedShort":  "Connected",
    "status.connectingTo":  "Connecting to {server}...",
    "status.disabled":  "Disabled",
    "status.disconnected":  "Disconnected",
    "status.enabledNs":  "Enabled (RNNoise)",
    "status.tlsPinned":  "TLS pinned",
    "status.txModeTitle":  "Transmission mode (click to open Settings)",
    "tab.channelChat":  "Channel Chat",
    "tab.events":  "Events",
    "tab.serverChat":  "Server Chat",
    "topbar.admin":  "Admin",
    "topbar.adminTitle":  "Log in as administrator (token)",
    "topbar.connect":  "Connect",
    "topbar.connecting":  "Connecting...",
    "topbar.deafenTitle":  "Mute / unmute audio",
    "topbar.disconnect":  "Disconnect",
    "topbar.favTitle":  "Add / remove from Favorites",
    "topbar.mic":  "Mic Mute",
    "topbar.muteTitle":  "Mute / unmute microphone",
    "topbar.nick":  "Nickname",
    "topbar.nickTitle":  "Your visible nickname",
    "topbar.server":  "Server",
    "topbar.serverTitle":  "Server address (IP:PORT or domain:PORT)",
    "topbar.settings":  "Settings",
    "topbar.settingsTitle":  "Audio, appearance and language settings",
    "topbar.sound":  "Away",
    "tree.offline":  "Offline",
    "user.active":  "Active",
    "user.deafened":  "Audio deafened",
    "user.deafenedShort":  "muted",
    "user.muted":  "Microphone muted",
    "user.mutedShort":  "muted",
    "user.you":  "You",
    "sb.pickBtn":  "Browse .wav",
    "sb.empty":  "No clips yet. Click Browse .wav or drag \u0026 drop a .wav file onto this window.",
    "p2p.errNoAddr":  "Could not detect host address.",
    "sb.hotkeyPress":  "Press combo (Esc = cancel, Backspace = clear)",
    "sb.hotkeySet":  "Assign key combination",
    "p2p.codeOk":  "Code OK:",
    "p2p.relayCreated":  "Room registered on relay:",
    "p2p.relayJoined":  "Connected via relay:",
    "sb.hotkeyBtn":  "Key",
    "p2p.errorPrefix":  "Error:",
    "p2p.lanCreated":  "Generated LAN/direct code:",
    "settings.defaults":  "Defaults",
    "settings.done":  "Done",
    "conn.connect":  "Connect",
    "settings.devices":  "Devices",
    "audio.noiseSuppress":  "Noise suppression",
    "settings.refreshList":  "Refresh list",
    "audio.txMode":  "Transmit mode",
    "settings.speechGuard":  "Click \u0026 rustle reduction (SpeechGuard)",
    "settings.micTestHint":  "Blocks TX transmission during test.",
    "settings.micTest":  "Mic Test (Loopback)",
    "settings.spkOutput":  "Headphones / Speakers (Output)",
    "settings.micInput":  "Microphone (Input)",
    "audio.sysDefaultNamed":  "Default system device",
    "fav.empty":  "No favorite servers yet. Click the star next to Connect to save one.",
    "settings.masterVol":  "Master incoming volume",
    "settings.agc":  "Auto-leveling (AGC — pre-encoder gain leveling)",
    "settings.micBoost":  "Microphone boost",
    "audio.hotkeysTitle":  "Global hotkeys (Mute / Deafen)",
    "audio.hotkeyPlaceholder":  "None (click to assign)",
    "conn.save":  "Save",
    "conn.passwordOpt":  "Password (opt.)",
    "conn.passwordTitle":  "Server password (optional)",
    "fav.savePassword":  "Save password",
    "fav.savePasswordTitle":  "Save server password in favorites"
}
};

const AVAILABLE_LANGS = [
    { code: "pl", name: "Polski" },
    { code: "en", name: "English" },
];

const i18nState = {
    lang: initialLang,
    dict: BUILTIN_LOCALES[initialLang] || BUILTIN_LOCALES.en,
    fallback: BUILTIN_LOCALES.en,
};

async function loadLocaleFile(code) {
    try {
        const res = await fetch(`./locales/${code}.json`);
        if (res.ok) return await res.json();
    } catch { }
    return BUILTIN_LOCALES[code] || {};
}

async function initI18n() {
    i18nState.fallback = { ...BUILTIN_LOCALES.en, ...(await loadLocaleFile("en")) };
    await setLanguage(i18nState.lang);
}

async function setLanguage(code) {
    const valid = AVAILABLE_LANGS.some((l) => l.code === code) ? code : "en";
    i18nState.lang = valid;
    localStorage.setItem(LANG_KEY, valid);
    i18nState.dict = { ...(BUILTIN_LOCALES[valid] || {}), ...(await loadLocaleFile(valid)) };
    document.documentElement.lang = valid;
    applyI18nDom();
    window.dispatchEvent(new CustomEvent("squad:lang-changed", { detail: valid }));
}

function t(key, vars = {}) {
    let str = i18nState.dict[key] ?? i18nState.fallback[key] ?? key;
    for (const [k, v] of Object.entries(vars)) {
        str = str.replaceAll(`{${k}}`, String(v));
    }
    return str;
}

function applyI18nDom() {
    document.querySelectorAll("[data-i18n]").forEach((el) => {
        const key = el.getAttribute("data-i18n");
        const val = i18nState.dict[key] ?? i18nState.fallback[key];
        if (val) el.textContent = val;
    });
    document.querySelectorAll("[data-i18n-placeholder]").forEach((el) => {
        const key = el.getAttribute("data-i18n-placeholder");
        const val = i18nState.dict[key] ?? i18nState.fallback[key];
        if (val) el.setAttribute("placeholder", val);
    });
    document.querySelectorAll("[data-i18n-title]").forEach((el) => {
        const key = el.getAttribute("data-i18n-title");
        const val = i18nState.dict[key] ?? i18nState.fallback[key];
        if (val) el.setAttribute("title", val);
    });
}

window.SquadI18n = {
    AVAILABLE_LANGS,
    initI18n,
    setLanguage,
    t,
    applyI18nDom,
    getLang: () => i18nState.lang,

};
