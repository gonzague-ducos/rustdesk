import 'dart:ffi' hide Size;

import 'package:ffi/ffi.dart';

import 'package:win32/win32.dart' as win32;

/// Get windows target build number.
///
/// [Note]
/// Please use this function wrapped with `Platform.isWindows`.
int getWindowsTargetBuildNumber_() {
  final rtlGetVersion = DynamicLibrary.open('ntdll.dll').lookupFunction<
      Void Function(Pointer<win32.OSVERSIONINFOEX>),
      void Function(Pointer<win32.OSVERSIONINFOEX>)>('RtlGetVersion');
  final osVersionInfo = _getOSVERSIONINFOEXPointer();
  rtlGetVersion(osVersionInfo);
  int buildNumber = osVersionInfo.ref.dwBuildNumber;
  calloc.free(osVersionInfo);
  return buildNumber;
}

/// Tells the Flutter view of the foreground window that the left button is up.
///
/// A native window move swallows the release, so Flutter would keep reporting
/// the button as pressed.
///
/// [Note]
/// Please use this function wrapped with `Platform.isWindows`.
void releaseFlutterLeftButton() {
  final className = 'FLUTTERVIEW'.toNativeUtf16();
  final view = win32.FindWindowEx(
      win32.GetForegroundWindow(), 0, className, nullptr);
  calloc.free(className);
  if (view != 0) win32.PostMessage(view, win32.WM_LBUTTONUP, 0, 0);
}

/// Native handle of the desktop_multi_window window called [title], or 0.
///
/// [Note]
/// Please use this function wrapped with `Platform.isWindows`.
int findMultiWindow(String title) {
  final className = 'RustdeskMultiWindow'.toNativeUtf16();
  final name = title.toNativeUtf16();
  final window = win32.FindWindow(className, name);
  calloc.free(className);
  calloc.free(name);
  return window;
}

/// Get Windows OS version pointer
///
/// [Note]
/// Please use this function wrapped with `Platform.isWindows`.
Pointer<win32.OSVERSIONINFOEX> _getOSVERSIONINFOEXPointer() {
  final pointer = calloc<win32.OSVERSIONINFOEX>();
  pointer.ref
    ..dwOSVersionInfoSize = sizeOf<win32.OSVERSIONINFOEX>()
    ..dwBuildNumber = 0
    ..dwMajorVersion = 0
    ..dwMinorVersion = 0
    ..dwPlatformId = 0
    ..szCSDVersion = ''
    ..wServicePackMajor = 0
    ..wServicePackMinor = 0
    ..wSuiteMask = 0
    ..wProductType = 0
    ..wReserved = 0;
  return pointer;
}
