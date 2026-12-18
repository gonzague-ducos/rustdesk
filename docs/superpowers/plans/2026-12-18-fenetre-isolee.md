# Fenêtre isolée : plan d'implémentation

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Afficher une seule fenêtre du PC distant Windows dans la fenêtre de session locale.

**Architecture:** L'hôte liste les fenêtres, active celle choisie et envoie sa position. Le contrôleur remplace `FfiModel.rect` par l'intersection fenêtre/écran, dont dépendent déjà l'image et la souris. La vidéo reste celle de l'écran entier.

**Tech Stack:** Rust 1.75 (winapi 0.3), protobuf, flutter_rust_bridge 1.80, Flutter 3.24.5, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-18-fenetre-isolee-design.md`

## Global Constraints

- Ne pas modifier `libs/hbb_common`. Aucune nouvelle dépendance ; seule la feature `dwmapi` de `winapi` est ajoutée.
- Règles `AGENTS.md` : pas de `unwrap()`/`expect()` en production, pas de log répétitif au niveau `debug` ou plus, diff minimal.
- Rien ne se compile sur le VPS (ni cargo ni flutter). Les tests tournent en CI ; un `git push` demande l'accord de gducos.
- Branche `feat/fenetre-isolee`, issue de `gd-remote`.
- Fin de message de commit : `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Écarts constatés au codage

Le code de la branche fait foi sur ces points :

- Titre d'onglet : `windowViewTitles` (`shared_state.dart`) et le `labelGetter` de `remote_tab_page.dart` remplacent `PeerStringOption` `tabLabel`, jamais initialisé par l'application.
- `_dropWindowView()` regroupe la remise à zéro à la reconnexion et à la fermeture.
- Le cadre figé est relâché selon l'état des boutons après traitement, pas selon l'événement brut.
- Le suivi d'écran du curseur est ignoré tant qu'une fenêtre est isolée.
- L'ancien suivi est arrêté avant de démarrer le nouveau.

---

### Task 1: Calculs purs et CI légère

**Files:**
- Create: `flutter/lib/models/window_view.dart`
- Create: `flutter/test/window_view_test.dart`
- Create: `.github/workflows/window-view-test.yml`

**Interfaces:**
- Produces: `RemoteWindow(id, title)`, `RemoteWindow.parseList(String) -> List<RemoteWindow>`, `WindowView(id, title)` avec `Rect? rect` et `int? display`, `cropToDisplay(Rect, Rect) -> Rect?`, `displayOf(Rect, List<Rect>) -> int?`, `fitLocalSize(Size remote, Size canvas, double dpr) -> Size`.

- [ ] **Step 1: Créer la branche**

```bash
git switch -c feat/fenetre-isolee gd-remote
```

- [ ] **Step 2: Écrire le test** (`flutter/test/window_view_test.dart`)

```dart
import 'dart:ui';

import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/models/input_model.dart';
import 'package:flutter_hbb/models/window_view.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  const left = Rect.fromLTWH(-1920, 0, 1920, 1080);
  const main = Rect.fromLTWH(0, 0, 2560, 1440);

  test('crop keeps a window inside its display unchanged', () {
    const w = Rect.fromLTWH(100, 50, 800, 600);
    expect(cropToDisplay(w, main), w);
  });

  test('crop cuts what is off the display', () {
    expect(cropToDisplay(const Rect.fromLTWH(-100, 50, 800, 600), main),
        const Rect.fromLTWH(0, 50, 700, 600));
    expect(cropToDisplay(const Rect.fromLTWH(5000, 0, 10, 10), main), isNull);
  });

  test('the display holding most of the window wins', () {
    expect(displayOf(const Rect.fromLTWH(-700, 0, 800, 600), [main, left]), 1);
    expect(displayOf(const Rect.fromLTWH(-100, 0, 800, 600), [main, left]), 0);
    expect(displayOf(const Rect.fromLTWH(9000, 0, 10, 10), [main, left]), null);
  });

  test('local size is 1:1 when it fits, and never grows', () {
    expect(fitLocalSize(const Size(800, 600), const Size(1600, 900), 1),
        const Size(800, 600));
    expect(fitLocalSize(const Size(900, 600), const Size(1600, 900), 1.5),
        const Size(600, 400));
    expect(fitLocalSize(const Size(3200, 1800), const Size(1600, 900), 1),
        const Size(1600, 900));
  });

  test('window list survives bad json', () {
    final l = RemoteWindow.parseList('[{"id":"42","title":"Bloc-notes"}]');
    expect(l.single.id, '42');
    expect(l.single.title, 'Bloc-notes');
    expect(RemoteWindow.parseList('oops'), isEmpty);
  });

  test('clicks outside the cropped window are dropped', () {
    const crop = Rect.fromLTWH(100, 50, 800, 600);
    point(double x, double y) => InputModel.getPointInRemoteRect(
        true, kPeerPlatformWindows, kPointerEventKindMouse, 'mousemove',
        x, y, crop);
    expect(point(300, 200)?.x, 300);
    expect(point(300, 200)?.y, 200);
    expect(point(20, 200), isNull);
    expect(point(300, 900), isNull);
  });
}
```

