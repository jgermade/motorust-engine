//! A DualSense's own reports, byte by byte: what it says of its triggers and
//! sticks, and what it is sent to set its adaptive triggers. Only the bytes:
//! sending them is `super::hid`'s, on macOS; here on every system, so that
//! its tests run everywhere.
//!
//! macOS has its own way of setting the triggers, GameController's, but it
//! has stopped working: seen on macOS 27.3.1, it takes every effect and says
//! nothing, and the controller goes on saying it has none. The same effect
//! sent to it in its own report is felt at once, and it says so.

#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use super::triggers::{Mode, TriggerEffect};
use super::{TRIGGER_ZONES, vibration_zones};

/// What the controller's reports are numbered: over USB, what it says and
/// what it is told; over Bluetooth, both.
const USB_SAYS: u32 = 0x01;
const USB_TOLD: u8 = 0x02;
const BLUETOOTH: u8 = 0x31;
/// How long each it is told is (bytes).
const USB_TOLD_LEN: usize = 48;
const BLUETOOTH_LEN: usize = 78;
/// The bytes a trigger's effect takes: its kind and ten more.
const EFFECT: usize = 11;

/// How a DualSense is connected: its reports differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Usb,
    Bluetooth,
}

/// What a DualSense says of itself, of what is looked at here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Said {
    pub link: Link,
    /// The sticks (left x, y, right x, y; from -1 to 1, up positive) and how
    /// far each trigger is pulled (left, right; 0 to 1).
    pub held: Held,
    /// The mode of its triggers (left, right). A slope is one of feedback,
    /// zone by zone.
    pub modes: (Mode, Mode),
}

/// How the sticks and the triggers of a controller are.
pub type Held = [f32; 6];

/// What the report `id` says, `bytes` with its number first. Nothing, if it
/// is not one of a DualSense's whole ones.
pub fn said(id: u32, bytes: &[u8]) -> Option<Said> {
    let (link, body) = match (id, bytes.len()) {
        (id, 64..) if id == BLUETOOTH as u32 => (Link::Bluetooth, &bytes[2..]),
        // (Over Bluetooth a short report has this number too.)
        (USB_SAYS, 64..) => (Link::Usb, &bytes[1..]),
        _ => return None,
    };
    let stick = |at: usize| (body[at] as f32 - 127.5) / 127.5;
    let pulled = |at: usize| body[at] as f32 / 255.0;
    let mode = |nibble: u8| match nibble {
        0 => Mode::Off,
        1 => Mode::Feedback,
        2 => Mode::Weapon,
        3 => Mode::Vibration,
        _ => Mode::Unknown,
    };
    Some(Said {
        link,
        held: [
            stick(0),
            -stick(1),
            stick(2),
            -stick(3),
            pulled(4),
            pulled(5),
        ],
        modes: (mode(body[47] >> 4), mode(body[47] & 15)),
    })
}

/// The report that gives the triggers their effects, each only if it is to
/// have another (`sequence`: one more each time, over Bluetooth).
pub fn told(
    link: Link,
    sequence: u8,
    left: Option<TriggerEffect>,
    right: Option<TriggerEffect>,
) -> Vec<u8> {
    let (mut report, body) = match link {
        Link::Usb => {
            let mut report = vec![0; USB_TOLD_LEN];
            report[0] = USB_TOLD;
            (report, 1)
        }
        Link::Bluetooth => {
            let mut report = vec![0; BLUETOOTH_LEN];
            report[0] = BLUETOOTH;
            report[1] = sequence << 4;
            report[2] = 0x10;
            (report, 3)
        }
    };
    // Which of what it carries counts: the rest (its lights, its motors) is
    // left as it is.
    for (effect, flag, at) in [(right, 0x04, 10), (left, 0x08, 21)] {
        if let Some(effect) = effect {
            report[body] |= flag;
            report[body + at..][..EFFECT].copy_from_slice(&bytes(effect));
        }
    }
    if link == Link::Bluetooth {
        let end = BLUETOOTH_LEN - 4;
        let sum = checksum(&report[..end]);
        report[end..].copy_from_slice(&sum.to_le_bytes());
    }
    report
}

