//! Android phones Aurora drives: the emulators on this machine.
//!
//! The agent's `phone_*` tools (`tools/phone/`) and, later, the dock's phone
//! panel both stand on this module. It needs no window, so it is part of the
//! headless core.
//!
//! How a phone is reached, and why:
//!
//! - **Finding the Android tools** ([`sdk`]) never assumes one machine's
//!   layout. The folder the user chose in Settings wins, then `ANDROID_HOME`,
//!   `ANDROID_SDK_ROOT`, the platform's default install folder, and finally an
//!   `adb` on the PATH. When something is missing, [`sdk::SetupReport`] says
//!   what and how to get it, in words a settings page can show.
//! - **The phones** ([`avd`]) are the virtual devices set up with Android
//!   Studio or `avdmanager`, read from their `.ini` files, so listing them
//!   starts nothing.
//! - **Running emulators** ([`running`]) announce themselves in a discovery
//!   file with their gRPC port and access token. Aurora reads those, so an
//!   emulator the user started by hand is driven the same way as one Aurora
//!   started.
//! - **The screen, touch and keys** go over the emulator's own gRPC control
//!   channel ([`grpc`]), the one Android Studio uses for its embedded
//!   emulator: frames in a few milliseconds, real multi-touch, no `adb input`
//!   process per tap.
//! - **Everything else** (apps, logs, the element tree, settings) goes over
//!   `adb` ([`adb`]), which every emulator also speaks.
//! - **Starting one** ([`launch`]) runs the emulator with its window hidden and
//!   its control channel on. An emulator Aurora started is stopped when Aurora
//!   exits; one the user started is never stopped by Aurora unless asked.

pub mod adb;
pub mod avd;
pub mod commands;
pub mod config;
pub mod device;
pub mod events;
pub mod grpc;
pub mod keyboard;
pub mod launch;
pub mod manager;
pub mod panel;
pub mod running;
pub mod sdk;
pub mod shape;
pub mod stream;
pub mod ui;
