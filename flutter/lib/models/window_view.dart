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
