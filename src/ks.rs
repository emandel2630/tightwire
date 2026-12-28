//! WDM Kernel Streaming access to WaveRT pins from user mode.
//!
//! A `Pin` owns one hardware stream. Its cyclic DMA buffer is mapped into this
//! process, so moving audio needs no system call.
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::CreateEventW;
use windows::Win32::System::IO::{DeviceIoControl, GetOverlappedResult, OVERLAPPED};

pub const KSCATEGORY_AUDIO: GUID = GUID::from_u128(0x6994AD04_93EF_11D0_A3CC_00A0C9223196);
pub const KSCATEGORY_REALTIME: GUID = GUID::from_u128(0xEB115FFC_10C8_4964_831D_6DCB02E6F23F);
const PROPSET_RTAUDIO: GUID = GUID::from_u128(0xA855A48C_2F78_4729_9051_1968746B9EEF);
const PROPSET_AUDIO: GUID = GUID::from_u128(0x45FFAAA0_6E1B_11D0_BCF2_444553540000);
const PROPSET_PIN: GUID = GUID::from_u128(0x8C134960_51AD_11CF_878A_94F801C10000);
const PROPSET_CONNECTION: GUID = GUID::from_u128(0x1D58C920_AC9B_11CF_A5D6_28DB04C10000);
const INTERFACESET_STANDARD: GUID = GUID::from_u128(0x1A8766A0_62CE_11CF_A5D6_28DB04C10000);
const MEDIUMSET_STANDARD: GUID = GUID::from_u128(0x4747B320_62CE_11CF_A5D6_28DB04C10000);
const TYPE_AUDIO: GUID = GUID::from_u128(0x73647561_0000_0010_8000_00AA00389B71);
const SPECIFIER_WAVEFORMATEX: GUID = GUID::from_u128(0x05589F81_C356_11CE_BF01_00AA0055595A);
pub const SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00AA00389B71);
pub const SUBTYPE_FLOAT: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00AA00389B71);
const IOCTL_KS_PROPERTY: u32 = 0x002F_0003;
const GET: u32 = 1;
const SET: u32 = 2;
const GENERIC_RW: u32 = 0xC000_0000;

pub const STATE_STOP: u32 = 0;
pub const STATE_ACQUIRE: u32 = 1;
pub const STATE_PAUSE: u32 = 2;
pub const STATE_RUN: u32 = 3;

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct Ident { set: GUID, id: u32, flags: u32 }
#[repr(C)]
struct PinProp { p: Ident, pin: u32, reserved: u32 }
#[repr(C)]
struct BufferProp { p: Ident, base: *mut c_void, size: u32, notifications: u32 }
#[repr(C)]
struct BufferPropPlain { p: Ident, base: *mut c_void, size: u32 }
#[repr(C)]
struct BufferOut { addr: *mut c_void, size: u32, barrier: i32 }
#[repr(C)]
struct RegisterProp { p: Ident, base: *mut c_void }
#[repr(C)]
struct RegisterOut { reg: *mut c_void, width: u32, num: u64, den: u64, accuracy: u32 }
#[repr(C)]
struct EventProp { p: Ident, event: HANDLE }
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct HwLatency { pub fifo_bytes: u32, pub chipset_100ns: u32, pub codec_100ns: u32 }
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioPosition { play: u64, write: u64 }
#[repr(C)]
#[derive(Clone, Copy)]
struct DataFormat { size: u32, flags: u32, sample_size: u32, reserved: u32, major: GUID, sub: GUID, spec: GUID }
#[repr(C)]
#[derive(Clone, Copy)]
struct WaveExt { tag: u16, channels: u16, rate: u32, avg: u32, align: u16, bits: u16, cb: u16, valid: u16, mask: u32, sub: GUID }
#[repr(C)]
struct Connect {
    interface: Ident, medium: Ident, pin: u32, to: HANDLE, prio_class: u32, prio_sub: u32,
    fmt: DataFormat, wave: WaveExt,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<Ident>() == 24);
    assert!(size_of::<BufferProp>() == 40);
    assert!(size_of::<BufferOut>() == 16);
    assert!(size_of::<RegisterProp>() == 32);
    assert!(size_of::<RegisterOut>() == 40);
    assert!(size_of::<DataFormat>() == 64);
    assert!(size_of::<WaveExt>() == 40);
    assert!(std::mem::offset_of!(Connect, fmt) == 72);
};

#[derive(Debug, Clone)]
pub struct KsError { pub what: &'static str, pub code: u32 }
impl std::fmt::Display for KsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.what, std::io::Error::from_raw_os_error(self.code as i32))
    }
}
type R<T> = Result<T, KsError>;

fn win32(e: &windows::core::Error) -> u32 { (e.code().0 as u32) & 0xFFFF }

pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Drop for Handle { fn drop(&mut self) { if !self.0.is_invalid() { unsafe { let _ = CloseHandle(self.0); } } } }

pub fn new_event() -> R<Handle> {
    unsafe { CreateEventW(None, false, false, PCWSTR::null()) }.map(Handle)
        .map_err(|e| KsError { what: "CreateEvent", code: win32(&e) })
}

/// Sends one KS property request and returns the byte count written.
/// Filter and pin handles may be asynchronous, so this always passes an OVERLAPPED.
unsafe fn property(h: HANDLE, ev: HANDLE, what: &'static str, inp: *const c_void, cb_in: usize, out: *mut c_void, cb_out: usize) -> R<u32> {
    let mut ov: OVERLAPPED = zeroed();
    ov.hEvent = ev;
    let mut n = 0u32;
    let r = DeviceIoControl(h, IOCTL_KS_PROPERTY, Some(inp), cb_in as u32,
        if cb_out == 0 { None } else { Some(out) }, cb_out as u32, Some(&mut n), Some(&mut ov));
    match r {
        Ok(()) => Ok(n),
        Err(e) if win32(&e) == ERROR_IO_PENDING.0 => {
            GetOverlappedResult(h, &ov, &mut n, true).map(|_| n).map_err(|e| KsError { what, code: win32(&e) })
        }
        Err(e) => Err(KsError { what, code: win32(&e) }),
    }
}
unsafe fn get<I, O>(h: HANDLE, ev: HANDLE, what: &'static str, i: &I) -> R<O> {
    let mut o: O = zeroed();
    property(h, ev, what, i as *const _ as _, size_of::<I>(), &mut o as *mut _ as _, size_of::<O>())?;
    Ok(o)
}

#[derive(Clone, Debug)]
pub struct FilterInfo { pub path: Vec<u16>, pub realtime: bool }
impl FilterInfo { pub fn path_str(&self) -> String { String::from_utf16_lossy(&self.path[..self.path.len() - 1]) } }

pub fn filters() -> Vec<FilterInfo> {
    let mut v = Vec::new();
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(Some(&KSCATEGORY_AUDIO), PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else { return v };
        for i in 0.. {
            let mut d: SP_DEVICE_INTERFACE_DATA = zeroed();
            d.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            if SetupDiEnumDeviceInterfaces(set, None, &KSCATEGORY_AUDIO, i, &mut d).is_err() { break }
            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &d, None, 0, Some(&mut need), None);
            if need == 0 { continue }
            let mut buf = vec![0u64; (need as usize).div_ceil(8) + 1];
            let det = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*det).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &d, Some(det), need, None, None).is_err() { continue }
            let p = std::ptr::addr_of!((*det).DevicePath) as *const u16;
            let len = (0..).take_while(|&k| *p.add(k) != 0).count();
            let mut path = std::slice::from_raw_parts(p, len).to_vec();
            path.push(0);
            let mut a: SP_DEVICE_INTERFACE_DATA = zeroed();
            a.cbSize = size_of::<SP_DEVICE_INTERFACE_DATA>() as u32;
            let realtime = SetupDiGetDeviceInterfaceAlias(set, &d, &KSCATEGORY_REALTIME, &mut a).is_ok();
            v.push(FilterInfo { path, realtime });
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
    }
    v
}

#[derive(Clone, Debug)]
pub struct Range { pub sub: GUID, pub max_channels: u32, pub min_bits: u32, pub max_bits: u32, pub min_rate: u32, pub max_rate: u32 }
#[derive(Clone, Debug)]
pub struct PinInfo { pub id: u32, pub render: bool, pub ranges: Vec<Range>, pub possible: u32, pub current: u32 }

