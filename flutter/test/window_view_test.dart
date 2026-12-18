import 'dart:convert';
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

  test('the local frame follows the remote size within the screen', () {
    const frame = Rect.fromLTWH(100, 100, 816, 608);
    const canvas = Size(800, 600);
    expect(fitFrame(frame, canvas, canvas, main), frame);
    expect(fitFrame(frame, canvas, const Size(1000, 700), main),
        const Rect.fromLTWH(100, 100, 1016, 708));
    // Moved back so that it stays on screen.
    expect(
        fitFrame(const Rect.fromLTWH(1900, 100, 800, 600), canvas,
            const Size(1000, 700), main),
        const Rect.fromLTWH(1560, 100, 1000, 700));
    expect(fitFrame(frame, canvas, const Size(4000, 3000), main), main);
    expect(fitFrame(frame, canvas, const Size(10, 10), null, minSide: 200).size,
        const Size(200, 200));
  });

  test('an application survives the trip to its own window', () {
    final v = WindowView('42', 'Excel')
      ..rect = const Rect.fromLTWH(1920, 0, 800, 600);
    final r = WindowView.fromJson(jsonDecode(jsonEncode(v.toJson())));
    expect(r.id, '42');
    expect(r.title, 'Excel');
    expect(r.rect, v.rect);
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
