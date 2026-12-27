//! The DualSenses' own reports on macOS, by IOKit: read, to know the mode
//! their triggers are really in, and written, to set them (see
//! `super::reports` for what is in them and why GameController is not used).
//! The controller is shared with GameController, that still reads its buttons.

use core::ffi::c_void;
use core::ptr::NonNull;
use std::cell::RefCell;
use std::time::{Duration, Instant};

use bevy::prelude::*;
use objc2_core_foundation::{
    CFDictionary, CFIndex, CFNumber, CFRetained, CFRunLoop, CFString, kCFRunLoopCommonModes,
};
use objc2_io_kit::{IOHIDDevice, IOHIDManager, IOHIDReportType, IOReturn};

use super::reports::{Held, Said, said, told};
use super::triggers::TriggerEffect;

const SONY: i32 = 0x054c;
/// One silent for this long, and for this many frames, has gone: they never
/// stop talking, but are only heard between frames, and one can take seconds
/// (a circuit being made).
const GONE: Duration = Duration::from_secs(2);
const GONE_FRAMES: u32 = 30;

/// A DualSense, by its address in memory (kept while it is here).
pub type DeviceId = usize;

struct Device {
    device: CFRetained<IOHIDDevice>,
    said: Said,
    heard: Instant,
    /// Frames since then.
    frames: u32,
    sequence: u8,
    failed: bool,
}

type Devices = RefCell<Vec<Device>>;

/// The DualSenses connected. Only from the main thread.
pub struct DualSenses {
    manager: CFRetained<IOHIDManager>,
    /// (Boxed: the system calls back with its address.)
    devices: Box<Devices>,
}

impl DualSenses {
    /// Nothing, if the system does not let them be read.
    pub fn new() -> Option<Self> {
        let manager = IOHIDManager::new(None, 0);
        let devices = Box::<Devices>::default();
        let (key, sony) = (CFString::from_str("VendorID"), CFNumber::new_i32(SONY));
        let wanted = CFDictionary::from_slices(&[&*key], &[&*sony]);
        let context = (&raw const *devices).cast_mut().cast::<c_void>();
        // SAFETY: from the main thread, on whose run loop it calls back;
        // `devices` outlives the manager's calls (see `Drop`).
        let opened = unsafe {
            manager.set_device_matching(Some(wanted.as_opaque()));
            manager.register_input_report_callback(Some(heard), context);
            manager.schedule_with_run_loop(&*CFRunLoop::main()?, kCFRunLoopCommonModes?);
            manager.open(0)
        };
        let this = Self { manager, devices };
        if opened != 0 {
            warn!("The DualSenses' own reports cannot be read ({opened:#x})");
            return None;
        }
        Some(this)
    }

    /// The ones here now, and how each is held. Once a frame.
    pub fn held(&self) -> Vec<(DeviceId, Held)> {
        let mut devices = self.devices.borrow_mut();
        devices.retain_mut(|device| {
            device.frames += 1;
            device.heard.elapsed() < GONE || device.frames < GONE_FRAMES
        });
        (devices.iter())
            .map(|device| (id(&device.device), device.said.held))
            .collect()
    }

    /// What `device` last said.
    pub fn said(&self, device: DeviceId) -> Option<Said> {
        let devices = self.devices.borrow();
        let found = devices.iter().find(|d| id(&d.device) == device)?;
        Some(found.said)
    }

    /// Gives the triggers of `device` their effects, those that change.
    pub fn tell(
        &self,
        device: DeviceId,
        left: Option<TriggerEffect>,
        right: Option<TriggerEffect>,
    ) {
        let (hid, mut report) = {
            let mut devices = self.devices.borrow_mut();
            let Some(found) = devices.iter_mut().find(|d| id(&d.device) == device) else {
                return;
            };
            found.sequence = (found.sequence + 1) & 15;
            let report = told(found.said.link, found.sequence, left, right);
            (found.device.clone(), report)
        };
        let number = report[0] as CFIndex;
        let bytes = NonNull::from(report.as_mut_slice()).cast();
        // SAFETY: the report is as long as is said.
        let sent = unsafe {
            hid.set_report(
                IOHIDReportType::Output,
                number,
                bytes,
                report.len() as CFIndex,
            )
        };
        if sent != 0
            && let Some(found) = (self.devices.borrow_mut().iter_mut())
                .find(|d| id(&d.device) == device && !d.failed)
        {
            found.failed = true;
            warn!("DualSense: its triggers could not be set ({sent:#x})");
        }
    }
}

impl Drop for DualSenses {
    fn drop(&mut self) {
        // SAFETY: as in `new`; no more calls after this.
        unsafe {
            (self.manager).register_input_report_callback(None, core::ptr::null_mut());
            if let (Some(main), Some(modes)) = (CFRunLoop::main(), kCFRunLoopCommonModes) {
                self.manager.unschedule_from_run_loop(&main, modes);
            }
        }
        self.manager.close(0);
    }
}

fn id(device: &IOHIDDevice) -> DeviceId {
    core::ptr::from_ref(device) as DeviceId
}

/// A report has come from one of them.
unsafe extern "C-unwind" fn heard(
    context: *mut c_void,
    result: IOReturn,
    sender: *mut c_void,
    _: IOHIDReportType,
    number: u32,
    report: NonNull<u8>,
    length: CFIndex,
) {
    let Some(sender) = NonNull::new(sender.cast::<IOHIDDevice>()).filter(|_| result == 0) else {
        return;
    };
    // SAFETY: the system's own: `context` is `DualSenses::devices`, on the
    // main thread, the sender a device and the report as long as it says.
    let (devices, bytes) = unsafe {
        (
            &*context.cast::<Devices>(),
            core::slice::from_raw_parts(report.as_ptr(), length.max(0) as usize),
        )
    };
    // (Not while they are being looked at: another report comes soon.)
    let (Some(said), Ok(mut devices)) = (said(number, bytes), devices.try_borrow_mut()) else {
        return;
    };
    let heard = Instant::now();
    match (devices.iter_mut()).find(|d| id(&d.device) == sender.as_ptr() as DeviceId) {
        Some(device) => (device.said, device.heard, device.frames) = (said, heard, 0),
        None => {
            info!("DualSense: its own reports read ({:?})", said.link);
            devices.push(Device {
                // SAFETY: as above.
                device: unsafe { CFRetained::retain(sender) },
                said,
                heard,
                frames: 0,
                sequence: 0,
                failed: false,
            });
        }
    }
}