pub struct Filter { h: Handle, ev: Handle }
impl Filter {
    pub fn open(path: &[u16]) -> R<Filter> {
        let h = unsafe {
            CreateFileW(PCWSTR(path.as_ptr()), GENERIC_RW, FILE_SHARE_NONE, None, OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OVERLAPPED, None)
        }.map_err(|e| KsError { what: "open filter", code: win32(&e) })?;
        Ok(Filter { h: Handle(h), ev: new_event()? })
    }
    fn pin_prop(&self, id: u32, pin: u32) -> PinProp {
        PinProp { p: Ident { set: PROPSET_PIN, id, flags: GET }, pin, reserved: 0 }
    }
    /// Reads a variable-length KSMULTIPLE_ITEM pin property. Offset 8 is the first item.
    fn pin_multi(&self, id: u32, pin: u32) -> R<Vec<u64>> {
        let p = self.pin_prop(id, pin);
        let mut buf = vec![0u64; 2048];
        unsafe { property(self.h.0, self.ev.0, "pin list", &p as *const _ as _, size_of::<PinProp>(), buf.as_mut_ptr() as _, buf.len() * 8)?; }
        Ok(buf)
    }
    /// True if any pin of this filter is wired to the filter at `path`.
    pub fn connected_to(&self, path: &str) -> bool {
        let n: u32 = unsafe { get(self.h.0, self.ev.0, "pin count", &self.pin_prop(1, 0)) }.unwrap_or(0);
        (0..n).any(|i| {
            let Ok(b) = self.pin_multi(10, i) else { return false };
            // KSPIN_PHYSICALCONNECTION: Size, Pin, then a null-terminated UTF-16 path.
            let bytes = unsafe { *(b.as_ptr() as *const u32) } as usize;
            if bytes < 10 || bytes > b.len() * 8 { return false }
            let w = unsafe { std::slice::from_raw_parts((b.as_ptr() as *const u16).add(4), (bytes - 8) / 2) };
            let s = String::from_utf16_lossy(w.split(|&c| c == 0).next().unwrap_or(&[]));
            let norm = |s: &str| s.to_lowercase().trim_start_matches(['\\', '?']).to_string();
            norm(&s) == norm(path)
        })
    }
    /// Streaming audio pins that user mode can connect to.
    pub fn pins(&self) -> R<Vec<PinInfo>> {
        let n: u32 = unsafe { get(self.h.0, self.ev.0, "pin count", &self.pin_prop(1, 0))? };
        let mut v = Vec::new();
        for id in 0..n {
            let comm: u32 = unsafe { get(self.h.0, self.ev.0, "pin communication", &self.pin_prop(7, id)) }.unwrap_or(0);
            if comm != 1 && comm != 3 { continue }
            let flow: u32 = unsafe { get(self.h.0, self.ev.0, "pin dataflow", &self.pin_prop(2, id)) }.unwrap_or(0);
            let inst: [u32; 2] = unsafe { get(self.h.0, self.ev.0, "pin instances", &self.pin_prop(0, id)) }.unwrap_or([0, 0]);
            let Ok(buf) = self.pin_multi(3, id) else { continue };
            let base = buf.as_ptr() as *const u8;
            let (total, count) = unsafe { (*(base as *const u32) as usize, *(base as *const u32).add(1)) };
            let (mut off, mut ranges) = (8usize, Vec::new());
            for _ in 0..count {
                if off + 64 > total.min(buf.len() * 8) { break }
                let f = unsafe { &*(base.add(off) as *const DataFormat) };
                if f.size < 64 { break }
                if f.major == TYPE_AUDIO && f.spec == SPECIFIER_WAVEFORMATEX && f.size >= 84 && off + 84 <= buf.len() * 8 {
                    let a = unsafe { std::slice::from_raw_parts(base.add(off + 64) as *const u32, 5) };
                    ranges.push(Range { sub: f.sub, max_channels: a[0], min_bits: a[1], max_bits: a[2], min_rate: a[3], max_rate: a[4] });
                }
                off += (f.size as usize + 7) & !7;
                // KSDATARANGE_ATTRIBUTES: a KSMULTIPLE_ITEM attribute list follows this range.
                if f.flags & 2 != 0 && off + 8 <= buf.len() * 8 {
                    off += (unsafe { *(base.add(off) as *const u32) } as usize + 7) & !7;
                }
            }
            if !ranges.is_empty() { v.push(PinInfo { id, render: flow == 1, ranges, possible: inst[0], current: inst[1] }) }
        }
        Ok(v)
    }
}

/// Wire format of a stream. `container` is the bits stored per sample; `valid` the bits used.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Format { pub rate: u32, pub channels: u16, pub container: u16, pub valid: u16, pub float: bool }
impl Format {
    pub fn frame_bytes(&self) -> usize { self.channels as usize * self.container as usize / 8 }
    fn mask(&self) -> u32 {
        match self.channels { 1 => 0x4, 2 => 0x3, 4 => 0x33, 6 => 0x60F, 8 => 0x63F, _ => 0 }
    }
}

pub struct Pin {
    h: Handle,
    ev: Handle,
    pub format: Format,
    pub buf: *mut u8,
    pub buf_bytes: usize,
    pub write_combined: bool,
    pub notifies: bool,
    reg: Option<(*const c_void, u32)>,
    event: Option<HANDLE>,
    render: bool,
}
unsafe impl Send for Pin {}

