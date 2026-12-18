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

/// Local [frame] changed so that its [canvas] shows [remote] 1:1, as far as
/// [screen] allows. All in the same unit.
Rect fitFrame(Rect frame, Size canvas, Size remote, Rect? screen,
    {double minSide = 0}) {
  var w = max(minSide, frame.width - canvas.width + remote.width);
  var h = max(minSide, frame.height - canvas.height + remote.height);
  var x = frame.left;
  var y = frame.top;
  if (screen != null) {
    w = min(w, screen.width);
    h = min(h, screen.height);
    x = max(screen.left, min(x, screen.right - w));
    y = max(screen.top, min(y, screen.bottom - h));
  }
  return Rect.fromLTWH(x, y, w, h);
}
