//! The phone doctrine, compiled into the binary.
//!
//! Same shape as [`crate::tools::browser::guide`]: standing guidance, never a
//! skill, delivered by a tool so it costs nothing on the turns that never
//! touch a phone. What it encodes is the set of mistakes the tools cannot
//! prevent by themselves: tapping a guessed position, judging a screen that
//! is still loading, and confusing device pixels with screen coordinates.

pub const PHONE_GUIDE: &str = r#"# Driving the Android phone

Aurora drives Android emulators on this machine. Aurora starts them with no
window of their own; the user may also have started one by hand. There is one
CURRENT phone at a time, like the one browser panel: every tool acts on it
unless you pass `"device"` (a name or a serial such as `emulator-5554`).

All four phone tools are optional tools: discover each with `tool_search`
(`select:phone_device,phone_screen,phone_touch,phone_keys`) and run it through
`call_tool`.

## Start by finding out what is there

`phone_device {}` lists the virtual phones on this machine, which are running,
which one is current, and anything missing from the Android setup. Read it
before starting anything: the user often has a phone running already, showing
their app.

`phone_device {"start": "default"}` starts the default phone (or `"start":
"Pixel9_API36"` a named one) and waits until Android has booted, up to five
minutes on a cold boot. A phone that is already running is reused, never
started twice. Stop one only when asked, or when you started it and the work
is done: `phone_device {"stop": "current"}`.

If the Android SDK, the emulator, or a virtual phone is missing, the tools say
exactly what and how to get it. Tell the user; do not try to install the SDK
yourself.

## One coordinate space: the screenshot's pixels

`phone_screen` returns a picture of the screen, at most 1024 pixels on its
long side, and says its size ("screen 473×1024"). Every x, y you give
`phone_touch`, and every position `phone_screen` reports, is in THOSE pixels:
the picture you are looking at. Never convert to device pixels; Aurora does.

## Tap by name, not by guess

A position read off a picture is a guess, and a guess that lands on the
neighbouring button succeeds silently. Prefer names:

    phone_screen {"find": "place order"}      → the matching elements and where they are
    phone_touch  {"target": "Place order"}    → taps the best match

`target` matches an element's text, its content description (what Flutter
and Compose apps publish) or its id, exact matches first, enabled controls
before disabled ones. When several match, the result says which one it used.
Use x, y for what has no name: a spot on a map, a canvas, a game.

`phone_screen {"elements": true}` lists every named or actionable element
with its centre. Reading the elements takes a few seconds (Android's
`uiautomator`); a plain screenshot takes a fraction of one. An app animating
without pause cannot be read this way; the result says so, and the
screenshot still works.

## Gestures

- Tap: `{"target": "Save"}` or `{"x": 200, "y": 640}`; `"taps": 2` double-taps.
- Press and hold: `"hold_ms": 800`.
- Swipe or drag: `{"x":…, "y":…, "to_x":…, "to_y":…, "duration_ms": 300}`; add
  `"hold_ms"` to press first (drag and drop, reordering a list).
- Scroll: `{"scroll": "down"}` moves the CONTENT down the page (the finger goes
  up), like a mouse wheel. Add `"target"` to scroll inside one list, and
  `"distance"` (screen pixels) for less than most of a screen.
- Pinch: `{"pinch": "out"}` zooms in, `"in"` zooms out, around `target` or x, y.
- Screen edges are Android's own gestures: a swipe starting at the top edge
  opens the notification shade, at the bottom edge goes home, at a side edge
  goes back. `scroll` keeps clear of them; a hand-made swipe from x, y must too.
  If the shade opened by mistake, `phone_keys {"key": "back"}` closes it.

Every touch and key call takes `"see": true` to return a screenshot after the
screen settles (`settle_ms`, default 400): "tap, then look" in one call.

## Keys and text

`phone_keys {"text": "Chattogram"}` types into the FOCUSED field: tap the
field first. `"clear": true` empties the field before typing. `"key"` presses
one key: back, home, recents, enter, delete, tab, escape, up, down, left,
right, power, volume_up, volume_down. Text outside plain English characters
(Bangla, Chinese, emoji) goes through ADBKeyBoard, a small keyboard app
Aurora installs on the phone the first time it is needed and switches back
from after each call; if it cannot be installed, through the field's own
Paste button. Every call reads the field back: trust "The field now reads",
not "Typed".

## Wait for the screen, do not guess at it

After a tap that loads something, `phone_screen {"wait_for": "Order placed"}`
waits (up to `timeout_ms`, default 10 s) until that text is on screen, then
looks. A screenshot of a loading screen read as the result is the most common
wrong conclusion.

## Apps, links and logs

- `phone_device {"apps": true}` lists installed apps (not the system's).
- `{"install": "build/app/outputs/flutter-apk/app-debug.apk"}` installs or
  updates an APK (paths are relative to the project).
- `{"open": "com.example.app"}` launches an app; `{"close": …}` force-stops it;
  `{"clear": …}` wipes its data, which logs the user out: only when asked.
- `{"url": "https://…"}` opens a link; an app's deep link opens that screen.
- `{"logs": "flutter"}` reads recent log lines containing a word
  (`{"logs": "all"}` for all, `"lines"` for how many). Flutter's `print` and
  errors appear under `flutter`.
- `{"rotate": "landscape"}`, `{"dark": true}`, `{"battery": "15"}`,
  `{"location": {"lat": 22.35, "lng": 91.78}}` change the phone for testing.
  They stay changed: put them back when you are done.
- `{"shell": "…"}` runs a command ON the phone (`adb shell`).
- `{"adb": "…"}` runs any adb command for the current phone from the
  computer's side, when no action covers it: `"reverse tcp:8080 tcp:8080"`
  lets the app on the phone reach a server on this machine's localhost (do
  this before testing an app against a local backend), `"push …"`,
  `"pull …"`, `"forward …"`, `"emu …"`. `phone_device {}` also prints the adb
  path for use from the shell.

## Flutter

`flutter run` is a long-running process: start it with `shell_spawn` or the
`terminal` tool, not `shell_execute`. Hot reload is typing `r` into that
terminal, hot restart `R`. A phone started by Aurora is an ordinary emulator
to `flutter devices` and `adb`.

## Order that works

1. `phone_device {}`: what exists, what runs
2. `phone_device {"start": "default"}` only if nothing suitable is running
3. `phone_screen {}`: see it
4. `phone_screen {"find": "…"}` for what you must touch
5. `phone_touch` / `phone_keys` with `"see": true`, or `phone_screen
   {"wait_for": "…"}` for what should follow
6. `phone_device {"logs": "…"}` when something did not behave
"#;