- [ ] **Step 3: Écrire l'implémentation** (`flutter/lib/models/window_view.dart`)

```dart
import 'dart:convert';
import 'dart:math';
import 'dart:ui';

/// A top-level window of the peer. [id] is the peer's handle, kept as text.
class RemoteWindow {
  final String id;
  final String title;
  const RemoteWindow(this.id, this.title);

  static List<RemoteWindow> parseList(String data) {
    try {
      return [
        for (final w in json.decode(data) as List)
          RemoteWindow(w['id'] as String, w['title'] as String)
      ];
    } catch (_) {
      return [];
    }
  }
}

/// The remote window the session is cropped to.
class WindowView {
  final String id;
  final String title;

  /// Null until the peer has answered.
  Rect? rect;
  int? display;
  WindowView(this.id, this.title);
}

Rect? cropToDisplay(Rect window, Rect display) {
  final r = window.intersect(display);
  return r.width < 1 || r.height < 1 ? null : r;
}

/// Index of the display showing the largest part of [window].
int? displayOf(Rect window, List<Rect> displays) {
  int? best;
  double bestArea = 0;
  for (var i = 0; i < displays.length; i++) {
    final r = cropToDisplay(window, displays[i]);
    if (r != null && r.width * r.height > bestArea) {
      best = i;
      bestArea = r.width * r.height;
    }
  }
  return best;
}

/// Logical size showing [remote] pixels 1:1, reduced to fit [canvas].
Size fitLocalSize(Size remote, Size canvas, double dpr) {
  final w = remote.width / dpr;
  final h = remote.height / dpr;
  final s = min(1.0, min(canvas.width / w, canvas.height / h));
  return Size(w * s, h * s);
}
```

- [ ] **Step 4: Ajouter la CI légère** (`.github/workflows/window-view-test.yml`)

```yaml
name: Window view tests

on:
  workflow_dispatch:
  push:
    branches:
      - "feat/fenetre-isolee"

permissions:
  contents: read

jobs:
  generate-bridge:
    uses: ./.github/workflows/bridge.yml

  test:
    needs: generate-bridge
    runs-on: ubuntu-22.04
    steps:
      - uses: actions/checkout@34e114876b0b11c390a56381ad16ebd13914f8d5 # v4
        with:
          submodules: recursive
      - uses: actions/download-artifact@3e5f45b2cfb9172054b4087a40e8e0b5a5461e7c # v8.0.1
        with:
          name: bridge-artifact
          path: ./
      - uses: subosito/flutter-action@2783a3f08e1baf891508463f8c6653c258246225 # v2.12.0
        with:
          channel: "stable"
          flutter-version: "3.24.5"
      - working-directory: flutter
        run: |
          flutter pub get
          flutter test test/window_view_test.dart
          flutter analyze --no-fatal-infos --no-fatal-warnings lib/models lib/desktop
```

- [ ] **Step 5: Commit**

```bash
git add flutter/lib/models/window_view.dart flutter/test/window_view_test.dart .github/workflows/window-view-test.yml
git commit -m "feat(window-view): crop geometry and its tests"
```

Vérification : après un push autorisé, `gh run list --repo kitpedago/rustdesk --workflow window-view-test.yml`. Attendu : 6 tests verts. Si `flutter analyze` remonte des erreurs déjà présentes sur `gd-remote`, les noter et retirer cette seule ligne.

---

### Task 2: Protocole et PC distant

**Files:**
- Modify: `libs/base/protos/message.proto` (avant `message Misc`, et dans son `oneof`)
- Modify: `Cargo.toml:114` (features `winapi`)
- Create: `src/server/window_view.rs`
- Modify: `src/server.rs:75` (déclaration du module)
- Modify: `src/server/connection.rs` (champ, initialisation, annonce, réception)

**Interfaces:**
- Produces: messages `WindowInfo{id,title}`, `WindowList{windows}`, `WindowRect{id,x,y,width,height,gone}`, `WindowViewAction{oneof list|select|stop}` ; `window_view::send_list(ConnInner)`, `window_view::WindowView::start(u64, ConnInner)` ; clé `support_window_view`.

- [ ] **Step 1: Ajouter les messages**, juste avant `message Misc {`

```proto
// GD Remote: show a single window of the peer.
message WindowInfo {
  uint64 id = 1;
  string title = 2;
}

message WindowList { repeated WindowInfo windows = 1; }

message WindowRect {
  uint64 id = 1;
  sint32 x = 2;
  sint32 y = 3;
  int32 width = 4;
  int32 height = 5;
  // Closed, minimized or refused: the other fields but id are unset.
  bool gone = 6;
}

message WindowViewAction {
  oneof union {
    bool list = 1;
    uint64 select = 2;
    bool stop = 3;
  }
}
```

