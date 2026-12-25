//! The sensors' reports, from macOS: the sensors hang off a processor of
//! their own (the SPU), which IOKit lists as HID devices. None of this is
//! documented by Apple; macimu found out how it works.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ffi::{c_char, c_int, c_long, c_void, CStr};
use std::fmt;
use std::ptr;
use std::time::Duration;

use crate::sensor::{Report, Sensor};

/// What a driver is told so that its sensor sends reports, one every 1000
/// microseconds at most.
const WAKE: [(&CStr, i32); 3] = [
    (c"SensorPropertyReportingState", 1),
    (c"SensorPropertyPowerState", 1),
    (c"ReportInterval", 1000),
];

/// The sensors, open and sending reports. Dropped, it closes them and gives
/// their drivers the settings back that they had.
///
/// It belongs to the thread that opened it.
pub struct Sensors {
    // Dropped in this order: no sensor is open when the settings go back.
    devices: Vec<Device>,
    _awake: Vec<Setting>,
    /// Reports not yet taken. Boxed: the devices' callbacks point to it.
    inbox: Box<RefCell<VecDeque<Report>>>,
}

/// What became of opening a sensor that macOS lists.
pub type Outcome = (Sensor, Result<(), Refusal>);

impl Sensors {
    /// Wakes and opens every sensor there is, and says how that went for
    /// each.
    pub fn open() -> (Self, Vec<Outcome>) {
        let mut sensors = Self {
            devices: Vec::new(),
            _awake: wake(),
            inbox: Box::default(),
        };
        let mut outcomes = Vec::new();
        for service in services(c"AppleSPUHIDDevice") {
            let number = |key| service.property(key).and_then(|value| value.number());
            let (Some(page), Some(usage)) = (number(c"PrimaryUsagePage"), number(c"PrimaryUsage"))
            else {
                continue;
            };
            let Some(sensor) = Sensor::from_usage(page, usage) else {
                continue;
            };
            let opened = Device::open(&service, sensor, &sensors.inbox);
            outcomes.push((sensor, opened.map(|device| sensors.devices.push(device))));
        }
        (sensors, outcomes)
    }

    /// Whether no sensor is open.
    pub fn is_empty(&self) -> bool {
        self.devices.is_empty()
    }

    /// The next report, waited for up to `patience`.
    pub fn next(&self, patience: Duration) -> Option<Report> {
        if let Some(report) = self.inbox.borrow_mut().pop_front() {
            return Some(report);
        }
        // SAFETY: a constant of CoreFoundation's. The callbacks this runs
        // borrow the inbox, which is free here.
        unsafe { CFRunLoopRunInMode(kCFRunLoopDefaultMode, patience.as_secs_f64(), 1) };
        self.inbox.borrow_mut().pop_front()
    }
}

/// macOS did not let a sensor be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Refusal(c_int);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = self.0 as u32;
        let why = match code {
            0xE000_02C1 => "needs root",
            0xE000_02E2 => "not permitted; it may need root, or Input Monitoring in System Settings > Privacy & Security",
            0xE000_02C5 => "another program has it to itself",
            _ => "macOS refused",
        };
        write!(f, "{why} (error {code:#010x})")
    }
}

/// An open sensor.
struct Device {
    hid: Cf,
    run_loop: CFTypeRef,
    tap: *mut Tap,
}

/// What a sensor's callback works with. Behind a raw pointer: macOS writes
/// to it and hands it back while the [`Device`] is around.
struct Tap {
    sensor: Sensor,
    seconds_per_tick: f64,
    inbox: *const RefCell<VecDeque<Report>>,
    buffer: [u8; 4096],
}

