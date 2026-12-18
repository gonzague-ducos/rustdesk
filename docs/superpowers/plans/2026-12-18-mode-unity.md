# Mode Unity (étapes 1 et 2) Implementation Plan

> **Abandonné le 2026-12-19** : reposait sur des écrans virtuels, impossibles sur un PC ARM64. Voir la conception à jour.

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Ouvrir jusqu'à quatre applis du PC distant Windows en même temps, chacune sur son écran virtuel et dans sa propre fenêtre locale sans habillage.

**Architecture:** L'hôte réserve un écran virtuel par appli, y déplace la fenêtre et la suit. La capture d'écran existante filme cet écran. La fenêtre de session locale demande l'isolement, puis ouvre une seconde fenêtre sur la même connexion par le chemin existant `openMonitorSession`.

**Tech Stack:** Rust 1.75, winapi 0.3, protobuf, Flutter 3.24.5, pilote Amyuni déjà livré.

**Spec:** [`2026-12-18-mode-unity-design.md`](../specs/2026-12-18-mode-unity-design.md)

## Préalable : étape 0, sans code

Ne pas commencer la tâche 1 avant les deux réponses de gducos :

- [ ] Fenêtre unique sans habillage : déplacement par la barre de titre, premier clic ensuite, redimensionnement, réduction, fermeture. Corriger d'abord ce qui échoue : tout le reste s'appuie dessus.
- [ ] Écran virtuel ajouté par le menu Affichage, appli glissée dessus : image fluide, clignotement acceptable, laptop normal après retrait. Si non, **arrêter** et revenir à la conception (capture par fenêtre).

## Global Constraints

- Ne pas modifier le sous-module `libs/hbb_common`.
- Rien n'est construit sur le VPS : compilation et tests sur GitHub Actions.
- Pas de `unwrap()`/`expect()` en production, sauf verrou. Pas de journal `debug` ou plus répétable sans `throttled_log!`.
- Diff minimal, aucune nouvelle dépendance.
- Quatre écrans virtuels au maximum, ceux de l'utilisateur compris ; ces derniers ne sont ni utilisés ni retirés.
- Droits : `is_remote() && peer_keyboard_enabled()`.
- `support_window_view` vaut `3`. Une version plus ancienne en face masque le bouton.
- Branche `feat/mode-unity`, créée depuis `feat/fenetre-isolee`. Fusion et publication : décision de gducos.
- Messages de commit terminés par `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Fichiers

| Fichier | Rôle |
|---|---|
| `src/server/window_slots.rs` (nouveau) | Attribution des écrans, pur, sans Windows |
| `src/server/window_display.rs` (nouveau, Windows) | Branche un écran virtuel, le réserve, donne sa position |
| `src/server/window_view.rs` | Suivi d'une fenêtre, désormais avec ou sans écran réservé |
| `src/server/connection.rs` | Table des fenêtres suivies |
| `libs/base/protos/message.proto`, `src/flutter.rs`, `src/flutter_ffi.rs` | Identifiant dans chaque action, deux champs en plus |
| `flutter/lib/models/window_view.dart`, `model.dart` | Demande d'isolement, fenêtre d'appli |
| `common.dart`, `desktop_home_page.dart`, `multi_window_manager.dart`, `remote_tab_page.dart`, `remote_page.dart` | Transport de l'appli jusqu'à la nouvelle fenêtre |

---

### Task 1: Réserve d'écrans virtuels

**Files:**
- Create: `src/server/window_slots.rs`, `src/server/window_display.rs`
- Modify: `src/server.rs` (modules), `src/virtual_display_manager.rs` (module `amyuni_idd`)
- Modify: `.github/workflows/window-view-test.yml`

**Interfaces:**
- Produces: `window_display::is_supported() -> bool`, `window_display::acquire() -> ResultType<Slot>`, `Slot::work_area(&self) -> Option<RECT>` ; l'écran est libéré au `Drop` de `Slot`.

- [ ] **Step 1: Écrire `window_slots.rs` avec ses tests, `take_free` encore vide**

```rust
//! Which of our virtual displays are free. Kept free of Windows calls.