/// A trigger's effect as the controller takes it.
fn bytes(effect: TriggerEffect) -> [u8; EFFECT] {
    let mut bytes = [0; EFFECT];
    match effect {
        TriggerEffect::Off => bytes[0] = 0x05,
        TriggerEffect::Feedback {
            start_position,
            resistive_strength,
        } => zones(
            &mut bytes,
            0x21,
            vibration_zones(start_position, resistive_strength),
        ),
        TriggerEffect::SlopeFeedback {
            start_position: from,
            end_position: to,
            start_strength,
            end_strength,
        } => {
            let strengths = std::array::from_fn(|zone| {
                let at = zone as f32 / TRIGGER_ZONES as f32;
                if at < from || at > to {
                    return 0.0;
                }
                let along = (at - from) / (to - from).max(f32::EPSILON);
                start_strength + (end_strength - start_strength) * along
            });
            zones(&mut bytes, 0x21, strengths);
        }
        TriggerEffect::Vibration {
            start_position,
            amplitude,
            frequency,
        } => {
            zones(&mut bytes, 0x26, vibration_zones(start_position, amplitude));
            // (In Hz.)
            bytes[9] = (frequency.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
        TriggerEffect::Weapon {
            start_position,
            end_position,
            resistive_strength,
        } => {
            let zone = |at: f32| (at.clamp(0.0, 1.0) * TRIGGER_ZONES as f32) as u8;
            let start = zone(start_position).clamp(2, 7);
            let end = zone(end_position).clamp(start + 1, 8);
            let strength = level(resistive_strength);
            if strength == 0 {
                bytes[0] = 0x05;
                return bytes;
            }
            bytes[0] = 0x25;
            bytes[1..3].copy_from_slice(&(1u16 << start | 1 << end).to_le_bytes());
            bytes[3] = strength - 1;
        }
    }
    bytes
}

/// How strong the controller is told, out of its 8 levels: the softest for
/// anything more than nothing.
fn level(strength: f32) -> u8 {
    (strength.clamp(0.0, 1.0) * 8.0).ceil() as u8
}

/// An effect of `kind` told zone by zone: which of them have it, and how
/// strongly, three bits each.
fn zones(bytes: &mut [u8; EFFECT], kind: u8, strengths: [f32; TRIGGER_ZONES]) {
    let (mut which, mut how) = (0u16, 0u32);
    for (zone, level) in strengths.map(level).into_iter().enumerate() {
        if level > 0 {
            which |= 1 << zone;
            how |= (level as u32 - 1) << (3 * zone);
        }
    }
    bytes[0] = kind;
    bytes[1..3].copy_from_slice(&which.to_le_bytes());
    bytes[3..7].copy_from_slice(&how.to_le_bytes());
}

/// The sum that ends a report over Bluetooth (CRC-32, of the kind of message
/// it goes in and the report): without it the controller takes no notice.
fn checksum(report: &[u8]) -> u32 {
    let sum = std::iter::once(&0xa2)
        .chain(report)
        .fold(u32::MAX, |sum, &byte| {
            (0..8).fold(sum ^ byte as u32, |sum, _| {
                (sum >> 1) ^ (0xedb8_8320 * (sum & 1))
            })
        });
    !sum
}

/// Which controller is which, when the system names them one way and their
/// reports come from another: with several, by how their sticks and triggers
/// are held. `P` and `D` tell apart the ones of each side.
pub struct Pairing<P, D> {
    /// How differently each two have been held of late.
    apart: Vec<(P, D, f32)>,
    pairs: Vec<(P, D)>,
}

impl<P, D> Default for Pairing<P, D> {
    fn default() -> Self {
        Self {
            apart: Vec::new(),
            pairs: Vec::new(),
        }
    }
}

/// How long how two were held counts (s); the least difference between
/// sticks or triggers that is one (they are not read at the same moment);
/// and how much more alike than any other two have to be to be the same.
const REMEMBERED: f32 = 4.0;
const DIFFERENCE: f32 = 0.2;
const CLEARLY: f32 = 0.08;

impl<P: Copy + PartialEq, D: Copy + PartialEq> Pairing<P, D> {
    /// Looks at how they are held now, `dt` seconds after the last time.
    pub fn look(&mut self, pads: &[(P, Held)], devices: &[(D, Held)], dt: f32) {
        let here = |p: P, d: D| {
            pads.iter().any(|(pad, _)| *pad == p) && devices.iter().any(|(dev, _)| *dev == d)
        };
        self.apart.retain(|&(p, d, _)| here(p, d));
        self.pairs.retain(|&(p, d)| here(p, d));
        if let ([(pad, _)], [(device, _)]) = (pads, devices) {
            self.pairs = vec![(*pad, *device)];
            return;
        }
        for &(pad, a) in pads {
            for &(device, b) in devices {
                let now: f32 = (a.iter().zip(b))
                    .map(|(a, b)| (a - b).abs())
                    .filter(|&by| by > DIFFERENCE)
                    .sum();
                let at = (self.apart.iter())
                    .position(|&(p, d, _)| p == pad && d == device)
                    .unwrap_or_else(|| {
                        self.apart.push((pad, device, 0.0));
                        self.apart.len() - 1
                    });
                let apart = &mut self.apart[at].2;
                *apart = *apart * (-dt / REMEMBERED).exp() + now * dt;
            }
        }
        for &(pad, device, apart) in &self.apart {
            // Than either of them with any other.
            let alike = (self.apart.iter())
                .filter(|&&(p, d, _)| (p == pad) != (d == device))
                .all(|&(_, _, other)| apart + CLEARLY < other);
            if alike && self.of(pad) != Some(device) {
                self.pairs.retain(|&(p, d)| p != pad && d != device);
                self.pairs.push((pad, device));
            }
        }
    }

    /// The one `pad` is, if it is known.
    pub fn of(&self, pad: P) -> Option<D> {
        self.pairs.iter().find(|(p, _)| *p == pad).map(|(_, d)| *d)
    }
}

#[cfg(any(test, feature = "testing"))]
mod tests {
    use super::*;

    const SLOPE: TriggerEffect = TriggerEffect::SlopeFeedback {
        start_position: 0.35,
        end_position: 1.0,
        start_strength: 0.0,
        end_strength: 0.16,
    };

    /// How strongly each zone resists, as told in `bytes` (0: not at all).
    fn levels(bytes: [u8; EFFECT]) -> [u32; TRIGGER_ZONES] {
        let which = u16::from_le_bytes([bytes[1], bytes[2]]);
        let how = u32::from_le_bytes([bytes[3], bytes[4], bytes[5], bytes[6]]);
        std::array::from_fn(|zone| match which >> zone & 1 {
            0 => 0,
            _ => (how >> (3 * zone) & 7) + 1,
        })
    }

    #[test]
    fn the_bikes_slope_is_free_first_and_soft_to_the_end() {
        let bytes = bytes(SLOPE);
        assert_eq!(bytes[0], 0x21);
        assert_eq!(levels(bytes), [0, 0, 0, 0, 1, 1, 1, 1, 1, 2]);
    }

    #[test]
    fn a_vibration_is_still_at_rest() {
        let bytes = bytes(TriggerEffect::Vibration {
            start_position: 0.3,
            amplitude: 0.5,
            frequency: 0.45,
        });
        assert_eq!(levels(bytes), [0, 0, 0, 4, 4, 4, 4, 4, 4, 4]);
        assert_eq!((bytes[0], bytes[9]), (0x26, 115));
    }

    #[test]
    fn a_trigger_is_told_without_touching_the_other_or_anything_else() {
        for (link, body) in [(Link::Usb, 1), (Link::Bluetooth, 3)] {
            let right = told(link, 0, None, Some(SLOPE));
            assert_eq!(right[body], 0x04);
            assert_eq!(right[body + 10], 0x21);
            assert!(right[body + 21..][..EFFECT].iter().all(|&byte| byte == 0));
            let left = told(link, 0, Some(TriggerEffect::Off), None);
            assert_eq!((left[body], left[body + 1]), (0x08, 0));
            assert_eq!(left[body + 21], 0x05);
        }
    }

    #[test]
    fn a_bluetooth_report_ends_in_its_sum() {
        // CRC-32's own check, less the byte put before.
        let sum = |bytes: &[u8]| checksum(bytes);
        assert_ne!(sum(b"1"), sum(b"2"));
        let report = told(Link::Bluetooth, 3, Some(SLOPE), Some(SLOPE));
        assert_eq!((report.len(), report[1]), (78, 0x30));
        let (body, end) = report.split_at(74);
        assert_eq!(end, checksum(body).to_le_bytes());
        // Of a message and its own sum it is always the same.
        assert_eq!(checksum(&report), 0x2144_df1c);
    }

    #[test]
    fn what_a_controller_says_is_read() {
        let mut bytes = vec![0; 78];
        bytes[..8].copy_from_slice(&[0x31, 0, 255, 0, 128, 128, 0, 255]);
        bytes[2 + 47] = 0x31;
        let said = said(0x31, &bytes).unwrap();
        assert_eq!(said.link, Link::Bluetooth);
        assert_eq!((said.held[0], said.held[1]), (1.0, 1.0));
        assert_eq!((said.held[4], said.held[5]), (0.0, 1.0));
        assert_eq!(said.modes, (Mode::Vibration, Mode::Feedback));
        // The short one it sends over Bluetooth until it is asked for more.
        assert_eq!(super::said(0x01, &bytes[..10]), None);
    }

    #[test]
    fn two_controllers_are_told_apart_by_who_pulls_a_trigger() {
        const REST: Held = [0.0; 6];
        const PULLED: Held = [0.0, 0.0, 0.0, 0.0, 0.0, 1.0];
        let mut pairing = Pairing::default();
        let mut look = |pads: [Held; 2], devices: [Held; 2], frames: u32| {
            for _ in 0..frames {
                let pads = [('a', pads[0]), ('b', pads[1])];
                pairing.look(&pads, &[(1, devices[0]), (2, devices[1])], 1.0 / 60.0);
            }
            (pairing.of('a'), pairing.of('b'))
        };
        // Both at rest: no telling.
        assert_eq!(look([REST, REST], [REST, REST], 600), (None, None));
        // The first pulls: it is the second device; and stays so at rest.
        let known = (Some(2), Some(1));
        assert_eq!(look([PULLED, REST], [REST, PULLED], 30), known);
        assert_eq!(look([REST, REST], [REST, REST], 6000), known);
        assert_eq!(look([PULLED, PULLED], [PULLED, PULLED], 600), known);
        // One alone is itself.
        let mut alone = Pairing::default();
        alone.look(&[('a', REST)], &[(1, PULLED)], 0.1);
        assert_eq!(alone.of('a'), Some(1));
    }
}