Dans le `oneof` de `Misc`, après `request_cursor_data = 39;` :

```proto
    // GD Remote fields, numbered far from upstream's.
    WindowViewAction window_view_action = 1001;
    WindowList window_list = 1002;
    WindowRect window_rect = 1003;
```

- [ ] **Step 2: Activer DWM** : dans `Cargo.toml`, liste `features` de `winapi`, ajouter `"dwmapi",` après `"winuser",`.

- [ ] **Step 3: Créer `src/server/window_view.rs`**

```rust
//! Lists, activates and tracks one top-level window for a controlling peer.

use super::{ConnInner, Subscriber};
use base::message_proto::{Message, Misc, WindowInfo, WindowList, WindowRect};
use hbb_common::log;
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};
use winapi::{
    shared::{
        minwindef::{BOOL, DWORD, FALSE, LPARAM, TRUE},
        windef::{HWND, RECT},
    },
    um::{dwmapi::DwmGetWindowAttribute, processthreadsapi::GetCurrentThreadId, winuser::*},
};

const EXTENDED_FRAME_BOUNDS: DWORD = 9;
const CLOAKED: DWORD = 14;
const MAX_TITLE: usize = 256;
const POLL: Duration = Duration::from_millis(200);

/// Tracks the selected window until dropped.
pub struct WindowView(Arc<AtomicBool>);

impl Drop for WindowView {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

impl WindowView {
    pub fn start(id: u64, mut conn: ConnInner) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::spawn(move || {
            crate::platform::try_change_desktop();
            // The id comes from the peer: only accept one we would list.
            if !list().iter().any(|w| w.id == id) {
                send_rect(&mut conn, id, None);
                return;
            }
            let hwnd = id as usize as HWND;
            activate(hwnd);
            let mut last = None;
            while !stopped.load(Ordering::Relaxed) {
                let bounds = bounds(hwnd);
                if bounds.is_none() {
                    send_rect(&mut conn, id, None);
                    return;
                }
                if bounds != last {
                    send_rect(&mut conn, id, bounds);
                    last = bounds;
                }
                std::thread::sleep(POLL);
            }
        });
        Self(stop)
    }
}

pub fn send_list(mut conn: ConnInner) {
    std::thread::spawn(move || {
        crate::platform::try_change_desktop();
        let mut misc = Misc::new();
        misc.set_window_list(WindowList {
            windows: list(),
            ..Default::default()
        });
        send(&mut conn, misc);
    });
}

fn send(conn: &mut ConnInner, misc: Misc) {
    let mut msg = Message::new();
    msg.set_misc(misc);
    conn.send(Arc::new(msg));
}

fn send_rect(conn: &mut ConnInner, id: u64, bounds: Option<(i32, i32, i32, i32)>) {
    let (x, y, width, height) = bounds.unwrap_or_default();
    let mut misc = Misc::new();
    misc.set_window_rect(WindowRect {
        id,
        x,
        y,
        width,
        height,
        gone: bounds.is_none(),
        ..Default::default()
    });
    send(conn, misc);
}

fn list() -> Vec<WindowInfo> {
    let mut windows: Vec<WindowInfo> = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut windows as *mut _ as LPARAM);
    }
    windows
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let windows = &mut *(lparam as *mut Vec<WindowInfo>);
    let tool = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW != 0;
    if IsWindowVisible(hwnd) == FALSE
        || tool
        || !GetWindow(hwnd, GW_OWNER).is_null()
        || is_cloaked(hwnd)
    {
        return TRUE;
    }
    let mut title = [0u16; MAX_TITLE + 1];
    let len = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as _);
    if len > 0 {
        windows.push(WindowInfo {
            id: hwnd as usize as u64,
            title: String::from_utf16_lossy(&title[..len as usize]),
            ..Default::default()
        });
    }
    TRUE
}

unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: DWORD = 0;
    DwmGetWindowAttribute(
        hwnd,
        CLOAKED,
        &mut cloaked as *mut _ as _,
        size_of::<DWORD>() as _,
    ) == 0
        && cloaked != 0
}

/// Visible frame in physical pixels, without the invisible resize borders.
fn bounds(hwnd: HWND) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        if IsWindow(hwnd) == FALSE || IsWindowVisible(hwnd) == FALSE || IsIconic(hwnd) != FALSE {
            return None;
        }
        let mut r: RECT = zeroed();
        let hr = DwmGetWindowAttribute(
            hwnd,
            EXTENDED_FRAME_BOUNDS,
            &mut r as *mut _ as _,
            size_of::<RECT>() as _,
        );
        if hr != 0 && GetWindowRect(hwnd, &mut r) == FALSE {
            return None;
        }
        Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
    }
}

fn activate(hwnd: HWND) {
    unsafe {
        if IsIconic(hwnd) != FALSE {
            ShowWindow(hwnd, SW_RESTORE);
        }
        // Windows only lets the foreground thread hand over the foreground.
        let current = GetCurrentThreadId();
        let front = GetWindowThreadProcessId(GetForegroundWindow(), null_mut());
        let attached =
            front != 0 && front != current && AttachThreadInput(current, front, TRUE) != FALSE;
        BringWindowToTop(hwnd);
        if SetForegroundWindow(hwnd) == FALSE {
            log::warn!("Window view: Windows refused to bring the window to the front");
        }
        if attached {
            AttachThreadInput(current, front, FALSE);
        }
    }
}
```