#[derive(Default)]
pub struct Slots {
    ours: Vec<String>,
    used: Vec<String>,
}

impl Slots {
    pub const fn new() -> Self {
        Self {
            ours: Vec::new(),
            used: Vec::new(),
        }
    }

    /// Takes a display we plugged in earlier and no longer use.
    pub fn take_free(&mut self, _present: &[String]) -> Option<String> {
        None
    }

    /// Takes the display that appeared since `before`.
    pub fn take_new(&mut self, before: &[String], present: &[String]) -> Option<String> {
        let name = present.iter().find(|n| !before.contains(n))?.clone();
        self.ours.push(name.clone());
        self.used.push(name.clone());
        Some(name)
    }

    pub fn release(&mut self, name: &str) {
        self.used.retain(|n| n != name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(n: &[&str]) -> Vec<String> {
        n.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_released_display_is_reused() {
        let mut s = Slots::default();
        assert_eq!(s.take_new(&names(&["a"]), &names(&["a", "b"])).as_deref(), Some("b"));
        assert_eq!(s.take_free(&names(&["a", "b"])), None);
        s.release("b");
        assert_eq!(s.take_free(&names(&["a", "b"])).as_deref(), Some("b"));
    }

    #[test]
    fn a_display_of_the_user_is_never_taken() {
        let mut s = Slots::default();
        assert_eq!(s.take_free(&names(&["user"])), None);
    }

    #[test]
    fn an_unplugged_display_is_forgotten() {
        let mut s = Slots::default();
        s.take_new(&[], &names(&["b"]));
        s.release("b");
        assert_eq!(s.take_free(&[]), None);
        // The same name coming back is not ours any more.
        assert_eq!(s.take_free(&names(&["b"])), None);
    }
}
```

- [ ] **Step 2: Ajouter le test à `window-view-test.yml`**, premier pas du job `test` après le `checkout` :

```yaml
      - name: Virtual display slots
        run: |
          rustc --edition 2021 --test src/server/window_slots.rs -o "$RUNNER_TEMP/slots"
          "$RUNNER_TEMP/slots"
```

et ajouter `"feat/mode-unity"` sous `branches:`.

- [ ] **Step 3: Pousser, constater l'échec** de `a_released_display_is_reused` (`left: None, right: Some("b")`).

- [ ] **Step 4: Écrire `take_free`**

```rust
    pub fn take_free(&mut self, present: &[String]) -> Option<String> {
        self.ours.retain(|n| present.contains(n));
        let name = self.ours.iter().find(|n| !self.used.contains(n))?.clone();
        self.used.push(name.clone());
        Some(name)
    }
```

- [ ] **Step 5: Exposer les noms d'écrans**, dans `pub mod amyuni_idd` de `src/virtual_display_manager.rs`, après `get_monitor_count` :

```rust
    pub fn device_names() -> Vec<String> {
        windows::get_device_names(Some(super::AMYUNI_IDD_DEVICE_STRING))
            .iter()
            .map(|n| n.trim_end_matches('\0').to_owned())
            .collect()
    }
```

- [ ] **Step 6: Écrire `window_display.rs`**

```rust
//! Lends a virtual display to each isolated window.

use super::window_slots::Slots;
use crate::virtual_display_manager::{self, amyuni_idd};
use hbb_common::{bail, ResultType};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::Mutex,
    time::{Duration, Instant},
};
use winapi::{
    shared::{
        minwindef::{BOOL, FALSE, LPARAM, TRUE},
        windef::{HDC, HMONITOR, LPRECT, RECT},
    },
    um::winuser::*,
};

const PLUG_IN_TIMEOUT: Duration = Duration::from_secs(8);

// Held while plugging in, so that two windows cannot claim the same new display.
static SLOTS: Mutex<Slots> = Mutex::new(Slots::new());

/// A virtual display, free again once dropped. It stays plugged in for the next
/// window, as the driver cannot unplug a given one; they all go with the session.
pub struct Slot(String);

impl Drop for Slot {
    fn drop(&mut self) {
        SLOTS.lock().unwrap().release(&self.0);
    }
}

impl Slot {
    pub fn work_area(&self) -> Option<RECT> {
        let mut search = (self.0.as_str(), None);
        unsafe {
            EnumDisplayMonitors(
                null_mut(),
                null_mut(),
                Some(find_monitor),
                &mut search as *mut _ as LPARAM,
            );
        }
        search.1
    }
}

unsafe extern "system" fn find_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: LPRECT,
    search: LPARAM,
) -> BOOL {
    let search = &mut *(search as *mut (&str, Option<RECT>));
    let mut info: MONITORINFOEXW = zeroed();
    info.cbSize = size_of::<MONITORINFOEXW>() as _;
    if GetMonitorInfoW(monitor, &mut info as *mut _ as _) == FALSE {
        return TRUE;
    }
    let name = String::from_utf16_lossy(&info.szDevice);
    if name.trim_end_matches('\0') != search.0 {
        return TRUE;
    }
    search.1 = Some(info.rcWork);
    FALSE
}

pub fn is_supported() -> bool {
    crate::platform::is_installed()
        && virtual_display_manager::is_amyuni_idd()
        && virtual_display_manager::is_virtual_display_supported()
}

/// Blocks until the display is usable.
pub fn acquire() -> ResultType<Slot> {
    // Privacy mode owns the virtual displays while it is on.
    if crate::privacy_mode::is_in_privacy_mode() {
        bail!("privacy mode is on");
    }
    let mut slots = SLOTS.lock().unwrap();
    let before = amyuni_idd::device_names();
    if let Some(name) = slots.take_free(&before) {
        return Ok(Slot(name));
    }
    amyuni_idd::plug_in_monitor()?;
    let start = Instant::now();
    while start.elapsed() < PLUG_IN_TIMEOUT {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(name) = slots.take_new(&before, &amyuni_idd::device_names()) {
            // Dropping the slot takes the lock.
            drop(slots);
            let slot = Slot(name);
            while slot.work_area().is_none() {
                if start.elapsed() > PLUG_IN_TIMEOUT {
                    bail!("the virtual display has no desktop area");
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            return Ok(slot);
        }
    }
    bail!("the virtual display did not appear")
}
```

Dans `src/server.rs`, à côté de `mod window_view;` :

```rust
#[cfg(windows)]
mod window_display;
#[cfg(windows)]
mod window_slots;
```

- [ ] **Step 7: Pousser, tests verts, puis commit** `feat(unity): lend a virtual display to each window`

---

### Task 2: Hôte et protocole à plusieurs fenêtres

**Files:**
- Modify: `libs/base/protos/message.proto`, `src/server/window_view.rs`, `src/server/connection.rs`, `src/flutter.rs`, `src/flutter_ffi.rs`

**Interfaces:**
- Consumes: `window_display::{is_supported, acquire, Slot}` (tâche 1).
- Produces: événement Flutter `window_rect` avec `own_display` et `error` en plus ; `session_window_view(session_id, action, arg)` où `arg` est l'identifiant pour `select`, `stop`, `focus`, et `<id>:<largeur>x<hauteur>` pour `resize`.

- [ ] **Step 1: Protocole.** Les champs de la version 2 changent de type : aucune version publiée ne les utilise, et `support_window_view` passe à 3.

```proto
message WindowRect {
  // ... champs 1 à 8 inchangés
  // Alone on a virtual display.
  bool own_display = 9;
  // Why the window could not be isolated; set along with gone.
  string error = 10;
}

message WindowSize {
  int32 width = 1;
  int32 height = 2;
  uint64 id = 3;
}

message WindowViewAction {
  oneof union {
    bool list = 1;
    uint64 select = 2;
    uint64 stop = 3;
    uint64 focus = 4;
    WindowSize resize = 5;
  }
}
```

- [ ] **Step 2: `window_view.rs`.** Ajouter `own_display: bool` à `State` et `Command::Report`. Remplacer le corps du thread de `start` :

```rust
        std::thread::spawn(move || {
            crate::platform::try_change_desktop();
            // The id comes from the peer: only accept one we would list.
            if !list().iter().any(|w| w.id == id) {
                send_rect(&mut conn, id, None, "");
                return;
            }
            let hwnd = id as usize as HWND;
            let slot = if super::window_display::is_supported() {
                match super::window_display::acquire() {
                    Ok(slot) => Some(slot),
                    Err(e) => {
                        log::error!("Window view: no virtual display: {e}");
                        send_rect(&mut conn, id, None, "window-view-no-display");
                        return;
                    }
                }
            } else {
                None
            };
            let home = slot.as_ref().and_then(|slot| move_to(hwnd, slot));
            activate(hwnd);
            place(hwnd, None);
            // Alone on its display, it has nothing to stay above of.
            let set_top = slot.is_none() && !is_topmost(hwnd);
            if set_top {
                set_topmost(hwnd, true);
            }
            let mut last = None;
            loop {
                let state = state(hwnd, slot.is_some());
                if state.is_none() {
                    send_rect(&mut conn, id, None, "");
                    break;
                }
                if state != last {
                    send_rect(&mut conn, id, state, "");
                    last = state;
                }
                match rx.recv_timeout(POLL) {
                    Ok(Command::Focus) => activate(hwnd),
                    Ok(Command::Resize(width, height)) => place(hwnd, Some((width, height))),
                    Ok(Command::Report) => last = None,
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            if set_top {
                set_topmost(hwnd, false);
            }
            if let Some(home) = home {
                unsafe {
                    SetWindowPlacement(hwnd, &home);
                }
            }
        });
```

Les deux `return` avant la boucle laissent la table avec une entrée morte, que `report` détecte. Ajouter :

```rust
    /// Has the position sent again. False once the window is no longer tracked.
    pub fn report(&self) -> bool {
        self.0.send(Command::Report).is_ok()
    }
```

```rust
/// Returns where the window was, to put it back.
fn move_to(hwnd: HWND, slot: &super::window_display::Slot) -> Option<WINDOWPLACEMENT> {
    let work = slot.work_area()?;
    unsafe {
        let mut home: WINDOWPLACEMENT = zeroed();
        home.length = size_of::<WINDOWPLACEMENT>() as _;
        if GetWindowPlacement(hwnd, &mut home) == FALSE {
            return None;
        }
        // A maximized window would snap back to its own display.
        if IsZoomed(hwnd) != FALSE || IsIconic(hwnd) != FALSE {
            ShowWindow(hwnd, SW_RESTORE);
        }
        let r = frame(hwnd)?;
        if SetWindowPos(
            hwnd,
            null_mut(),
            work.left,
            work.top,
            (r.right - r.left).min(work.right - work.left),
            (r.bottom - r.top).min(work.bottom - work.top),
            SWP_NOZORDER | SWP_NOACTIVATE,
        ) == FALSE
        {
            log::error!("Window view: failed to move the window to its display");
        }
        Some(home)
    }
}
```

`state` prend `own_display: bool` et le recopie dans ses deux `State`. `send_rect` prend `error: &str` et remplit `own_display: state.own_display` et `error: error.to_owned()`.

- [ ] **Step 3: `connection.rs`.** Le champ devient `window_views: HashMap<u64, super::window_view::WindowView>`, initialisé par `Default::default()`. `support_window_view` vaut `3`. Les actions :

```rust
                            Some(Union::Select(id)) if allowed => {
                                if !self.window_views.get(&id).map_or(false, |v| v.report()) {
                                    let view = super::window_view::WindowView::start(
                                        id,
                                        self.inner.clone(),
                                    );
                                    self.window_views.insert(id, view);
                                }
                            }
                            Some(Union::Focus(id)) if allowed => {
                                if let Some(view) = self.window_views.get(&id) {
                                    view.focus();
                                }
                            }
                            Some(Union::Resize(size)) if allowed => {
                                if let Some(view) = self.window_views.get(&size.id) {
                                    view.resize(size.width, size.height);
                                }
                            }
                            Some(Union::Stop(id)) => {
                                self.window_views.remove(&id);
                            }
```

Dans `on_close`, juste après `self.closed = true;`, pour rendre les applis avant le retrait des écrans :

```rust
        #[cfg(windows)]
        self.window_views.clear();
```

- [ ] **Step 4: FFI.** Dans `session_window_view`, un seul contrôle de l'identifiant :

```rust
    use base::message_proto::{window_view_action::Union, WindowSize};
    let parsed = match action.as_str() {
        "list" => Some(Union::List(true)),
        "select" => arg.parse().ok().map(Union::Select),
        "stop" => arg.parse().ok().map(Union::Stop),
        "focus" => arg.parse().ok().map(Union::Focus),
        "resize" => arg.split_once(':').and_then(|(id, size)| {
            let (width, height) = size.split_once('x')?;
            Some(Union::Resize(WindowSize {
                id: id.parse().ok()?,
                width: width.parse().ok()?,
                height: height.parse().ok()?,
                ..Default::default()
            }))
        }),
        _ => None,
    };
    let Some(action) = parsed else {
        log::error!("Invalid window view action {action} {arg}");
        return;
    };
```

Dans `src/flutter.rs`, `set_window_rect` ajoute `("own_display", &r.own_display.to_string())` et `("error", &r.error)`.

- [ ] **Step 5: Commit** `feat(unity): track several windows, each on its own virtual display`. Ne pas pousser seul : le client de la tâche 3 doit suivre les nouveaux formats.

---

### Task 3: Une fenêtre locale par appli

**Files:**
- Modify: `flutter/lib/models/window_view.dart`, `flutter/lib/models/model.dart`, `flutter/lib/common.dart`, `flutter/lib/consts.dart`
- Modify: `flutter/lib/desktop/pages/desktop_home_page.dart`, `remote_tab_page.dart`, `remote_page.dart`, `flutter/lib/utils/multi_window_manager.dart`, `flutter/lib/desktop/widgets/remote_toolbar.dart`
- Modify: `src/lang/*.rs`
- Test: `flutter/test/window_view_test.dart`

**Interfaces:**
- Consumes: `window_rect` et formats d'`arg` de la tâche 2.
- Produces: `WindowView.toJson()`, `WindowView.fromJson(Map)`, `FfiModel.appWindow`.

- [ ] **Step 1: Test**

```dart
  test('an application survives the trip to its own window', () {
    final v = WindowView('42', 'Excel')
      ..rect = const Rect.fromLTWH(1920, 0, 800, 600);
    final r = WindowView.fromJson(jsonDecode(jsonEncode(v.toJson())));
    expect(r.id, '42');
    expect(r.title, 'Excel');
    expect(r.rect, v.rect);
  });
```

avec `import 'dart:convert';`. Attendu : échec de compilation, `toJson` n'existe pas.

- [ ] **Step 2: `window_view.dart`**, dans `WindowView` :

```dart
  Map<String, dynamic> toJson() => {
        'id': id,
        'title': title,
        'rect': [rect!.left, rect!.top, rect!.width, rect!.height],
      };

  static WindowView fromJson(Map<String, dynamic> m) {
    final r = [for (final v in m['rect'] as List) (v as num).toDouble()];
    return WindowView(m['id'], m['title'])
      ..rect = Rect.fromLTWH(r[0], r[1], r[2], r[3]);
  }
```

- [ ] **Step 3: Transport.** Le paramètre `window_view` (la `Map` de `toJson`) suit le chemin de `display` :
  - `common.dart`, `openMonitorInNewTabOrWindow(..., {Rect? screenRect, WindowView? appWindow})` : `if (appWindow != null) args['window_view'] = appWindow.toJson();`
  - `desktop_home_page.dart`, `kWindowEventOpenMonitorSession` : passer `windowView: args['window_view']`.
  - `multi_window_manager.dart`, `openMonitorSession(..., {Map<String, dynamic>? windowView})`. Remplacer la recherche de session existante et compléter `params` :

```dart
    if (windowView != null) {
      for (final windowId in windowIDs) {
        if (await DesktopMultiWindow.invokeMethod(
            windowId,
            kWindowEventActiveAppWindow,
            jsonEncode({'id': peerId, 'window': windowView['id']}))) {
          return;
        }
      }
    } else if (windowIDs.length > 1) {
      // ... boucle kWindowEventActiveDisplaySession inchangée
    }
```

```dart
    if (windowView != null) params['window_view'] = windowView;
```

  - `consts.dart` : `const String kWindowEventActiveAppWindow = "active_app_window";`
  - `remote_tab_page.dart` : `appWindow: params['window_view']` dans le constructeur, `appWindow: args['window_view']` dans le gestionnaire, et :

```dart
    } else if (call.method == kWindowEventActiveAppWindow) {
      final args = jsonDecode(call.arguments);
      for (final tab in tabController.state.value.tabs) {
        final view = (tab.page as RemotePage).ffi.ffiModel.appWindow;
        if (tab.key == args['id'] && view?.id == args['window']) {
          windowOnTop(windowId());
          return true;
        }
      }
      return false;
```

  - `remote_page.dart` : champ `final Map<String, dynamic>? appWindow;`, et avant `_ffi.start(` :

```dart
    if (widget.appWindow != null) {
      _ffi.ffiModel.appWindow = WindowView.fromJson(widget.appWindow!);
    }
```

- [ ] **Step 4: `model.dart`, côté fenêtre de session.** La demande attend plus longtemps, le temps de brancher l'écran (`Duration(seconds: 12)` au lieu de 3). Dans `handleWindowRect`, une autre appli est ignorée, et une appli sur son propre écran part dans sa fenêtre :

```dart
    if (evt['id'] != view.id) return;
    if (evt['gone'] == 'true') {
      final error = evt['error'] as String? ?? '';
      if (error.isNotEmpty) {
        await leaveWindowView(tellPeer: false);
        showToast(translate(error));
      } else if (view.rect != null && stateGlobal.bareWindow.isTrue) {
        closeConnection(id: parent.target?.id);
      } else {
        await leaveWindowView(tellPeer: false, notice: true);
      }
      return;
    }
```

et, juste après le calcul de `rect` :

```dart
    if (evt['own_display'] == 'true' && appWindow == null) {
      _newAppRect = rect;
      await _openAppWindow();
      return;
    }
```

```dart
  /// The application this window was opened for.
  WindowView? appWindow;
  bool _appWindowShown = false;
  // Kept out of the view, which would crop the session window to it.
  Rect? _newAppRect;

  List<Rect> _displayRects() => [
        for (final d in _pi.displays)
          Rect.fromLTWH(d.x, d.y, d.width.toDouble(), d.height.toDouble())
      ];

  /// Hands the selected application over to a window of its own.
  Future<void> _openAppWindow() async {
    final view = _windowView;
    final ffi = parent.target;
    final rect = _newAppRect;
    if (view == null || rect == null || ffi == null) return;
    final display = displayOf(rect, _displayRects());
    // The new display may be announced after the position: see handleSyncPeerInfo.
    if (display == null) return;
    view.rect = rect;
    _newAppRect = null;
    _windowView = null;
    _finishWindowSelection(false);
    openMonitorInNewTabOrWindow(display, ffi.id, _pi, appWindow: view);
  }
```

`_newAppRect` est remis à `null` dans `selectWindow`, `leaveWindowView` et `_dropWindowView`.

Deux demandes rapprochées : au début de `selectWindow`, rendre l'appli dont la réponse est encore attendue, sinon elle resterait sur un écran virtuel sans fenêtre locale.

```dart
    if (_windowViewReady != null && _windowView != null) {
      bind.sessionWindowView(
          sessionId: sessionId, action: 'stop', arg: _windowView!.id);
    }
```

Dans `_applyWindowRect`, une fenêtre d'appli attend la liste d'écrans au lieu de quitter le mode :

```dart
    if (display == null) {
      if (appWindow == null) await leaveWindowView(notice: true);
      return;
    }
```

avec `view.rect = rect;` déplacé **avant** ce contrôle et `resized` calculé avant lui, pour que la position soit réappliquée à l'arrivée de la liste.

À la fin du bloc `if (evt['displays'] != null)` de `handleSyncPeerInfo` :

```dart
      final view = _windowView;
      if (_newAppRect != null) {
        await _openAppWindow();
      } else if (view?.rect != null) {
        // Displays may have been renumbered.
        await _applyWindowRect(view!, view.rect!);
      }
```

- [ ] **Step 5: `model.dart`, côté fenêtre d'appli.** À la fin de `handlePeerInfo` :

```dart
    if (appWindow != null) {
      if (_appWindowShown) {
        // Reconnected: the peer has taken its windows back.
        closeConnection(id: peerId);
      } else {
        _appWindowShown = true;
        _windowView = appWindow;
        await _applyWindowRect(appWindow!, appWindow!.rect!);
        _setWindowViewTitle(appWindow!.title);
        await enterBareWindow();
      }
    }
```

Dans `clear()`, avant `_dropWindowView();`, pour rendre l'appli au laptop sans la fermer :

```dart
    if (appWindow != null) {
      bind.sessionWindowView(
          sessionId: sessionId, action: 'stop', arg: appWindow!.id);
      appWindow = null;
    }
```

`leaveWindowView` envoie `arg: view.id` avec `stop`, `focusRemoteWindow` l'envoie avec `focus`, et `resizeRemoteWindow` envoie `'${view.id}:${size.width.round()}x${size.height.round()}'`.

- [ ] **Step 6: Barre d'outils et textes.** `_WindowMenu` exige `== 3`. Ajouter à `template.rs` et à tous les `src/lang/*.rs`, en fin de liste, la clé `window-view-no-display` (vide sauf `en.rs` et `fr.rs`) :
  - `en.rs` : `"No virtual display available: up to 4 applications at once, with privacy mode off."`
  - `fr.rs` : `"Aucun écran virtuel disponible : 4 applications à la fois au maximum, mode confidentialité désactivé."`

- [ ] **Step 7: Pousser** les tâches 2 et 3 ensemble. Attendu : tests Dart et analyse verts. Commit `feat(unity): open each application in its own window`.

---

### Task 4: Compilation, essais réels, documentation

- [ ] **Step 1: Compiler** : `gh workflow run gd-remote.yml --repo gonzague-ducos/rustdesk --ref feat/mode-unity -f upload-tag=dev-unity`. La préversion `dev-fenetre` reste disponible pour revenir en arrière.

- [ ] **Step 2: Essais par gducos, une appli**

| # | Essai | Attendu |
|---|---|---|
| 1 | Isoler Excel | Nouvelle fenêtre sans habillage ; la session reste ouverte à côté |
| 2 | Regarder le laptop | Excel a quitté l'écran, le reste est utilisable |
| 3 | Fermer la fenêtre locale par la barre des tâches | Excel revient à sa place sur le laptop, toujours ouvert |
| 4 | Isoler Excel de nouveau | Pas de nouveau clignotement : l'écran est réutilisé |
| 5 | Isoler Excel déjà isolé | Sa fenêtre locale passe devant |
| 6 | Fermer Excel | Seule sa fenêtre locale se ferme |

- [ ] **Step 3: Essais par gducos, plusieurs applis**

| # | Essai | Attendu |
|---|---|---|
| 7 | Excel et Word côte à côte, saisie alternée | Le texte arrive dans la bonne appli |
| 8 | Ajouter une appli pendant que deux sont ouvertes | Les deux premières restent affichées correctement |
| 8 bis | Choisir deux applis coup sur coup, sans attendre la première | La seconde s'ouvre, la première revient sur le laptop |
| 9 | Demander une cinquième appli | Message, rien d'autre ne change |
| 10 | Couper le réseau 30 secondes | Applis rendues au laptop, session rétablie |
| 11 | Fermer la session puis toutes les applis | Plus aucun écran virtuel dans les paramètres Windows |
| 12 | Mode confidentialité actif | Isolement refusé avec message |

- [ ] **Step 4: Consigner** les résultats dans `SUIVI-GD-REMOTE.md` et l'usage dans `MODE-D-EMPLOI.md`, puis commit `docs: Unity mode`.

Les débordements de menus (étape 3 de la conception) feront l'objet d'un plan séparé, après ces essais.
