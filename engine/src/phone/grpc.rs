//! The emulator's own control channel: gRPC on 127.0.0.1.
//!
//! This is the service Android Studio uses to show an emulator inside its
//! window (`android.emulation.control.EmulatorController`, defined in the
//! SDK's `emulator/lib/emulator_controller.proto`). Aurora uses the status,
//! one screenshot, a stream of frames, touch, the clipboard and the device's
//! physical rotation.
//!
//! Keys are NOT sent here. `sendKey` (and `streamInputEvent`, and a raw
//! `AndroidEvent`) reach nothing on a phone whose settings say
//! `hw.keyboard = no`: the emulator then gives Android no keyboard device to
//! deliver them to. Measured 2026-11-24 with `getevent` on such a phone:
//! every key route arrived as zero kernel events while a touch arrived whole.
//! `adb shell input keyevent` works on every phone (about 40 ms), so keys and
//! typing go that way (`device::Device::key`).
//!
//! The messages are written out here by hand instead of generated: the proto
//! is 1,300 lines and Aurora reads a dozen fields of it, and a generator would
//! need `protoc` on every machine that builds Aurora. Field numbers and types
//! are copied from the proto; prost skips the fields this file leaves out, so
//! an emulator that sends more is still read. Enums are sent as their numbers.

use std::time::Duration;

use tonic::codec::ProstCodec;
use tonic::codegen::http::uri::PathAndQuery;
use tonic::transport::{Channel, Endpoint};

const SERVICE: &str = "/android.emulation.control.EmulatorController/";

/// `ImageFormat.ImgFormat`.
pub const IMG_PNG: i32 = 0;
pub const IMG_RGB888: i32 = 2;

/// The largest reply Aurora accepts. tonic's default is 4 MiB, and one raw
/// frame is width × height × 3 bytes: a 824 × 1785 picture (a tall phone in a
/// large panel) is 4.4 MB, so the stream died on its first frame with
/// "decoded message length too large" (aurora.log, 2026-11-24 15:45). The
/// largest frame Aurora asks for ([`super::panel::MAX_FRAME_PIXELS`]) is well
/// under this.
const MAX_REPLY_BYTES: usize = 64 * 1024 * 1024;

/// `PhysicalModelValue.PhysicalType.ROTATION`.
const PHYSICAL_ROTATION: i32 = 1;