- [ ] **Step 4: Déclarer le module** dans `src/server.rs`, après `pub mod portable_service;`

```rust
#[cfg(windows)]
mod window_view;
```

- [ ] **Step 5: Brancher `src/server/connection.rs`**

Champ de `Connection`, après `terminal: bool,` :

```rust
    #[cfg(windows)]
    window_view: Option<super::window_view::WindowView>,
```

Initialisation, après `terminal: false,` :

```rust
            #[cfg(windows)]
            window_view: None,
```

Annonce, dans le bloc `#[cfg(target_os = "windows")]` qui insère `is_installed` :

```rust
            platform_additions.insert("support_window_view".into(), json!(true));
```

Réception, dans `match misc.union`, juste avant le commentaire `// Only to a connection the cursor service would send the shape to.` :

```rust
                    #[cfg(windows)]
                    Some(misc::Union::WindowViewAction(action)) => {
                        use base::message_proto::window_view_action::Union;
                        let allowed = self.is_remote() && self.peer_keyboard_enabled();
                        match action.union {
                            Some(Union::List(_)) if allowed => {
                                super::window_view::send_list(self.inner.clone());
                            }
                            Some(Union::Select(id)) if allowed => {
                                self.window_view = Some(super::window_view::WindowView::start(
                                    id,
                                    self.inner.clone(),
                                ));
                            }
                            Some(Union::Stop(_)) => self.window_view = None,
                            _ => {}
                        }
                    }
```

- [ ] **Step 6: Commit**

```bash
git add libs/base/protos/message.proto Cargo.toml src/server.rs src/server/window_view.rs src/server/connection.rs
git commit -m "feat(window-view): list, activate and track a window on the host"
```

---

### Task 3: Passage des messages vers Flutter

**Files:**
- Modify: `src/ui_session_interface.rs` (après `toggle_privacy_mode`, et trait `InvokeUiSession`)
- Modify: `src/client/io_loop.rs` (après le bras `FollowCurrentDisplay`)
- Modify: `src/flutter.rs` (après `set_platform_additions`)
- Modify: `src/flutter_ffi.rs` (après `session_toggle_privacy_mode`)
- Modify: `flutter/lib/web/bridge.dart` (après `sessionTogglePrivacyMode`)

**Interfaces:**
- Consumes: les messages de la Task 2.
- Produces: côté Dart, `bind.sessionWindowView(sessionId:, action:, windowId:)` avec `action` parmi `list`, `select`, `stop` ; événements `window_list` (`windows` : JSON `[{id,title}]`) et `window_rect` (`id,x,y,width,height,gone`, en texte).

- [ ] **Step 1: Envoi**, dans `src/ui_session_interface.rs` après `toggle_privacy_mode`

```rust
    pub fn window_view_action(&self, action: window_view_action::Union) {
        let mut misc = Misc::new();
        misc.set_window_view_action(WindowViewAction {
            union: Some(action),
            ..Default::default()
        });
        let mut msg_out = Message::new();
        msg_out.set_misc(misc);
        self.send(Data::Message(msg_out));
    }
```