impl Pin {
    pub fn create(filter: &Filter, pin: u32, render: bool, f: Format) -> R<Pin> {
        let align = f.frame_bytes() as u16;
        let sub = if f.float { SUBTYPE_FLOAT } else { SUBTYPE_PCM };
        let c = Connect {
            interface: Ident { set: INTERFACESET_STANDARD, id: 1, flags: 0 }, // looped streaming
            medium: Ident { set: MEDIUMSET_STANDARD, id: 0, flags: 0 },
            pin, to: HANDLE(std::ptr::null_mut()), prio_class: 0x4000_0000, prio_sub: 1,
            fmt: DataFormat { size: 104, flags: 0, sample_size: align as u32, reserved: 0, major: TYPE_AUDIO, sub, spec: SPECIFIER_WAVEFORMATEX },
            wave: WaveExt { tag: 0xFFFE, channels: f.channels, rate: f.rate, avg: f.rate * align as u32, align, bits: f.container, cb: 22, valid: f.valid, mask: f.mask(), sub },
        };
        let mut h = HANDLE::default();
        let e = unsafe { windows::Win32::Media::KernelStreaming::KsCreatePin(filter.h.0, &c as *const _ as _, GENERIC_RW, &mut h) };
        if e != 0 { return Err(KsError { what: "create pin", code: e }) }
        Ok(Pin { h: Handle(h), ev: new_event()?, format: f, buf: std::ptr::null_mut(), buf_bytes: 0, write_combined: false, notifies: false, reg: None, event: None, render })
    }
    /// Maps the DMA buffer. The driver may change the size; read `buf_bytes` afterwards.
    pub fn allocate(&mut self, bytes: usize, notifications: u32) -> R<()> {
        let id = |id| Ident { set: PROPSET_RTAUDIO, id, flags: GET };
        let o: BufferOut = unsafe {
            if notifications > 0 {
                get(self.h.0, self.ev.0, "buffer with notification", &BufferProp { p: id(5), base: std::ptr::null_mut(), size: bytes as u32, notifications })?
            } else {
                get(self.h.0, self.ev.0, "buffer", &BufferPropPlain { p: id(1), base: std::ptr::null_mut(), size: bytes as u32 })?
            }
        };
        if o.addr.is_null() || o.size == 0 { return Err(KsError { what: "driver returned no buffer", code: 1 }) }
        self.buf = o.addr as _;
        self.buf_bytes = o.size as usize;
        self.write_combined = o.barrier != 0;
        self.notifies = notifications > 0;
        let p = RegisterProp { p: id(3), base: std::ptr::null_mut() };
        if let Ok(r) = unsafe { get::<_, RegisterOut>(self.h.0, self.ev.0, "position register", &p) } {
            if !r.reg.is_null() && (r.width == 32 || r.width == 64) { self.reg = Some((r.reg, r.width)) }
        }
        Ok(())
    }
    pub fn hw_latency(&self) -> HwLatency {
        unsafe { get(self.h.0, self.ev.0, "hw latency", &Ident { set: PROPSET_RTAUDIO, id: 2, flags: GET }) }.unwrap_or_default()
    }
    pub fn has_register(&self) -> bool { self.reg.is_some() }
    /// `ev` must outlive the pin or be unregistered by dropping the pin first.
    pub fn register_event(&mut self, ev: HANDLE) -> R<()> {
        let p = EventProp { p: Ident { set: PROPSET_RTAUDIO, id: 6, flags: GET }, event: ev };
        unsafe { property(self.h.0, self.ev.0, "register event", &p as *const _ as _, size_of::<EventProp>(), std::ptr::null_mut(), 0)?; }
        self.event = Some(ev);
        Ok(())
    }
    pub fn set_state(&self, s: u32) -> R<()> {
        let p = Ident { set: PROPSET_CONNECTION, id: 0, flags: SET };
        let mut s = s;
        unsafe { property(self.h.0, self.ev.0, "set state", &p as *const _ as _, size_of::<Ident>(), &mut s as *mut _ as _, 4) }.map(|_| ())
    }
    /// Hardware position inside the cyclic buffer, in frames.
    #[inline]
    pub fn position(&self) -> R<usize> { Ok(self.position_bytes()? / self.format.frame_bytes()) }
    fn position_bytes(&self) -> R<usize> {
        if let Some((r, w)) = self.reg {
            let v = unsafe { if w == 64 { std::ptr::read_volatile(r as *const u64) } else { std::ptr::read_volatile(r as *const u32) as u64 } };
            return Ok(v as usize % self.buf_bytes);
        }
        self.position_ioctl()
    }
    fn position_ioctl(&self) -> R<usize> {
        let a: AudioPosition = unsafe { get(self.h.0, self.ev.0, "position", &Ident { set: PROPSET_AUDIO, id: 5, flags: GET })? };
        Ok(if self.render { a.play } else { a.write } as usize % self.buf_bytes)
    }
}
impl Drop for Pin {
    fn drop(&mut self) {
        let _ = self.set_state(STATE_PAUSE);
        let _ = self.set_state(STATE_STOP);
        if let Some(ev) = self.event.take() {
            let p = EventProp { p: Ident { set: PROPSET_RTAUDIO, id: 7, flags: GET }, event: ev };
            unsafe { let _ = property(self.h.0, self.ev.0, "unregister event", &p as *const _ as _, size_of::<EventProp>(), std::ptr::null_mut(), 0); }
        }
    }
}
