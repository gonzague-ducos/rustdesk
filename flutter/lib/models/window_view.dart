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

/// A remote application shown in a local window of its own.
class WindowView {
  final String id;
  final String title;

  /// The number its video frames carry.
  final int display;
  Rect rect;
  WindowView(this.id, this.title, this.display, this.rect);

  Map<String, dynamic> toJson() => {
        'id': id,
        'title': title,
        'display': display,
        'rect': [rect.left, rect.top, rect.width, rect.height],
      };

  static WindowView fromJson(Map<String, dynamic> m) {
    final r = [for (final v in m['rect'] as List) (v as num).toDouble()];
    return WindowView(m['id'], m['title'], m['display'],
        Rect.fromLTWH(r[0], r[1], r[2], r[3]));
  }
}

/// [title] followed by the computer it comes from, the alias if there is one.
String appWindowTitle(
    String title, String alias, String hostname, String peerId) {
  final origin = [alias, hostname, peerId].firstWhere((s) => s.isNotEmpty,
      orElse: () => '');
  if (origin.isEmpty) return title;
  return title.isEmpty ? origin : '$title · $origin';
}

Rect windowRectOf(Map<String, dynamic> evt) => Rect.fromLTWH(
    double.parse(evt['x']),
    double.parse(evt['y']),
    double.parse(evt['width']),
    double.parse(evt['height']));

/// Index of the screen showing the largest part of [window].
int? screenOf(Rect window, List<Rect> screens) {
  int? best;
  double bestArea = 0;
  for (var i = 0; i < screens.length; i++) {
    final r = window.intersect(screens[i]);
    if (r.width > 0 && r.height > 0 && r.width * r.height > bestArea) {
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