impl Device {
    /// `inbox` has to outlive the device.
    fn open(
        service: &Service,
        sensor: Sensor,
        inbox: &RefCell<VecDeque<Report>>,
    ) -> Result<Self, Refusal> {
        // SAFETY: `service` is alive; a device made is ours to release.
        let hid =
            unsafe { Cf::owned(IOHIDDeviceCreate(ptr::null(), service.0)) }.ok_or(Refusal(0))?;
        // SAFETY: `hid` is a HID device.
        match unsafe { IOHIDDeviceOpen(hid.0, 0) } {
            0 => {}
            code => return Err(Refusal(code)),
        }
        let tap = Box::into_raw(Box::new(Tap {
            sensor,
            seconds_per_tick: seconds_per_tick(),
            inbox,
            buffer: [0; 4096],
        }));
        // SAFETY: `hid` is open; `tap` and its buffer live until `drop` has
        // taken the device off this thread's run loop.
        unsafe {
            let run_loop = CFRunLoopGetCurrent();
            let buffer = &raw mut (*tap).buffer;
            IOHIDDeviceRegisterInputReportWithTimeStampCallback(
                hid.0,
                buffer.cast(),
                4096,
                Some(receive),
                tap.cast(),
            );
            IOHIDDeviceScheduleWithRunLoop(hid.0, run_loop, kCFRunLoopDefaultMode);
            Ok(Self { hid, run_loop, tap })
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: undoes `open`, on the thread that called it (a pointer
        // keeps `Device` from being sent to another); then nothing uses
        // `tap` any more.
        unsafe {
            IOHIDDeviceUnscheduleFromRunLoop(self.hid.0, self.run_loop, kCFRunLoopDefaultMode);
            IOHIDDeviceClose(self.hid.0, 0);
            drop(Box::from_raw(self.tap));
        }
    }
}

/// Called by macOS, from [`Sensors::next`], with a sensor's report.
unsafe extern "C" fn receive(
    context: *mut c_void,
    _result: c_int,
    _sender: *mut c_void,
    _kind: c_int,
    _id: u32,
    report: *mut u8,
    length: c_long,
    ticks: u64,
) {
    let Ok(length) = usize::try_from(length) else {
        return;
    };
    // SAFETY: the context is the device's `Tap`, alive as the device is on
    // the run loop; only its plain fields are read, not the buffer.
    let (sensor, seconds_per_tick, inbox) = unsafe {
        let tap: *const Tap = context.cast();
        ((*tap).sensor, (*tap).seconds_per_tick, &*(*tap).inbox)
    };
    // SAFETY: macOS says `length` bytes are there.
    let bytes = unsafe { std::slice::from_raw_parts(report, length) }.to_vec();
    let time = ticks as f64 * seconds_per_tick;
    inbox.borrow_mut().push_back(Report {
        sensor,
        time,
        bytes,
    });
}

/// Seconds to a tick of `mach_absolute_time`, worked out as macimu does so
/// that the times are the same to the last bit.
fn seconds_per_tick() -> f64 {
    let mut base = Timebase { numer: 0, denom: 0 };
    // SAFETY: fills the struct it is given.
    unsafe { mach_timebase_info(&mut base) };
    (f64::from(base.numer) / f64::from(base.denom)) * 1e-9
}

/// Tells every sensor driver to send reports. Returns the settings to give
/// back.
fn wake() -> Vec<Setting> {
    let mut before = Vec::new();
    for service in services(c"AppleSPUHIDDriver") {
        for (key, value) in WAKE {
            if let Some(value) = service.property(key) {
                before.push(Setting {
                    service: service.clone(),
                    key,
                    value,
                });
            }
            // One that does not take a setting may send reports anyway; one
            // that stays silent is noticed by its missing reports.
            service.set(key, &Cf::from(value));
        }
    }
    before
}

/// A driver's setting as it was, given back when dropped.
struct Setting {
    service: Service,
    key: &'static CStr,
    value: Cf,
}

impl Drop for Setting {
    fn drop(&mut self) {
        self.service.set(self.key, &self.value);
    }
}

/// The services of a class.
fn services(class: &CStr) -> Vec<Service> {
    let mut iterator = 0;
    // SAFETY: the matching dictionary is used up by the second call, which
    // fills `iterator`.
    let result = unsafe {
        IOServiceGetMatchingServices(0, IOServiceMatching(class.as_ptr()), &mut iterator)
    };
    if result != 0 {
        return Vec::new();
    }
    let iterator = Service(iterator);
    // SAFETY: the iterator is alive; the services it gives are ours.
    std::iter::from_fn(|| match unsafe { IOIteratorNext(iterator.0) } {
        0 => None,
        service => Some(Service(service)),
    })
    .collect()
}

/// An object of IOKit's, released when dropped.
struct Service(u32);

impl Service {
    fn property(&self, key: &CStr) -> Option<Cf> {
        // SAFETY: alive; a value returned is ours to release.
        unsafe {
            Cf::owned(IORegistryEntryCreateCFProperty(
                self.0,
                Cf::from(key).0,
                ptr::null(),
                0,
            ))
        }
    }

    fn set(&self, key: &CStr, value: &Cf) {
        // SAFETY: all alive for the call.
        unsafe { IORegistryEntrySetCFProperty(self.0, Cf::from(key).0, value.0) };
    }
}

impl Clone for Service {
    fn clone(&self) -> Self {
        // SAFETY: alive; the clone's own release makes up for this.
        unsafe { IOObjectRetain(self.0) };
        Self(self.0)
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        // SAFETY: ours, released once.
        unsafe { IOObjectRelease(self.0) };
    }
}

/// An object of CoreFoundation's, released when dropped.
struct Cf(CFTypeRef);

impl Cf {
    /// # Safety
    /// `object` is null, or an object the caller has to release.
    unsafe fn owned(object: CFTypeRef) -> Option<Self> {
        // Not `then_some`: it makes, and releases, a `Self` even for null.
        (!object.is_null()).then(|| Self(object))
    }

    /// Its value, if it is a number.
    fn number(&self) -> Option<i64> {
        let mut value = 0i64;
        // SAFETY: the type is checked before it is read as a number, into
        // an `i64` as asked for.
        let read = unsafe {
            CFGetTypeID(self.0) == CFNumberGetTypeID()
                && CFNumberGetValue(self.0, SINT64, (&raw mut value).cast()) != 0
        };
        read.then_some(value)
    }
}

impl From<&CStr> for Cf {
    fn from(text: &CStr) -> Self {
        // SAFETY: `text` ends in a zero byte.
        unsafe { Self::owned(CFStringCreateWithCString(ptr::null(), text.as_ptr(), UTF8)) }
            .expect("a short string")
    }
}

impl From<i32> for Cf {
    fn from(value: i32) -> Self {
        // SAFETY: reads an `i32`, as it is told.
        unsafe {
            Self::owned(CFNumberCreate(
                ptr::null(),
                SINT32,
                (&raw const value).cast(),
            ))
        }
        .expect("a number")
    }
}

impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: ours, released once.
        unsafe { CFRelease(self.0) };
    }
}

