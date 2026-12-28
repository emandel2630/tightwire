//! Binary interface shared with ASIO hosts. All structs are 4-byte packed; 64-bit values are {hi, lo}.
//! ASIO is a registered trademark of Steinberg Media Technologies GmbH.
#![allow(dead_code)]
use std::ffi::c_void;
use windows::core::{GUID, HRESULT};

pub type Err = i32;
pub const ASE_OK: Err = 0;
pub const ASE_SUCCESS: Err = 0x3f4847a0;
pub const ASE_NOT_PRESENT: Err = -1000;
pub const ASE_HW_MALFUNCTION: Err = -999;
pub const ASE_INVALID_PARAMETER: Err = -998;
pub const ASE_INVALID_MODE: Err = -997;
pub const ASE_SP_NOT_ADVANCING: Err = -996;
pub const ASE_NO_CLOCK: Err = -995;
pub const INT16_LSB: i32 = 16;
pub const INT24_LSB: i32 = 17;
pub const INT32_LSB: i32 = 18;
pub const FLOAT32_LSB: i32 = 19;
pub const SEL_SUPPORTED: i32 = 1;
pub const SEL_ENGINE_VERSION: i32 = 2;
pub const SEL_RESET_REQUEST: i32 = 3;
pub const SEL_LATENCIES_CHANGED: i32 = 6;
pub const SEL_SUPPORTS_TIME_INFO: i32 = 7;
pub const FUT_CAN_TIME_INFO: i32 = 10;

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct BufferInfo { pub is_input: i32, pub channel: i32, pub buffers: [*mut c_void; 2] }
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct A64 { pub hi: u32, pub lo: u32 }
impl A64 {
    pub fn new(v: u64) -> A64 { A64 { hi: (v >> 32) as u32, lo: v as u32 } }
    pub fn get(self) -> u64 { (self.hi as u64) << 32 | self.lo as u64 }
}
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct TimeInfo { pub speed: f64, pub system_time: A64, pub sample_pos: A64, pub rate: f64, pub flags: u32, pub reserved: [u8; 12] }
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct TimeCode { pub speed: f64, pub samples: A64, pub flags: u32, pub future: [u8; 64] }
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Time { pub reserved: [i32; 4], pub info: TimeInfo, pub tc: TimeCode }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ChannelInfo { pub channel: i32, pub is_input: i32, pub is_active: i32, pub group: i32, pub ty: i32, pub name: [u8; 32] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ClockSource { pub index: i32, pub channel: i32, pub group: i32, pub current: i32, pub name: [u8; 32] }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Callbacks {
    pub buffer_switch: Option<unsafe extern "C" fn(i32, i32)>,
    pub sample_rate_did_change: Option<unsafe extern "C" fn(f64)>,
    pub asio_message: Option<unsafe extern "C" fn(i32, i32, *mut c_void, *mut f64) -> i32>,
    pub buffer_switch_time_info: Option<unsafe extern "C" fn(*mut Time, i32, i32) -> *mut Time>,
}
use std::mem::size_of;
const _: () = {
    assert!(size_of::<TimeInfo>() == 48 && size_of::<TimeCode>() == 84 && size_of::<Time>() == 148);
    assert!(size_of::<ChannelInfo>() == 52 && size_of::<ClockSource>() == 48);
    assert!(size_of::<BufferInfo>() == 8 + 2 * size_of::<usize>());
};

/// The 21 driver methods are `thiscall` on x86 and use the only convention on x64.
macro_rules! vtable {
    ($($n:ident($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        #[cfg(target_arch = "x86")]
        #[repr(C)]
        pub struct VTable {
            pub qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            pub release: unsafe extern "system" fn(*mut c_void) -> u32,
            $(pub $n: unsafe extern "thiscall" fn(*mut c_void $(, $t)*) $(-> $r)?,)*
        }
        #[cfg(not(target_arch = "x86"))]
        #[repr(C)]
        pub struct VTable {
            pub qi: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
            pub add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
            pub release: unsafe extern "system" fn(*mut c_void) -> u32,
            $(pub $n: unsafe extern "system" fn(*mut c_void $(, $t)*) $(-> $r)?,)*
        }
    };
}
vtable! {
    init(sys: *mut c_void) -> i32;
    get_driver_name(name: *mut u8);
    get_driver_version() -> i32;
    get_error_message(s: *mut u8);
    start() -> Err;
    stop() -> Err;
    get_channels(i: *mut i32, o: *mut i32) -> Err;
    get_latencies(i: *mut i32, o: *mut i32) -> Err;
    get_buffer_size(min: *mut i32, max: *mut i32, pref: *mut i32, gran: *mut i32) -> Err;
    can_sample_rate(r: f64) -> Err;
    get_sample_rate(r: *mut f64) -> Err;
    set_sample_rate(r: f64) -> Err;
    get_clock_sources(c: *mut ClockSource, n: *mut i32) -> Err;
    set_clock_source(r: i32) -> Err;
    get_sample_position(p: *mut A64, t: *mut A64) -> Err;
    get_channel_info(i: *mut ChannelInfo) -> Err;
    create_buffers(b: *mut BufferInfo, n: i32, size: i32, cb: *const Callbacks) -> Err;
    dispose_buffers() -> Err;
    control_panel() -> Err;
    future(sel: i32, opt: *mut c_void) -> Err;
    output_ready() -> Err;
}