#[derive(Clone, PartialEq, prost::Message)]
pub struct ParameterValue {
    #[prost(float, repeated, tag = "1")]
    pub data: Vec<f32>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct PhysicalModelValue {
    #[prost(int32, tag = "1")]
    pub target: i32,
    #[prost(int32, tag = "2")]
    pub status: i32,
    #[prost(message, optional, tag = "3")]
    pub value: Option<ParameterValue>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Rotation {
    /// `SkinRotation`: 0 portrait, 1 landscape, 2 reverse portrait, 3 reverse landscape.
    #[prost(int32, tag = "1")]
    pub rotation: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ImageFormat {
    #[prost(int32, tag = "1")]
    pub format: i32,
    #[prost(message, optional, tag = "2")]
    pub rotation: Option<Rotation>,
    /// Wanted width; the emulator keeps the aspect ratio and never exceeds it.
    #[prost(uint32, tag = "3")]
    pub width: u32,
    #[prost(uint32, tag = "4")]
    pub height: u32,
    #[prost(uint32, tag = "5")]
    pub display: u32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Image {
    /// The format actually sent, with the real width, height and rotation.
    #[prost(message, optional, tag = "1")]
    pub format: Option<ImageFormat>,
    #[prost(bytes = "vec", tag = "4")]
    pub image: Vec<u8>,
    #[prost(uint32, tag = "5")]
    pub seq: u32,
    #[prost(uint64, tag = "6")]
    pub timestamp_us: u64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Touch {
    #[prost(int32, tag = "1")]
    pub x: i32,
    #[prost(int32, tag = "2")]
    pub y: i32,
    /// One id per finger, kept for the whole gesture.
    #[prost(int32, tag = "3")]
    pub identifier: i32,
    /// Non-zero while the finger is down; 0 lifts it. A finger never lifted
    /// stays down on the device.
    #[prost(int32, tag = "4")]
    pub pressure: i32,
    #[prost(int32, tag = "5")]
    pub touch_major: i32,
    #[prost(int32, tag = "6")]
    pub touch_minor: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct TouchEvent {
    #[prost(message, repeated, tag = "1")]
    pub touches: Vec<Touch>,
    #[prost(int32, tag = "2")]
    pub display: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ClipData {
    #[prost(string, tag = "1")]
    pub text: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Entry {
    #[prost(string, tag = "1")]
    pub key: String,
    #[prost(string, tag = "2")]
    pub value: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct EntryList {
    #[prost(message, repeated, tag = "1")]
    pub entry: Vec<Entry>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct EmulatorStatus {
    #[prost(string, tag = "1")]
    pub version: String,
    #[prost(uint64, tag = "2")]
    pub uptime: u64,
    #[prost(bool, tag = "3")]
    pub booted: bool,
    #[prost(message, optional, tag = "5")]
    pub hardware_config: Option<EntryList>,
}

impl EmulatorStatus {
    /// One `hw.*` value from the hardware config.
    #[must_use]
    pub fn hardware(&self, key: &str) -> Option<&str> {
        self.hardware_config
            .as_ref()?
            .entry
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| entry.value.as_str())
    }
}

/// A connection to one emulator's control channel. Cheap to clone.
#[derive(Clone)]
pub struct EmulatorControl {
    channel: Channel,
    port: u16,
    token: Option<String>,
}

impl EmulatorControl {
    /// Connect to `127.0.0.1:<port>`. Fails within two seconds when nothing
    /// answers there.
    pub async fn connect(port: u16, token: Option<String>) -> Result<Self, String> {
        let endpoint = Endpoint::from_shared(format!("http://127.0.0.1:{port}"))
            .map_err(|e| e.to_string())?
            .connect_timeout(Duration::from_secs(2))
            .tcp_nodelay(true);
        let channel = endpoint
            .connect()
            .await
            .map_err(|e| format!("the emulator's control channel on port {port} did not answer: {e}"))?;
        Ok(Self { channel, port, token })
    }

    fn request<T>(&self, message: T, timeout: Option<Duration>) -> tonic::Request<T> {
        let mut request = tonic::Request::new(message);
        if let Some(token) = &self.token {
            if let Ok(value) = format!("Bearer {token}").parse() {
                request.metadata_mut().insert("authorization", value);
            }
        }
        if let Some(timeout) = timeout {
            request.set_timeout(timeout);
        }
        request
    }

    /// One call, bounded as a WHOLE by `timeout`.
    ///
    /// The request's own deadline covers only the call once it is sent;
    /// `ready()` before it waits for the connection and had no limit. When the
    /// emulator went away mid-touch (seen live, 2026-11-24), that wait never
    /// ended, and the Phone tab's touch lock it sat under froze every later
    /// click, on the next phone too.
    async fn unary<Req, Resp>(&self, method: &'static str, message: Req, timeout: Duration) -> Result<Resp, String>
    where
        Req: prost::Message + Send + Sync + 'static,
        Resp: prost::Message + Default + Send + Sync + 'static,
    {
        let call = async {
            let mut grpc = tonic::client::Grpc::new(self.channel.clone()).max_decoding_message_size(MAX_REPLY_BYTES);
            grpc.ready().await.map_err(|e| format!("the emulator's control channel is not ready: {e}"))?;
            let path = PathAndQuery::from_maybe_shared(format!("{SERVICE}{method}"))
                .map_err(|e| e.to_string())?;
            let codec: ProstCodec<Req, Resp> = ProstCodec::default();
            grpc.unary(self.request(message, Some(timeout)), path, codec)
                .await
                .map(tonic::Response::into_inner)
                .map_err(|status| describe(self.port, method, &status))
        };
        tokio::time::timeout(timeout, call)
            .await
            .unwrap_or_else(|_| Err(format!("the emulator on port {} did not answer {method} within {} s", self.port, timeout.as_secs())))
    }

    pub async fn status(&self) -> Result<EmulatorStatus, String> {
        self.unary("getStatus", (), Duration::from_secs(5)).await
    }

    /// One frame, scaled down by the emulator to fit `max_width` × `max_height`
    /// (0 = the device's own size). PNG, so the picture is exact.
    pub async fn screenshot(&self, max_width: u32, max_height: u32) -> Result<Image, String> {
        let format = ImageFormat { format: IMG_PNG, width: max_width, height: max_height, ..Default::default() };
        self.unary("getScreenshot", format, Duration::from_secs(10)).await
    }

    /// Frames as the screen changes, for a live view. Raw RGB888, top row
    /// first, at most `max_width` × `max_height`.
    pub async fn stream_screenshots(
        &self,
        max_width: u32,
        max_height: u32,
    ) -> Result<tonic::Streaming<Image>, String> {
        // Opening the stream is bounded; the frames that follow are not (the
        // caller cancels it).
        let open = async {
            let mut grpc = tonic::client::Grpc::new(self.channel.clone()).max_decoding_message_size(MAX_REPLY_BYTES);
            grpc.ready().await.map_err(|e| format!("the emulator's control channel is not ready: {e}"))?;
            let path = PathAndQuery::from_static("/android.emulation.control.EmulatorController/streamScreenshot");
            let codec: ProstCodec<ImageFormat, Image> = ProstCodec::default();
            let format = ImageFormat { format: IMG_RGB888, width: max_width, height: max_height, ..Default::default() };
            grpc.server_streaming(self.request(format, None), path, codec)
                .await
                .map(tonic::Response::into_inner)
                .map_err(|status| describe(self.port, "streamScreenshot", &status))
        };
        tokio::time::timeout(Duration::from_secs(10), open)
            .await
            .unwrap_or_else(|_| Err(format!("the emulator on port {} did not start its picture within 10 s", self.port)))
    }

    pub async fn touch(&self, event: TouchEvent) -> Result<(), String> {
        self.unary::<_, ()>("sendTouch", event, Duration::from_secs(5)).await
    }

    /// Turn the virtual device itself, as a hand would: `quadrant` 0 upright,
    /// 1 on its left side (the top of the phone to the left), 2 upside down,
    /// 3 on its right side.
    ///
    /// This is the only rotation the picture follows. Changing Android's own
    /// rotation setting instead leaves the emulator's picture upright with
    /// the content drawn sideways inside it (seen live 2026-11-24: 184 × 400,
    /// rotation 0, sideways text), where this gives 400 × 184, rotation 1.
    pub async fn set_rotation(&self, quadrant: i32) -> Result<(), String> {
        let model = PhysicalModelValue {
            target: PHYSICAL_ROTATION,
            status: 0,
            value: Some(ParameterValue { data: vec![0.0, 0.0, rotation_degrees(quadrant)] }),
        };
        self.unary::<_, ()>("setPhysicalModel", model, Duration::from_secs(5)).await
    }

    /// Put text on the phone's clipboard: the way to type what key events
    /// cannot (anything outside printable ASCII).
    pub async fn set_clipboard(&self, text: &str) -> Result<(), String> {
        self.unary::<_, ()>("setClipboard", ClipData { text: text.to_string() }, Duration::from_secs(5)).await
    }
}

/// The angle about the screen's axis that puts the device in `quadrant`
/// (checked live: 90 reports rotation 1, -90 reports rotation 3).
fn rotation_degrees(quadrant: i32) -> f32 {
    match quadrant.rem_euclid(4) {
        1 => 90.0,
        2 => 180.0,
        3 => -90.0,
        _ => 0.0,
    }
}

/// A gRPC failure as one sentence a person (or the model) can act on.
fn describe(port: u16, method: &str, status: &tonic::Status) -> String {
    use tonic::Code;
    match status.code() {
        Code::Unauthenticated | Code::PermissionDenied => format!(
            "the emulator on port {port} refused Aurora's access key for {method} ({}). Restarting the emulator from Aurora gives it a fresh key.",
            status.message()
        ),
        Code::Unavailable => format!("the emulator on port {port} stopped answering ({})", status.message()),
        Code::DeadlineExceeded => format!("the emulator on port {port} took too long to answer {method}"),
        Code::Unimplemented => format!("this emulator version does not support {method}; update the Android Emulator in the SDK Manager"),
        _ => format!("the emulator on port {port} failed {method}: {} ({:?})", status.message(), status.code()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    /// The bytes must be what the real proto would produce: field numbers and
    /// wire types are the whole contract, and a wrong tag fails silently (the
    /// emulator just reads a zero).
    #[test]
    fn a_touch_encodes_with_the_protos_field_numbers() {
        let event = TouchEvent {
            touches: vec![Touch { x: 10, y: 300, identifier: 1, pressure: 1, ..Default::default() }],
            display: 0,
        };
        // touches (1, len) { x (1)=10, y (2)=300, identifier (3)=1, pressure (4)=1 }
        assert_eq!(event.encode_to_vec(), vec![0x0a, 0x09, 0x08, 0x0a, 0x10, 0xac, 0x02, 0x18, 0x01, 0x20, 0x01]);
    }

    #[test]
    fn a_rotation_encodes_as_the_physical_models_packed_angles() {
        let model = PhysicalModelValue {
            target: PHYSICAL_ROTATION,
            status: 0,
            value: Some(ParameterValue { data: vec![0.0, 0.0, rotation_degrees(1)] }),
        };
        // target (1) = 1; value (3, len 14) { data (1, packed, 12 bytes) = 0, 0, 90 }
        let mut expected = vec![0x08, 0x01, 0x1a, 0x0e, 0x0a, 0x0c];
        for angle in [0.0f32, 0.0, 90.0] {
            expected.extend(angle.to_le_bytes());
        }
        assert_eq!(model.encode_to_vec(), expected);
        assert_eq!(rotation_degrees(3), -90.0);
        assert_eq!(rotation_degrees(4), 0.0, "a full turn is upright");
    }

    #[test]
    fn an_image_reply_reads_its_real_size_and_skips_fields_it_does_not_know() {
        // format (1) { width (3)=456, height (4)=1024 }, deprecated width (2), image (4) = 3 bytes, seq (5) = 7
        let mut bytes = Vec::new();
        let format = ImageFormat { width: 456, height: 1024, ..Default::default() }.encode_to_vec();
        bytes.push(0x0a);
        bytes.push(format.len() as u8);
        bytes.extend(&format);
        bytes.extend([0x10, 0x05]); // field 2, varint 5: not in this struct
        bytes.extend([0x22, 0x03, 1, 2, 3]);
        bytes.extend([0x28, 0x07]);
        let image = Image::decode(bytes.as_slice()).unwrap();
        let format = image.format.unwrap();
        assert_eq!((format.width, format.height), (456, 1024));
        assert_eq!(image.image, [1, 2, 3]);
        assert_eq!(image.seq, 7);
    }

    #[test]
    fn a_status_answers_hardware_questions() {
        let status = EmulatorStatus {
            booted: true,
            hardware_config: Some(EntryList {
                entry: vec![Entry { key: "hw.lcd.width".into(), value: "1080".into() }],
            }),
            ..Default::default()
        };
        assert_eq!(status.hardware("hw.lcd.width"), Some("1080"));
        assert_eq!(status.hardware("hw.lcd.height"), None);
    }
}