type CFTypeRef = *const c_void;

const UTF8: u32 = 0x0800_0100;
const SINT32: c_long = 3;
const SINT64: c_long = 4;

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

type ReportCallback =
    unsafe extern "C" fn(*mut c_void, c_int, *mut c_void, c_int, u32, *mut u8, c_long, u64);

extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> c_int;
}

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFRunLoopDefaultMode: CFTypeRef;
    fn CFRelease(object: CFTypeRef);
    fn CFGetTypeID(object: CFTypeRef) -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberCreate(allocator: CFTypeRef, kind: c_long, value: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: c_long, value: *mut c_void) -> u8;
    fn CFStringCreateWithCString(
        allocator: CFTypeRef,
        text: *const c_char,
        encoding: u32,
    ) -> CFTypeRef;
    fn CFRunLoopGetCurrent() -> CFTypeRef;
    fn CFRunLoopRunInMode(mode: CFTypeRef, seconds: f64, return_after_source: u8) -> i32;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IOServiceMatching(class: *const c_char) -> CFTypeRef;
    fn IOServiceGetMatchingServices(port: u32, matching: CFTypeRef, iterator: *mut u32) -> c_int;
    fn IOIteratorNext(iterator: u32) -> u32;
    fn IOObjectRetain(object: u32) -> c_int;
    fn IOObjectRelease(object: u32) -> c_int;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFTypeRef,
        allocator: CFTypeRef,
        options: u32,
    ) -> CFTypeRef;
    fn IORegistryEntrySetCFProperty(entry: u32, key: CFTypeRef, value: CFTypeRef) -> c_int;
    fn IOHIDDeviceCreate(allocator: CFTypeRef, service: u32) -> CFTypeRef;
    fn IOHIDDeviceOpen(device: CFTypeRef, options: u32) -> c_int;
    fn IOHIDDeviceClose(device: CFTypeRef, options: u32) -> c_int;
    fn IOHIDDeviceRegisterInputReportWithTimeStampCallback(
        device: CFTypeRef,
        report: *mut u8,
        length: c_long,
        callback: Option<ReportCallback>,
        context: *mut c_void,
    );
    fn IOHIDDeviceScheduleWithRunLoop(device: CFTypeRef, run_loop: CFTypeRef, mode: CFTypeRef);
    fn IOHIDDeviceUnscheduleFromRunLoop(device: CFTypeRef, run_loop: CFTypeRef, mode: CFTypeRef);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_property_is_read_or_missing() {
        let mac = services(c"IOPlatformExpertDevice")
            .pop()
            .expect("every Mac has one");
        let model = mac.property(c"model").expect("every Mac has a model");
        assert_eq!(model.number(), None);
        assert!(mac.property(c"no such property").is_none());
        assert!(services(c"NoSuchClass").is_empty());
    }

    #[test]
    fn a_number_comes_back_as_it_was() {
        for value in [0, 1000, i32::MIN, i32::MAX] {
            assert_eq!(Cf::from(value).number(), Some(i64::from(value)));
        }
    }
}