Dans le trait, après `handle_terminal_response`, avec corps par défaut (Sciter n'a rien à faire) :

```rust
    fn set_window_list(&self, _list: WindowList) {}
    fn set_window_rect(&self, _rect: WindowRect) {}
```

- [ ] **Step 2: Réception**, dans `src/client/io_loop.rs`

```rust
                    Some(misc::Union::WindowList(list)) => {
                        self.handler.set_window_list(list);
                    }
                    Some(misc::Union::WindowRect(rect)) => {
                        self.handler.set_window_rect(rect);
                    }
```

- [ ] **Step 3: Événements**, dans `src/flutter.rs`

```rust
    fn set_window_list(&self, list: WindowList) {
        let windows: Vec<_> = list
            .windows
            .iter()
            .map(|w| serde_json::json!({"id": w.id.to_string(), "title": w.title}))
            .collect();
        self.push_event(
            "window_list",
            &[("windows", &serde_json::Value::from(windows).to_string())],
            &[],
        );
    }

    fn set_window_rect(&self, r: WindowRect) {
        self.push_event(
            "window_rect",
            &[
                ("id", &r.id.to_string()),
                ("x", &r.x.to_string()),
                ("y", &r.y.to_string()),
                ("width", &r.width.to_string()),
                ("height", &r.height.to_string()),
                ("gone", &r.gone.to_string()),
            ],
            &[],
        );
    }
```

- [ ] **Step 4: FFI**, dans `src/flutter_ffi.rs`

```rust
pub fn session_window_view(session_id: SessionID, action: String, window_id: String) {
    use base::message_proto::window_view_action::Union;
    let action = match action.as_str() {
        "list" => Union::List(true),
        "stop" => Union::Stop(true),
        "select" => match window_id.parse() {
            Ok(id) => Union::Select(id),
            Err(e) => {
                log::error!("Invalid window id {window_id}: {e}");
                return;
            }
        },
        _ => {
            log::error!("Unknown window view action {action}");
            return;
        }
    };
    if let Some(session) = sessions::get_session_by_session_id(&session_id) {
        session.window_view_action(action);
    }
}
```

- [ ] **Step 5: Souche web**, dans `flutter/lib/web/bridge.dart`

```dart
  Future<void> sessionWindowView(
      {required UuidValue sessionId,
      required String action,
      required String windowId,
      dynamic hint}) {
    return Future.value();
  }
```

- [ ] **Step 6: Commit**

```bash
git add src/ui_session_interface.rs src/client/io_loop.rs src/flutter.rs src/flutter_ffi.rs flutter/lib/web/bridge.dart
git commit -m "feat(window-view): carry window messages to the Flutter UI"
```

---

### Task 4: Recadrage de la session

**Files:**
- Modify: `flutter/lib/consts.dart:28`
- Modify: `flutter/lib/models/model.dart` (`FfiModel`)
- Modify: `flutter/lib/models/input_model.dart` (`onPointUpImage`)
- Modify: `flutter/lib/desktop/pages/remote_page.dart` (`_ImagePaintState`)
- Modify: `flutter/lib/desktop/pages/remote_tab_page.dart:534`

**Interfaces:**
- Consumes: Task 1 (`WindowView`, `RemoteWindow`, `cropToDisplay`, `displayOf`), Task 3 (`sessionWindowView`, événements).
- Produces: `FfiModel.windowView`, `FfiModel.remoteWindows` (`RxList<RemoteWindow>`), `requestWindowList()`, `selectWindow(RemoteWindow) -> Future<bool>`, `leaveWindowView({bool tellPeer, bool notice})`, `flushWindowRect()` ; constante `kPlatformAdditionsSupportWindowView`.

- [ ] **Step 1: Constante** dans `consts.dart`

```dart
const String kPlatformAdditionsSupportWindowView = "support_window_view";
```

- [ ] **Step 2: État dans `FfiModel`**. Importer `window_view.dart`, puis ajouter après `Rect? displaysRect() => ...;`

```dart
  // Single remote window shown instead of the whole display.
  WindowView? _windowView;
  Rect? _pendingWindowRect;
  Completer<bool>? _windowViewReady;
  final remoteWindows = <RemoteWindow>[].obs;
  WindowView? get windowView => _windowView;

  Rect? _viewRect() {
    final display = displaysRect();
    final window = _windowView?.rect;
    if (display == null || window == null) return display;
    return cropToDisplay(window, display) ?? display;
  }

  void requestWindowList() => bind.sessionWindowView(
      sessionId: sessionId, action: 'list', windowId: '');

  /// True once the view is cropped to the window.
  Future<bool> selectWindow(RemoteWindow window) {
    _finishWindowSelection(false);
    _pendingWindowRect = null;
    _windowView = WindowView(window.id, window.title);
    final ready = _windowViewReady = Completer<bool>();
    bind.sessionWindowView(
        sessionId: sessionId, action: 'select', windowId: window.id);
    return ready.future.timeout(const Duration(seconds: 3), onTimeout: () {
      if (identical(_windowViewReady, ready)) leaveWindowView(notice: true);
      return false;
    });
  }

  void _finishWindowSelection(bool ok) {
    final ready = _windowViewReady;
    _windowViewReady = null;
    if (ready != null && !ready.isCompleted) ready.complete(ok);
  }

  Future<void> leaveWindowView(
      {bool tellPeer = true, bool notice = false}) async {
    if (_windowView == null) return;
    _windowView = null;
    _pendingWindowRect = null;
    _finishWindowSelection(false);
    if (tellPeer) {
      bind.sessionWindowView(
          sessionId: sessionId, action: 'stop', windowId: '');
    }
    _setWindowViewTitle(null);
    if (notice) showToast(translate('window-view-ended'));
    await updateCurDisplay(sessionId);
    notifyListeners();
  }

  void _setWindowViewTitle(String? title) {
    final id = parent.target?.id;
    if (id == null) return;
    try {
      PeerStringOption.find(id, 'tabLabel').value = title ??
          getDesktopTabLabel(
              id, bind.mainGetPeerOptionSync(id: id, key: 'alias'));
    } catch (_) {
      // The tab is already gone.
    }
    WindowController.fromWindowId(stateGlobal.windowId)
        .setTitle(title ?? getWindowNameWithId(id));
  }

  Future<void> handleWindowRect(Map<String, dynamic> evt) async {
    final view = _windowView;
    if (view == null) return;
    if (evt['id'] != view.id) {
      // Before the first answer this is the previous window's last position.
      // Later, another local window of this peer has taken the view over.
      if (view.rect != null) await leaveWindowView(tellPeer: false);
      return;
    }
    if (evt['gone'] == 'true') {
      await leaveWindowView(tellPeer: false, notice: true);
      return;
    }
    final rect = Rect.fromLTWH(
        double.parse(evt['x']),
        double.parse(evt['y']),
        double.parse(evt['width']),
        double.parse(evt['height']));
    if (parent.target?.inputModel.hasPressedButtons == true) {
      // Moving the crop under a drag would feed back into the drag.
      _pendingWindowRect = rect;
      return;
    }
    await _applyWindowRect(view, rect);
  }

  Future<void> flushWindowRect() async {
    final view = _windowView;
    final rect = _pendingWindowRect;
    _pendingWindowRect = null;
    if (view != null && rect != null) await _applyWindowRect(view, rect);
  }

  Future<void> _applyWindowRect(WindowView view, Rect rect) async {
    final ffi = parent.target;
    if (ffi == null) return;
    final display = displayOf(rect, [
      for (final d in _pi.displays)
        Rect.fromLTWH(d.x, d.y, d.width.toDouble(), d.height.toDouble())
    ]);
    if (display == null) {
      await leaveWindowView(notice: true);
      return;
    }
    view.rect = rect;
    view.display = display;
    if (_pi.currentDisplay != display) {
      openMonitorInTheSameTab(display, ffi, _pi,
          updateCursorPos: false, recordSelection: false);
    }
    await updateCurDisplay(sessionId);
    if (_windowViewReady != null) {
      _setWindowViewTitle(view.title);
      _finishWindowSelection(true);
    }
    notifyListeners();
  }
```

- [ ] **Step 3: Brancher dans `FfiModel`**

Dans `updateCurDisplay`, remplacer `final newRect = displaysRect();` par `final newRect = _viewRect();`.

Dans `startEventListener`, après la branche `sync_platform_additions` :

```dart
      } else if (name == 'window_list') {
        remoteWindows.value = RemoteWindow.parseList(evt['windows'] ?? '');
      } else if (name == 'window_rect') {
        await handleWindowRect(evt);
```

Au début de `switchToNewDisplay`, avant `pi.currentDisplay = display;` :

```dart
    if (_windowView != null && _windowView!.display != display) {
      // The user picked a monitor.
      leaveWindowView();
    }
```

Au début de `handlePeerInfo` (une reconnexion fait oublier la sélection à l'hôte) :

```dart
    if (_windowView != null) {
      _windowView = null;
      _pendingWindowRect = null;
      _finishWindowSelection(false);
      _setWindowViewTitle(null);
    }
```

- [ ] **Step 4: Relâchement de souris** dans `input_model.dart`. Après `int _lastButtons = 0;` :

```dart
  bool get hasPressedButtons => _lastButtons != 0;
```

Première ligne de `onPointUpImage` :

```dart
    // After this handler: the release itself still uses the frozen crop.
    if (e.buttons == 0) {
      Future.microtask(() => parent.target?.ffiModel.flushWindowRect());
    }
```

- [ ] **Step 5: Image** dans `remote_page.dart`. Ajouter en fin de fichier :

```dart
/// Hides what surrounds the selected remote window.
class _WindowViewClipper extends CustomClipper<Rect> {
  final Rect rect;
  const _WindowViewClipper(this.rect);
  @override
  Rect getClip(Size size) => rect;
  @override
  bool shouldReclip(_WindowViewClipper old) => old.rect != rect;
}
```

Ajouter dans `_ImagePaintState` :

```dart
  Widget _clipToWindow(Widget child, Offset offset, double s) {
    final ffiModel = widget.ffi.ffiModel;
    final rect = ffiModel.rect;
    if (ffiModel.windowView?.rect == null || rect == null) return child;
    return ClipRect(
        clipper: _WindowViewClipper(offset & (rect.size * s)), child: child);
  }

  /// Where the display image starts, relative to the shown rect.
  Offset _imageOrigin() {
    final ffiModel = widget.ffi.ffiModel;
    final rect = ffiModel.rect;
    final display = ffiModel.displaysRect();
    if (ffiModel.windowView?.rect == null || rect == null || display == null) {
      return Offset.zero;
    }
    return display.topLeft - rect.topLeft;
  }
```

`_BuildPaintTextureRender`, remplacer le `return` final :

```dart
    return _clipToWindow(
        SizedBox(
          width: size.width,
          height: size.height,
          child: Stack(children: children),
        ),
        offset,
        s);
```

`_buildScrollbarNonTextureRender`, remplacer le `return` :

```dart
    final origin = _imageOrigin();
    return _clipToWindow(
        CustomPaint(
          size: imageSize,
          painter: ImagePainter(
              image: m.image, x: origin.dx, y: origin.dy, scale: sizeScale),
        ),
        Offset.zero,
        s);
```

`_buildScrollAutoNonTextureRender`, remplacer le `return` :

```dart
    final origin = _imageOrigin();
    return _clipToWindow(
        CustomPaint(
          size: Size(c.size.width, c.size.height),
          painter: ImagePainter(
              image: m.image,
              x: c.x / sizeScale + origin.dx,
              y: c.y / sizeScale + origin.dy,
              scale: sizeScale),
        ),
        Offset(c.x, c.y),
        s);
```

- [ ] **Step 6: Glisser entre fenêtres locales** : dans `remote_tab_page.dart`, branche `kWindowEventRemoteWindowCoords`, remplacer `ffi.ffiModel.displaysRect()` par `ffi.ffiModel.rect`.

- [ ] **Step 7: Commit**

```bash
git add flutter/lib/consts.dart flutter/lib/models flutter/lib/desktop/pages
git commit -m "feat(window-view): crop the session to the selected window"
```

---

### Task 5: Bouton « Fenêtre »

**Files:**
- Modify: `flutter/lib/desktop/widgets/remote_toolbar.dart`
- Modify: `src/lang/en.rs`, `src/lang/fr.rs`, `src/lang/template.rs`

**Interfaces:**
- Consumes: Task 4 (`requestWindowList`, `selectWindow`, `leaveWindowView`, `remoteWindows`, `windowView`), Task 1 (`fitLocalSize`).

- [ ] **Step 1: `onOpen` sur `_IconSubmenuButton`** : ajouter le champ `final VoidCallback? onOpen;`, le paramètre `this.onOpen,` au constructeur, et `onOpen: widget.onOpen,` au `SubmenuButton` de son `build`.

- [ ] **Step 2: Menu**, avant `class _ControlMenu`. Importer `dart:math` (`show max`) et `package:flutter_hbb/models/window_view.dart`.

```dart
class _WindowMenu extends StatelessWidget {
  final FFI ffi;
  final Function(bool) setFullscreen;
  const _WindowMenu({Key? key, required this.ffi, required this.setFullscreen})
      : super(key: key);

  @override
  Widget build(BuildContext context) {
    final ffiModel = Provider.of<FfiModel>(context);
    final supported = isDesktop &&
        ffi.connType == ConnType.defaultConn &&
        ffiModel.keyboard &&
        !ffiModel.viewOnly &&
        ffiModel.pi.platformAdditions[kPlatformAdditionsSupportWindowView] ==
            true;
    if (!supported) return Offstage();
    return _IconSubmenuButton(
      tooltip: 'Window',
      icon: const Icon(Icons.web_asset, color: Colors.white, size: 20),
      color: ffiModel.windowView == null
          ? _ToolbarTheme.inactiveColor
          : _ToolbarTheme.blueColor,
      hoverColor: ffiModel.windowView == null
          ? _ToolbarTheme.hoverInactiveColor
          : _ToolbarTheme.hoverBlueColor,
      ffi: ffi,
      onOpen: ffiModel.requestWindowList,
      menuChildrenGetter: (_) => [
        if (ffiModel.windowView != null) ...[
          MenuButton(
              child: Text(translate('Entire screen')),
              onPressed: () => ffiModel.leaveWindowView(),
              ffi: ffi),
          Divider(),
        ],
        Obx(() => Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                for (final w in ffiModel.remoteWindows)
                  MenuButton(
                      child: SizedBox(
                          width: 320,
                          child: Text(w.title,
                              maxLines: 1, overflow: TextOverflow.ellipsis)),
                      onPressed: () => _select(w),
                      ffi: ffi),
              ],
            )),
      ],
    );
  }

  Future<void> _select(RemoteWindow window) async {
    if (!await ffi.ffiModel.selectWindow(window)) return;
    try {
      await _fitLocalWindow();
    } catch (e) {
      // The session window may have been closed meanwhile.
      debugPrint('Failed to fit the window view: $e');
    }
  }

  Future<void> _fitLocalWindow() async {
    final wc = WindowController.fromWindowId(stateGlobal.windowId);
    if (stateGlobal.fullscreen.isTrue) {
      setFullscreen(false);
      // Wait for the native fullscreen exit to update the window frame.
      await Future.delayed(const Duration(milliseconds: 700));
    }
    if (await wc.isMaximized()) {
      await wc.unmaximize();
      stateGlobal.setMaximized(false);
      await Future.delayed(const Duration(milliseconds: 300));
    }
    final remote = ffi.ffiModel.rect?.size;
    final canvas = ffi.canvasModel.getSize();
    if (remote == null || remote.isEmpty || canvas.isEmpty) return;
    final dpr = ffi.canvasModel.devicePixelRatio;
    final target = fitLocalSize(remote, canvas, dpr);
    // Native frames are in physical pixels on Windows, logical elsewhere.
    final unit = isWindows ? dpr : 1.0;
    final frame = await wc.getFrame();
    // Keep room for the toolbar.
    await wc.setFrame(Rect.fromLTWH(
        frame.left,
        frame.top,
        max(300 * unit, frame.width + (target.width - canvas.width) * unit),
        max(300 * unit, frame.height + (target.height - canvas.height) * unit)));
  }
}
```

- [ ] **Step 3: Ajouter le bouton** dans `_buildToolbar`, juste avant l'ajout de `_ControlMenu`

```dart
    toolbarItems
        .add(_WindowMenu(ffi: widget.ffi, setFullscreen: _setFullscreen));
```

- [ ] **Step 4: Traductions**. `grep -n '"Window"\|"Entire screen"' src/lang/en.rs src/lang/fr.rs src/lang/template.rs` doit être vide, puis ajouter avant `].iter()`, en vérifiant que la ligne précédente finit par une virgule :

`src/lang/fr.rs`
```rust
        ("Window", "Fenêtre"),
        ("Entire screen", "Écran entier"),
        ("window-view-ended", "La fenêtre distante n'est plus disponible : retour à l'écran entier."),
```

`src/lang/en.rs`
```rust
        ("window-view-ended", "The remote window is no longer available: back to the entire screen."),
```

`src/lang/template.rs`
```rust
        ("Window", ""),
        ("Entire screen", ""),
        ("window-view-ended", ""),
```

- [ ] **Step 5: Commit**

```bash
git add flutter/lib/desktop/widgets/remote_toolbar.dart src/lang/en.rs src/lang/fr.rs src/lang/template.rs
git commit -m "feat(window-view): toolbar button to pick a remote window"
```

---

### Task 6: Compilation, essai réel, documentation

**Files:**
- Modify: `SUIVI-GD-REMOTE.md`, `MODE-D-EMPLOI.md`

- [ ] **Step 1: Demander l'accord de gducos**, puis pousser la branche (dépôt public) et lancer la compilation sur un tag à part, pour ne pas écraser la prerelease `dev`

```bash
git push github feat/fenetre-isolee
gh workflow run gd-remote.yml --repo kitpedago/rustdesk --ref feat/fenetre-isolee -f upload-tag=dev-fenetre
```

Attendu : `window-view-test.yml` vert, puis `gd-remote.yml` vert, test d'installation compris.

- [ ] **Step 2: Essai réel** avec la version `dev-fenetre` sur les deux PC

| # | Essai | Attendu |
|---|---|---|
| 1 | Bloc-notes choisi, puis saisie et clics aux quatre coins | Cadre exact, clics justes |
| 2 | Hôte à 100 %, 125 %, 150 % | Idem, sans décalage |
| 3 | Fenêtre cachée derrière une autre | Passe au premier plan |
| 4 | Appli lancée en administrateur, hôte installé puis portable | Installé : fonctionne. Portable : noter le résultat |
| 5 | Fenêtre distante déplacée, puis passée sur le second écran | Le cadre suit |
| 6 | Fenêtre réduite, puis fermée | Retour à l'écran entier, avec message |
| 7 | Session locale en plein écran, puis agrandie | La fenêtre locale se réduit à la bonne taille |
| 8 | Rendu par texture activé, puis désactivé (Paramètres) | Même cadre |
| 9 | Coupure réseau et reconnexion | Écran entier, titre d'origine |
| 10 | Hôte en ancienne version | Bouton absent |

- [ ] **Step 3: Documenter** : ajouter à `MODE-D-EMPLOI.md` l'usage (trois étapes de la spec, plus la mention « l'écran complet transite toujours ») et à `SUIVI-GD-REMOTE.md` la décision, le lien vers la spec et les résultats réels des essais.

- [ ] **Step 4: Commit**

```bash
git add SUIVI-GD-REMOTE.md MODE-D-EMPLOI.md
git commit -m "docs: single remote window view"
```

Fusion dans `gd-remote` et publication : sur décision de gducos, après les essais.
