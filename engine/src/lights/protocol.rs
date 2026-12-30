//! The bytes a BanlanX SP611E-family strip understands.
//!
//! Plain writes, no handshake, on characteristic `FFE1` of service `FFE0`.
//! Taken from UniLED's `banlanx2.py` (the open-source Home Assistant
//! component) and checked on Alvan's two strips on 2026-11-05: the status
//! reply came back in exactly this layout, and colour and order changes took.

/// The characteristic the commands go to (in service `FFE0`; the strips
/// advertise `E0FF`, so scans match on the maker id instead).
pub const COMMAND_UUID: &str = "0000ffe1-0000-1000-8000-00805f9b34fb";
/// BanlanX's Bluetooth maker id ("SP"), in every strip's advertisement.
pub const MANUFACTURER_ID: u16 = 0x5053;

/// The strip's "solid colour" effect, the one a colour command shows.
pub const EFFECT_SOLID: u8 = 0xBE;

pub fn power(on: bool) -> Vec<u8> {
    vec![0xA0, 0x62, 0x01, u8::from(on)]
}

pub fn effect(effect: u8) -> Vec<u8> {
    vec![0xA0, 0x63, 0x01, effect]
}

/// A colour at `level` (0–255) of its full brightness.
pub fn colour(rgb: [u8; 3], level: u8) -> Vec<u8> {
    vec![0xA0, 0x69, 0x04, rgb[0], rgb[1], rgb[2], level]
}

/// The strip's overall brightness (0–255).
pub fn brightness(level: u8) -> Vec<u8> {
    vec![0xA0, 0x66, 0x01, level]
}

pub fn effect_speed(speed: u8) -> Vec<u8> {
    vec![0xA0, 0x67, 0x01, speed]
}

pub fn status_query() -> Vec<u8> {
    vec![0xA0, 0x70, 0x00]
}

/// What a strip reports about itself: enough to put its scene back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StripState {
    pub power: bool,
    pub effect: u8,
    pub brightness: u8,
    pub speed: u8,
    pub rgb: [u8; 3],
}

impl StripState {
    /// The commands that bring a strip back to this state.
    pub fn restore_commands(&self) -> Vec<Vec<u8>> {
        let mut out = vec![power(true), effect(self.effect)];
        if self.effect == EFFECT_SOLID {
            out.push(colour(self.rgb, 0xFF));
        } else {
            out.push(effect_speed(self.speed.max(1)));
        }
        out.push(brightness(self.brightness));
        if !self.power {
            out.push(power(false));
        }
        out
    }
}

/// Collects a status reply. It arrives in packets: `'S' 'C' n total len`,
/// then `len` bytes; packet 1 starts the message.
#[derive(Debug, Default)]
pub struct StatusReader {
    payload: Vec<u8>,
    total: usize,
    next: u8,
}

impl StatusReader {
    /// Feed one notification. Returns the state once the message is whole.
    pub fn feed(&mut self, packet: &[u8]) -> Option<StripState> {
        if packet.len() < 5 || packet[0] != 0x53 || packet[1] != 0x43 {
            return None;
        }
        let number = packet[2];
        if number == 1 {
            self.payload.clear();
            self.total = packet[3] as usize;
            self.next = 1;
        }
        if number != self.next {
            // A packet went missing: wait for the next message.
            self.payload.clear();
            self.next = 0;
            return None;
        }
        self.payload.extend_from_slice(&packet[5..]);
        self.next = self.next.wrapping_add(1);
        if self.payload.len() < self.total.max(12) {
            return None;
        }
        let p = &self.payload;
        let state = StripState {
            power: p[0] != 0,
            effect: p[2],
            brightness: p[4],
            speed: p[5],
            rgb: [p[7], p[8], p[9]],
        };
        self.payload.clear();
        self.next = 0;
        Some(state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_match_what_the_strips_accepted() {
        assert_eq!(power(true), [0xA0, 0x62, 0x01, 0x01]);
        assert_eq!(effect(EFFECT_SOLID), [0xA0, 0x63, 0x01, 0xBE]);
        assert_eq!(colour([0, 60, 255], 0xFF), [0xA0, 0x69, 0x04, 0, 60, 255, 0xFF]);
        assert_eq!(status_query(), [0xA0, 0x70, 0x00]);
    }

    /// Middle's real reply, 2026-11-05 (two packets).
    #[test]
    fn reads_a_real_two_packet_status() {
        let mut reader = StatusReader::default();
        let first = [
            0x53, 0x43, 0x01, 0x17, 0x0f, 0x01, 0x00, 0xbe, 0x01, 0xff, 0x0a, 0x95, 0xff, 0xff, 0x00, 0x00,
            0x10, 0x09, 0x04, 0x0b,
        ];
        let second = [0x53, 0x43, 0x02, 0x17, 0x08, 0x14, 0x1a, 0x32, 0x37, 0x50, 0x53, 0x73, 0x00];
        assert_eq!(reader.feed(&first), None);
        let state = reader.feed(&second).expect("whole message");
        assert_eq!(
            state,
            StripState { power: true, effect: 0xBE, brightness: 0xFF, speed: 10, rgb: [255, 255, 0] }
        );
    }

    #[test]
    fn ignores_other_notifications_and_a_lost_packet() {
        let mut reader = StatusReader::default();
        assert_eq!(reader.feed(&[0x01, 0x02]), None);
        // Packet 2 without packet 1.
        assert_eq!(reader.feed(&[0x53, 0x43, 0x02, 0x17, 0x08, 0, 0, 0, 0, 0, 0, 0, 0]), None);
    }

    #[test]
    fn restoring_an_effect_scene_sets_its_speed_not_a_colour() {
        let scene = StripState { power: true, effect: 0x01, brightness: 200, speed: 4, rgb: [0, 0, 0] };
        let commands = scene.restore_commands();
        assert!(commands.contains(&effect(0x01)));
        assert!(commands.contains(&effect_speed(4)));
        assert!(!commands.iter().any(|c| c[1] == 0x69));
        let off = StripState { power: false, ..scene };
        assert_eq!(off.restore_commands().last(), Some(&power(false)));
    }
}
